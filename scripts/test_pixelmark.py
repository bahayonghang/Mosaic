"""Neutral PE fixtures: no app launch, shell-cache access or installation."""
import ctypes
import shutil
import struct
import sys
import tempfile
import unittest
from pathlib import Path

from check_pixelmark import ICO, verify_executable, verify_msi, verify_nsis, verify_source


class SourceArtwork(unittest.TestCase):
    def test_missing_frame_and_same_length_image_substitution_are_both_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "icon.ico"
            shutil.copyfile(ICO.with_suffix(".png"), source.with_suffix(".png"))
            data = bytearray(ICO.read_bytes())
            data[4] -= 1
            source.write_bytes(data)
            with self.assertRaisesRegex(SystemExit, "ICO"):
                verify_source(source)
            data[4] += 1
            start = struct.unpack_from("<I", data, 18)[0]
            data[start + 48] ^= 1
            source.write_bytes(data)
            with self.assertRaisesRegex(SystemExit, "ICO"):
                verify_source(source)


@unittest.skipUnless(sys.platform == "win32", "Windows resource loader required")
class PixelMarkResources(unittest.TestCase):
    def setUp(self):
        self.icons = verify_source()
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "fixture.exe"
        shutil.copyfile(sys.executable, self.path)

    def write_pe(self, groups, corrupt=None):
        # Replace all resources in a temporary, never-executed copy. A good secondary
        # group must not rescue a bad default, nor a bad image referenced by that group.
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.BeginUpdateResourceW.restype = ctypes.c_void_p
        handle = ctypes.c_void_p(kernel.BeginUpdateResourceW(str(self.path), True))
        if not handle:
            raise ctypes.WinError(ctypes.get_last_error())

        def resource(kind, key, data):
            if not kernel.UpdateResourceW(handle, kind, key, 0, data, len(data)):
                raise ctypes.WinError(ctypes.get_last_error())

        try:
            for group, sizes in groups.items():
                entries = bytearray(struct.pack("<HHH", 0, 1, len(sizes)))
                for index, size in enumerate(sizes):
                    key = group * 16 + index
                    image = self.icons[size]
                    if size == corrupt:
                        image = bytes(len(image))
                    resource(3, key, image)
                    entries.extend(struct.pack("<BBBBHHIH", size % 256, size % 256,
                                               0, 0, 1, 32, len(image), key))
                resource(14, group, bytes(entries))
        finally:
            if not kernel.EndUpdateResourceW(handle, False):
                raise ctypes.WinError(ctypes.get_last_error())

    def test_application_selection_and_installer_selection(self):
        self.write_pe({1: self.icons, 2: [16]})
        verify_executable(self.path, self.icons)
        self.write_pe({103: self.icons})
        verify_executable(self.path, self.icons, installer=True)
        with self.assertRaisesRegex(SystemExit, "group 1"):
            verify_executable(self.path, self.icons)

    def test_payload_must_match_both_release_executable_and_pinned_dll(self):
        from fetch_pdfium import NOTICES, sha256_file
        from package_windows import ExpectedPayload, verify_payload

        self.write_pe({1: self.icons})
        dll = self.path.with_name("pdfium.dll")
        dll.write_bytes(b"neutral DLL fixture")
        notices = self.path.with_name(NOTICES)
        notices.write_bytes(b"PDFium license fixture")
        expected = ExpectedPayload(
            frames=self.icons, exe_sha=sha256_file(self.path), dll_sha=sha256_file(dll),
            notices_sha=sha256_file(notices),
        )
        self.assertEqual(verify_payload(self.path, expected), 1)
        notices.unlink()
        with self.assertRaisesRegex(SystemExit, "LICENSES"):
            verify_payload(self.path, expected)
        notices.write_bytes(b"PDFium license fixture")
        dll.write_bytes(b"another DLL")
        with self.assertRaisesRegex(SystemExit, "pdfium"):
            verify_payload(self.path, expected)
        dll.write_bytes(b"neutral DLL fixture")
        with self.path.open("ab") as exe:
            exe.write(b"another build")
        with self.assertRaisesRegex(SystemExit, "release"):
            verify_payload(self.path, expected)

    def test_duplicate_size_cannot_fill_a_missing_size(self):
        self.write_pe({1: [16, 20, 24, 32, 40, 48, 64, 64]})
        with self.assertRaisesRegex(SystemExit, "64px"):
            verify_executable(self.path, self.icons)

    def test_incomplete_default_group_cannot_hide_behind_another_group(self):
        self.write_pe({1: [16, 32], 2: self.icons})
        with self.assertRaisesRegex(SystemExit, "sizes"):
            verify_executable(self.path, self.icons)

    def test_corrupt_individual_image_fails_even_with_intact_directory(self):
        self.write_pe({1: self.icons}, corrupt=20)
        with self.assertRaisesRegex(SystemExit, "20px"):
            verify_executable(self.path, self.icons)


class NsisReferences(unittest.TestCase):
    # Excerpt from cargo-packager 0.11.8's installer.nsi, without machine-specific paths.
    script = f'''!define INSTALLERICON "{str(ICO).replace("$", "$$")}"
''' + r'''!define MAINBINARYNAME "mosaic-app"
!define IDENTIFIER "io.mosaic.desktop"
!if "${INSTALLERICON}" != ""
  !define MUI_ICON "${INSTALLERICON}"
!endif

  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayVersion" "${VERSION}"

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  ApplicationID::Set "$DESKTOP\${PRODUCTNAME}.lnk" "${IDENTIFIER}"
FunctionEnd

Function CreateStartMenuShortcut
  CreateDirectory "$SMPROGRAMS\$AppStartMenuFolder"
  CreateShortcut "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  ApplicationID::Set "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "${IDENTIFIER}"
FunctionEnd
'''

    def test_nsis_rejects_shortcut_with_icon_override(self):
        verify_nsis(self.script)
        bad = self.script.replace('.exe"\n  ApplicationID', '.exe" "" "other.ico"\n  ApplicationID')
        with self.assertRaisesRegex(SystemExit, "shortcut"):
            verify_nsis(bad)

    def test_nsis_rejects_duplicate_or_overriding_writes(self):
        verify_nsis(self.script)
        for extra, error in (
            (r'CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"', "shortcut"),
            (r'CreateShortCut  "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "other.ico"', "shortcut"),
            (r'CreateShortcut "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "other.exe"', "shortcut"),
            (r'ApplicationID::Set "$DESKTOP\${PRODUCTNAME}.lnk" "other.app"', "shortcut"),
            (r'WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" "other.ico"', "DisplayIcon"),
            (r'WriteRegExpandStr SHCTX "${UNINSTKEY}" "displayicon" "other.exe,1"', "DisplayIcon"),
        ):
            with self.subTest(extra=extra), self.assertRaisesRegex(SystemExit, error):
                verify_nsis(self.script + extra)


@unittest.skipUnless(sys.platform == "win32", "Windows Installer required")
class InstallerReferences(unittest.TestCase):
    def test_msi_rejects_wrong_product_stream_or_shortcut_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            msi = Path(tmp) / "sample.msi"
            self.make_database(msi, ICO, "[!Path]")
            verify_msi(msi)
            self.make_database(msi, ICO.with_suffix(".png"), "[!Path]")
            with self.assertRaisesRegex(SystemExit, "PixelMark"):
                verify_msi(msi)
            self.make_database(msi, ICO, "[!Other]")
            with self.assertRaisesRegex(SystemExit, "shortcut"):
                verify_msi(msi)
            self.make_database(msi, ICO, "[!Path]", start_icon="Absent")
            with self.assertRaisesRegex(SystemExit, "shortcut"):
                verify_msi(msi)

    def make_database(self, path, icon, target, start_icon="Brand"):
        # Build real database tables and an Icon stream, never an installable product.
        api = ctypes.WinDLL("msi")
        db = ctypes.c_uint()
        self.assertEqual(api.MsiOpenDatabaseW(str(path), 3, ctypes.byref(db)), 0)
        stream = api.MsiCreateRecord(1)
        try:
            self.assertEqual(api.MsiRecordSetStreamW(stream, 1, str(icon)), 0)
            for sql in [
                "CREATE TABLE `Property` (`Property` CHAR(72) NOT NULL, `Value` CHAR(72) PRIMARY KEY `Property`)",
                "INSERT INTO `Property` (`Property`, `Value`) VALUES ('ARPPRODUCTICON', 'Brand')",
                "CREATE TABLE `Icon` (`Name` CHAR(72) NOT NULL, `Data` OBJECT NOT NULL PRIMARY KEY `Name`)",
                "INSERT INTO `Icon` (`Name`, `Data`) VALUES ('Brand', ?)",
                "CREATE TABLE `File` (`File` CHAR(72) NOT NULL, `FileName` CHAR(255) PRIMARY KEY `File`)",
                "INSERT INTO `File` (`File`, `FileName`) VALUES ('Path', 'mosaic-app.exe')",
                "CREATE TABLE `Shortcut` (`Shortcut` CHAR(72) NOT NULL, `Target` CHAR(72), `Icon_` CHAR(72), `IconIndex` SHORT PRIMARY KEY `Shortcut`)",
                f"INSERT INTO `Shortcut` (`Shortcut`, `Target`, `Icon_`) VALUES ('ApplicationStartMenuShortcut', '[!Path]', '{start_icon}')",
                f"INSERT INTO `Shortcut` (`Shortcut`, `Target`) VALUES ('ApplicationDesktopShortcut', '{target}')",
                "CREATE TABLE `MsiShortcutProperty` (`Shortcut_` CHAR(72) NOT NULL, `PropertyKey` CHAR(72), `PropVariantValue` CHAR(72) PRIMARY KEY `Shortcut_`)",
                "INSERT INTO `MsiShortcutProperty` (`Shortcut_`, `PropertyKey`, `PropVariantValue`) VALUES ('ApplicationStartMenuShortcut', 'System.AppUserModel.ID', 'io.mosaic.desktop')",
            ]:
                view = ctypes.c_uint()
                self.assertEqual(api.MsiDatabaseOpenViewW(db, sql, ctypes.byref(view)), 0, sql)
                try:
                    self.assertEqual(api.MsiViewExecute(view, stream if "?" in sql else 0), 0, sql)
                finally:
                    api.MsiCloseHandle(view)
            self.assertEqual(api.MsiDatabaseCommit(db), 0)
        finally:
            api.MsiCloseHandle(stream)
            api.MsiCloseHandle(db)


if __name__ == "__main__":
    unittest.main()
