"""Verify PixelMark inputs and Windows resource selection, without launching Mosaic."""
from __future__ import annotations

import ctypes
import hashlib
import re
import struct
from collections import Counter
from contextlib import ExitStack
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ICO = ROOT / "assets/icons/icon.ico"
SIZES = (16, 20, 24, 32, 40, 48, 64, 256)
# Golden files reviewed at native sizes; the Rust pixel_mark test separately decodes
# each frame and checks tile separation, colour placement and contrast on both grounds.
ICO_SHA256 = "da66a3e5bdfe5edd76f21b84c2ee1eddbc764f41f2b0677797485b50f8948a4c"
PNG_SHA256 = "581c28397f52c62a41621acbfa4e197d825f4c620224b6c8fd94389af26f8a0f"


def verify_source(ico: Path = ICO) -> dict[int, bytes]:
    data = ico.read_bytes()
    if hashlib.sha256(data).hexdigest() != ICO_SHA256:
        raise SystemExit("Source ICO differs from the reviewed PixelMark frames.")
    if hashlib.sha256(ico.with_suffix(".png").read_bytes()).hexdigest() != PNG_SHA256:
        raise SystemExit("Source PNG differs from the reviewed PixelMark.")
    images = {}
    for i in range(struct.unpack_from("<H", data, 4)[0]):
        width, length, start = struct.unpack_from("<B7xII", data, 6 + i * 16)
        images[width or 256] = data[start:start + length]
    if tuple(images) != SIZES:
        raise SystemExit(f"Expected ICO sizes {SIZES}; found {tuple(images)}.")
    return images


def verify_executable(path: Path, images: dict[int, bytes], *, installer: bool = False) -> int:
    """Check shell index zero and, for Mosaic, the group GPUI and WM_SETICON use."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    user = ctypes.WinDLL("user32", use_last_error=True)
    ptr = ctypes.c_void_p
    for name in ("LoadLibraryExW", "FindResourceW", "LoadResource", "LockResource"):
        getattr(kernel, name).restype = ptr
    # LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE: never run code.
    if not path.is_file():
        raise SystemExit(f"Missing {path.parent.name}/{path.name}; build it before checking icons.")
    module = ptr(kernel.LoadLibraryExW(str(path.resolve()), None, 0x22))
    if not module:
        raise ctypes.WinError(ctypes.get_last_error())

    def resource(kind: int, key: int) -> bytes:
        info = ptr(kernel.FindResourceW(module, key, kind))
        if not info:
            raise SystemExit(f"{path.name}: missing resource type {kind}, ID {key}.")
        size = kernel.SizeofResource(module, info)
        address = kernel.LockResource(ptr(kernel.LoadResource(module, info)))
        if not size or not address:
            raise ctypes.WinError(ctypes.get_last_error())
        return ctypes.string_at(address, size)

    groups = []

    @ctypes.WINFUNCTYPE(ctypes.c_int, ptr, ptr, ptr, ctypes.c_ssize_t)
    def collect(_module, _kind, key, _param):
        groups.append(key)
        return True

    try:
        kernel.EnumResourceNamesW(module, 14, collect, 0)  # RT_GROUP_ICON
        if not groups or not groups[0] or groups[0] > 0xFFFF:
            raise SystemExit(f"{path.name}: no numeric default icon group.")
        group = groups[0]
        if not installer and group != 1:
            raise SystemExit(f"{path.name}: shell index 0 must select GPUI icon group 1, got {group}.")
        directory = resource(14, group)
        if (len(directory) != 6 + 14 * len(images)
                or struct.unpack_from("<HHH", directory) != (0, 1, len(images))):
            raise SystemExit(f"{path.name}: group {group} must include sizes {SIZES}.")
        seen = set()
        for w, h, _, _, _, bpp, length, key in struct.iter_unpack("<BBBBHHIH", directory[6:]):
            size = w or 256
            if w != h or size not in images or size in seen or bpp != 32:
                raise SystemExit(f"{path.name}: invalid group {group} entry for {size}px.")
            seen.add(size)
            selected = user.LookupIconIdFromDirectoryEx(directory, True, size, size, 0)
            if not key or selected != key:
                raise SystemExit(f"{path.name}: Windows selects {selected}, expected {key} for {size}px.")
            payload = resource(3, selected)  # RT_ICON, not an arbitrary PNG in the PE
            expected = images[size]
            # NSIS can reserve trailing space for a larger uninstaller icon.
            if (length != len(expected) or not payload.startswith(expected)
                    or (not installer and len(payload) != length)):
                raise SystemExit(f"{path.name}: group {group} image {key} is not the {size}px PixelMark.")
        return group
    finally:
        kernel.FreeLibrary(module)


def verify_nsis(script: str) -> None:
    """Check the generated shortcut and Add/Remove Programs instructions."""
    # cargo-packager emits two shortcut pairs and one DisplayIcon write. Compare
    # all such instructions, not just the presence of one correct write per target.
    shortcuts = Counter()
    branding = Counter()
    for line in script.splitlines():
        line = line.strip()
        if re.match(r"(?:CreateShortcut|ApplicationID::Set)\s", line, re.I):
            shortcuts[line] += 1
        elif (re.match(r"WriteReg\w+\s+.*\bDisplayIcon\b", line, re.I)
              or re.match(r"!define\s+(?:/\w+\s+)?(?:INSTALLERICON|MUI_ICON|MAINBINARYNAME|IDENTIFIER)\b", line, re.I)):
            branding[line] += 1

    icon_path = str(ICO.resolve()).replace("$", "$$")
    if branding != Counter([
        f'!define INSTALLERICON "{icon_path}"',
        '!define MUI_ICON "${INSTALLERICON}"',
        '!define MAINBINARYNAME "mosaic-app"',
        '!define IDENTIFIER "io.mosaic.desktop"',
        r'WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""',
    ]):
        raise SystemExit("NSIS installer and DisplayIcon must each select PixelMark exactly once.")

    expected = []
    for directory in ("$DESKTOP", r"$SMPROGRAMS\$AppStartMenuFolder"):
        link = directory + r"\${PRODUCTNAME}.lnk"
        # With no icon override, Explorer uses the target executable at index 0.
        expected.append(f'CreateShortcut "{link}" ' + r'"$INSTDIR\${MAINBINARYNAME}.exe"')
        expected.append(f'ApplicationID::Set "{link}" "${{IDENTIFIER}}"')
    if shortcuts != Counter(expected):
        raise SystemExit("Each NSIS shortcut must select Mosaic's icon and app ID exactly once.")


def verify_msi(path: Path) -> None:
    """Follow compiled MSI associations, not a filename or a WiX template declaration."""
    api = ctypes.WinDLL("msi")

    def check(code: int) -> None:
        if code:
            raise SystemExit(f"{path.name}: MSI icon inspection failed: {ctypes.FormatError(code)}")

    def read(sql: str, *, stream: bool = False):
        with ExitStack() as handles:
            view, row = ctypes.c_uint(), ctypes.c_uint()
            check(api.MsiDatabaseOpenViewW(db, sql, ctypes.byref(view)))
            handles.callback(api.MsiCloseHandle, view)
            check(api.MsiViewExecute(view, 0))
            check(api.MsiViewFetch(view, ctypes.byref(row)))
            handles.callback(api.MsiCloseHandle, row)
            if stream:
                length = ctypes.c_uint(api.MsiRecordDataSize(row, 1))
                data = ctypes.create_string_buffer(length.value)
                check(api.MsiRecordReadStream(row, 1, data, ctypes.byref(length)))
                return data.raw
            result = []
            for field in range(1, api.MsiRecordGetFieldCount(row) + 1):
                text = ctypes.create_unicode_buffer(256)
                length = ctypes.c_uint(len(text))
                check(api.MsiRecordGetStringW(row, field, text, ctypes.byref(length)))
                result.append(text.value)
            return result

    db = ctypes.c_uint()
    check(api.MsiOpenDatabaseW(str(path.resolve()), None, ctypes.byref(db)))  # read-only
    try:
        [icon] = read("SELECT `Value` FROM `Property` WHERE `Property`='ARPPRODUCTICON'")
        data = read("SELECT `Icon`.`Data` FROM `Icon`, `Property` "
                    "WHERE `Icon`.`Name`=`Property`.`Value` AND `Property`.`Property`='ARPPRODUCTICON'",
                    stream=True)
        if hashlib.sha256(data).hexdigest() != ICO_SHA256:
            raise SystemExit("MSI ARPPRODUCTICON stream differs from the reviewed PixelMark.")
        [filename] = read("SELECT `FileName` FROM `File` WHERE `File`='Path'")
        if filename.split("|")[-1].lower() != "mosaic-app.exe":
            raise SystemExit("MSI shortcut file key does not resolve to Mosaic.")
        for shortcut in ("ApplicationStartMenuShortcut", "ApplicationDesktopShortcut"):
            target, key, index = read("SELECT `Target`, `Icon_`, `IconIndex` FROM `Shortcut` "
                                      f"WHERE `Shortcut`='{shortcut}'")
            # cargo-packager's desktop shortcut inherits the target's primary icon.
            inherited = shortcut == "ApplicationDesktopShortcut" and not key
            if (target != "[!Path]" or index not in ("", "0")
                    or (key != icon and not inherited)):
                raise SystemExit(f"MSI shortcut {shortcut} must select the installed PixelMark.")
        [app_id] = read("SELECT `PropVariantValue` FROM `MsiShortcutProperty` "
                        "WHERE `Shortcut_`='ApplicationStartMenuShortcut' "
                        "AND `PropertyKey`='System.AppUserModel.ID'")
        if app_id != "io.mosaic.desktop":
            raise SystemExit("MSI Start Menu shortcut has the wrong AppUserModelID.")
    finally:
        api.MsiCloseHandle(db)


if __name__ == "__main__":
    frames = verify_source()
    for profile in ("debug", "release"):
        exe = ROOT / "target" / profile / "mosaic-app.exe"
        group = verify_executable(exe, frames)
        print(f"{profile}: PixelMark group {group}, {SIZES} px verified (resources only)")
