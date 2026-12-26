#!/usr/bin/env python3
"""Build and verify Windows NSIS (Simplified Chinese) and MSI installers for Mosaic.

Reuses `scripts/fetch_pdfium.py` and `target/pdfium/win-<arch>/MANIFEST.json` without
duplicating PDFium pin constants, bundles `mosaic-app.exe` + icons + verified
`pdfium.dll` directly side-by-side in the install directory via `cargo-packager`,
inspects generated installer payloads, and executes an isolated staging smoke check
with zero `PATH` dependency.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

FORMAT_ALIASES: dict[str, str] = {
    "nsis": "nsis",
    "msi": "wix",
    "wix": "wix",
}


def repo_root() -> Path:
    return Path(__file__).resolve().parent.parent


def rel_posix(path: Path, root: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return path.name


def detect_host_arch() -> str:
    machine = platform.machine().strip().lower()
    if machine in ("amd64", "x86_64", "x64"):
        return "x64"
    if machine in ("arm64", "aarch64"):
        return "arm64"
    raise SystemExit(
        f"Unsupported host architecture `{platform.machine()}`; pass --arch x64 or --arch arm64."
    )


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest().lower()


def copy_atomic(src: Path, dst: Path) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    tmp = dst.with_name(f"{dst.name}.tmp.{os.getpid()}")
    try:
        shutil.copyfile(src, tmp)
        os.replace(tmp, dst)
    except OSError:
        tmp.unlink(missing_ok=True)
        raise


def run_checked(
    cmd: list[str], cwd: Path, label: str, *, capture: bool = False
) -> subprocess.CompletedProcess[str]:
    print(f"==> {label}: {' '.join(cmd)}", flush=True)
    proc = subprocess.run(cmd, cwd=str(cwd), capture_output=capture, text=True)
    if proc.returncode != 0:
        if capture:
            if proc.stdout:
                print(proc.stdout, end="", flush=True)
            if proc.stderr:
                print(proc.stderr, end="", file=sys.stderr, flush=True)
        raise SystemExit(f"{label} failed with exit code {proc.returncode}.")
    return proc


def parse_formats(raw: str) -> list[str]:
    formats: list[str] = []
    for token in raw.split(","):
        item = token.strip().lower()
        if not item:
            continue
        mapped = FORMAT_ALIASES.get(item)
        if mapped is None:
            raise SystemExit(
                f"Unsupported format `{item}`. Supported values: nsis, msi (alias: wix)."
            )
        if mapped not in formats:
            formats.append(mapped)
    if not formats:
        raise SystemExit("At least one package format must be specified via --formats.")
    return formats


def load_packager_config(root: Path) -> dict:
    config_path = root / "Packager.toml"
    if not config_path.is_file():
        raise SystemExit("Missing root `Packager.toml`.")
    config = tomllib.loads(config_path.read_text(encoding="utf-8"))

    resources = config.get("resources", [])
    has_root_pdfium = any(
        isinstance(entry, dict)
        and str(entry.get("target", "")).replace("\\", "/") == "pdfium.dll"
        for entry in resources
    )
    if not has_root_pdfium:
        raise SystemExit(
            "Packager.toml must map `pdfium.dll` directly to `target = \"pdfium.dll\"` "
            "so it lands beside `mosaic-app.exe`."
        )
    return config


def step1_fetch_and_verify_pdfium(root: Path, arch: str) -> tuple[dict, Path]:
    run_checked(
        [sys.executable, "scripts/fetch_pdfium.py", "--arch", arch],
        cwd=root,
        label="Step 1: Fetch & verify pinned PDFium",
    )

    manifest_path = root / "target" / "pdfium" / f"win-{arch}" / "MANIFEST.json"
    if not manifest_path.is_file():
        raise SystemExit(
            f"Missing PDFium manifest: {rel_posix(manifest_path, root)}"
        )
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))

    if manifest.get("arch") != arch:
        raise SystemExit(
            f"PDFium manifest arch mismatch: expected `{arch}`, got `{manifest.get('arch')}`."
        )
    expected_sha = str(manifest.get("dll_sha256", "")).lower()
    if len(expected_sha) != 64:
        raise SystemExit("PDFium manifest is missing a valid 64-char `dll_sha256`.")

    dll_rel = manifest.get("dll_rel_path")
    if not isinstance(dll_rel, str) or not dll_rel:
        raise SystemExit("PDFium manifest is missing `dll_rel_path`.")
    dll_path = root / dll_rel
    if not dll_path.is_file():
        raise SystemExit(f"Missing verified PDFium DLL at `{dll_rel}`.")

    actual_sha = sha256_file(dll_path)
    if actual_sha != expected_sha:
        raise SystemExit(
            f"PDFium DLL SHA-256 mismatch at `{dll_rel}`:\n"
            f"  expected: {expected_sha}\n"
            f"  actual:   {actual_sha}"
        )

    expected_size = int(manifest.get("dll_size", 0))
    actual_size = dll_path.stat().st_size
    if expected_size <= 0 or actual_size != expected_size:
        raise SystemExit(
            f"PDFium DLL size mismatch at `{dll_rel}`: expected {expected_size}, got {actual_size}."
        )

    print(
        f"Verified PDFium {manifest.get('tag')} ({arch}): "
        f"{dll_rel} ({actual_size:,} bytes, sha256={actual_sha})"
    )
    return manifest, dll_path


def step2_build_and_stage_release(
    root: Path,
    manifest: dict,
    verified_dll: Path,
    skip_build: bool,
) -> tuple[Path, Path]:
    if skip_build:
        print("==> Step 2: Skipping release Cargo build (--skip-build)")
    else:
        run_checked(
            ["cargo", "build", "--release", "-p", "mosaic-app"],
            cwd=root,
            label="Step 2: Build release mosaic-app.exe",
        )

    exe_path = root / "target" / "release" / "mosaic-app.exe"
    if not exe_path.is_file() or exe_path.stat().st_size == 0:
        raise SystemExit(
            f"Missing or empty release binary: {rel_posix(exe_path, root)}"
        )

    expected_sha = str(manifest["dll_sha256"]).lower()
    release_dll = root / "target" / "release" / "pdfium.dll"
    if not release_dll.is_file() or sha256_file(release_dll) != expected_sha:
        copy_atomic(verified_dll, release_dll)
    actual_sha = sha256_file(release_dll)
    if actual_sha != expected_sha:
        raise SystemExit(
            f"Staged `{rel_posix(release_dll, root)}` SHA-256 mismatch: "
            f"expected {expected_sha}, got {actual_sha}"
        )

    print(
        f"Release artifacts ready: {rel_posix(exe_path, root)} "
        f"({exe_path.stat().st_size:,} bytes), "
        f"{rel_posix(release_dll, root)} (sha256={actual_sha[:12]}...)"
    )
    return exe_path, release_dll


def step3_run_cargo_packager(root: Path, packager_formats: list[str]) -> None:
    formats_arg = ",".join(packager_formats)
    run_checked(
        [
            "cargo",
            "packager",
            "--release",
            "--config",
            "Packager.toml",
            "--formats",
            formats_arg,
        ],
        cwd=root,
        label=f"Step 3: Build installers via cargo-packager ({formats_arg})",
    )


def parse_pe_imported_dlls(pe_path: Path) -> list[str]:
    """Read imported DLL names from a Windows PE32/PE32+ executable using stdlib only."""
    data = pe_path.read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise SystemExit(f"{pe_path.name} is not a valid Windows PE binary (missing MZ header).")
    pe_offset = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe_offset : pe_offset + 4] != b"PE\x00\x00":
        raise SystemExit(f"{pe_path.name} is not a valid Windows PE binary (missing PE signature).")

    coff_offset = pe_offset + 4
    _, num_sections, _, _, _, opt_header_size, _ = struct.unpack_from("<HHIIIHH", data, coff_offset)
    opt_offset = coff_offset + 20
    magic = struct.unpack_from("<H", data, opt_offset)[0]
    if magic == 0x20B:  # PE32+ (64-bit)
        data_dir_offset = opt_offset + 112
    elif magic == 0x10B:  # PE32 (32-bit)
        data_dir_offset = opt_offset + 96
    else:
        raise SystemExit(f"Unexpected PE optional header magic 0x{magic:04x} in {pe_path.name}.")

    import_rva, import_size = struct.unpack_from("<II", data, data_dir_offset + 8)
    if import_rva == 0 or import_size == 0:
        return []

    sections_offset = opt_offset + opt_header_size
    sections: list[tuple[int, int, int, int]] = []
    for i in range(num_sections):
        sec_off = sections_offset + i * 40
        vsize, vaddr, raw_size, raw_ptr = struct.unpack_from("<IIII", data, sec_off + 8)
        sections.append((vaddr, max(vsize, raw_size), raw_ptr, raw_size))

    def rva_to_offset(rva: int) -> int | None:
        for vaddr, span, raw_ptr, raw_size in sections:
            if vaddr <= rva < vaddr + span:
                delta = rva - vaddr
                if delta < raw_size:
                    return raw_ptr + delta
        return None

    desc_off = rva_to_offset(import_rva)
    if desc_off is None:
        return []

    imported: list[str] = []
    while desc_off + 20 <= len(data):
        orig_first_thunk, _, _, name_rva, first_thunk = struct.unpack_from("<IIIII", data, desc_off)
        if orig_first_thunk == 0 and name_rva == 0 and first_thunk == 0:
            break
        name_off = rva_to_offset(name_rva)
        if name_off is not None:
            end = data.find(b"\x00", name_off)
            if end != -1:
                imported.append(data[name_off:end].decode("ascii", errors="replace"))
        desc_off += 20
    return imported


def verify_nsis_installer(
    root: Path,
    out_dir: Path,
    installer_path: Path,
    arch: str,
    main_bin_name: str,
    expected_dll_sha: str,
) -> dict[str, object]:
    if not installer_path.is_file() or installer_path.stat().st_size == 0:
        raise SystemExit(
            f"Expected NSIS installer missing or empty: {rel_posix(installer_path, root)}"
        )

    nsi_script = out_dir / ".cargo-packager" / "nsis" / arch / "installer.nsi"
    if not nsi_script.is_file():
        raise SystemExit(f"Missing NSIS intermediate script: {rel_posix(nsi_script, root)}")
    nsi_text = nsi_script.read_text(encoding="utf-16")

    if '!insertmacro MUI_LANGUAGE "SimpChinese"' not in nsi_text:
        raise SystemExit("NSIS script is missing Simplified Chinese language macro (`SimpChinese`).")
    if 'File /a "/oname=pdfium.dll"' not in nsi_text:
        raise SystemExit(
            "NSIS script does not place `pdfium.dll` directly into `$INSTDIR` via `/oname=pdfium.dll`."
        )
    if 'CreateDirectory "$INSTDIR\\' in nsi_text:
        raise SystemExit("NSIS script unexpectedly creates nested resource subdirectories in `$INSTDIR`.")

    extracted_proof = "installer.nsi verified"
    seven_zip = shutil.which("7z")
    if seven_zip:
        listing = subprocess.run(
            [seven_zip, "l", "-slt", str(installer_path)],
            capture_output=True,
            text=True,
        )
        if listing.returncode != 0:
            raise SystemExit(f"7z inspection of NSIS installer failed:\n{listing.stderr}")

        archive_paths = [
            line.split(" = ", 1)[1].strip().replace("\\", "/")
            for line in listing.stdout.splitlines()
            if line.startswith("Path = ")
        ]
        exe_name = f"{main_bin_name}.exe"
        if exe_name not in archive_paths or "pdfium.dll" not in archive_paths:
            raise SystemExit(
                f"NSIS archive root is missing `{exe_name}` or `pdfium.dll`. "
                f"Found paths: {archive_paths[:20]}"
            )

        with tempfile.TemporaryDirectory(prefix="mosaic-nsis-inspect-") as tmp:
            extract = subprocess.run(
                [seven_zip, "x", "-y", f"-o{tmp}", str(installer_path), exe_name, "pdfium.dll"],
                capture_output=True,
                text=True,
            )
            if extract.returncode != 0:
                raise SystemExit(f"7z extraction from NSIS installer failed:\n{extract.stderr}")
            extracted_dll = Path(tmp) / "pdfium.dll"
            extracted_exe = Path(tmp) / exe_name
            if not extracted_exe.is_file() or not extracted_dll.is_file():
                raise SystemExit("NSIS root extraction did not produce side-by-side exe and pdfium.dll.")
            actual_sha = sha256_file(extracted_dll)
            if actual_sha != expected_dll_sha:
                raise SystemExit(
                    f"NSIS bundled `pdfium.dll` SHA-256 mismatch: expected {expected_dll_sha}, got {actual_sha}"
                )
            extracted_proof = f"7z root extract verified (pdfium.dll sha256={actual_sha[:12]}... beside {exe_name})"

    return {
        "format": "nsis",
        "path": rel_posix(installer_path, root),
        "size_bytes": installer_path.stat().st_size,
        "sha256": sha256_file(installer_path),
        "pdfium_placement_proof": extracted_proof,
    }


def verify_msi_installer(
    root: Path,
    out_dir: Path,
    installer_path: Path,
    arch: str,
    main_bin_name: str,
    expected_dll_sha: str,
) -> dict[str, object]:
    if not installer_path.is_file() or installer_path.stat().st_size == 0:
        raise SystemExit(
            f"Expected MSI installer missing or empty: {rel_posix(installer_path, root)}"
        )

    wix_dir = out_dir / ".cargo-packager" / "wix" / arch
    main_wxs = wix_dir / "main.wxs"
    locale_wxl = wix_dir / "locale.wxl"
    if not main_wxs.is_file() or not locale_wxl.is_file():
        raise SystemExit(f"Missing WiX intermediate files in {rel_posix(wix_dir, root)}.")

    locale_text = locale_wxl.read_text(encoding="utf-8")
    if 'Culture="zh-cn"' not in locale_text or ">2052<" not in locale_text:
        raise SystemExit("WiX locale.wxl is missing zh-CN (LangId 2052) localization.")

    tree = ET.parse(main_wxs)
    xml_root = tree.getroot()
    ns = {"wix": "http://schemas.microsoft.com/wix/2006/wi"}
    install_dir_ref = None
    for elem in xml_root.findall(".//wix:DirectoryRef", ns):
        if elem.attrib.get("Id") == "INSTALLDIR":
            install_dir_ref = elem
            break
    if install_dir_ref is None:
        raise SystemExit("WiX main.wxs is missing `<DirectoryRef Id=\"INSTALLDIR\">`.")

    direct_files: list[str] = []
    for comp in install_dir_ref.findall("wix:Component", ns):
        for file_elem in comp.findall("wix:File", ns):
            src = file_elem.attrib.get("Source", "")
            direct_files.append(Path(src).name.lower())

    exe_name = f"{main_bin_name}.exe"
    if exe_name.lower() not in direct_files or "pdfium.dll" not in direct_files:
        raise SystemExit(
            f"WiX INSTALLDIR direct components must include both `{exe_name}` and `pdfium.dll`; "
            f"found {direct_files}"
        )

    nested_dirs = install_dir_ref.findall("wix:Directory", ns)
    if nested_dirs:
        raise SystemExit("WiX INSTALLDIR unexpectedly contains nested resource `<Directory>` elements.")

    msi_proof = "main.wxs INSTALLDIR direct Component verified"
    msiexec = shutil.which("msiexec")
    if msiexec and os.name == "nt":
        with tempfile.TemporaryDirectory(prefix="mosaic-msi-inspect-") as tmp:
            extract_dir = Path(tmp) / "admin"
            extract_dir.mkdir(parents=True, exist_ok=True)
            proc = subprocess.run(
                [
                    msiexec,
                    "/a",
                    str(installer_path.resolve()),
                    "/qn",
                    f"TARGETDIR={extract_dir.resolve()}",
                ],
                capture_output=True,
                text=True,
            )
            if proc.returncode != 0:
                raise SystemExit(
                    f"msiexec administrative extract verification failed (rc={proc.returncode}): "
                    f"{proc.stderr.strip()}"
                )
            found_exes = list(extract_dir.rglob(exe_name))
            if len(found_exes) != 1:
                raise SystemExit(
                    f"Expected exactly 1 `{exe_name}` in MSI administrative layout, found {len(found_exes)}."
                )
            install_subdir = found_exes[0].parent
            extracted_dll = install_subdir / "pdfium.dll"
            if not extracted_dll.is_file():
                raise SystemExit(
                    f"MSI administrative layout does NOT place `pdfium.dll` beside `{exe_name}` "
                    f"(dir contents: {[p.name for p in install_subdir.iterdir()]})"
                )
            actual_sha = sha256_file(extracted_dll)
            if actual_sha != expected_dll_sha:
                raise SystemExit(
                    f"MSI bundled `pdfium.dll` SHA-256 mismatch: expected {expected_dll_sha}, got {actual_sha}"
                )
            rel_layout = install_subdir.relative_to(extract_dir).as_posix()
            msi_proof = (
                f"msiexec /a layout verified (`{rel_layout}/{exe_name}` + "
                f"`{rel_layout}/pdfium.dll`, sha256={actual_sha[:12]}...)"
            )

    return {
        "format": "msi",
        "path": rel_posix(installer_path, root),
        "size_bytes": installer_path.stat().st_size,
        "sha256": sha256_file(installer_path),
        "pdfium_placement_proof": msi_proof,
    }


def step4_isolated_staging_smoke(
    root: Path,
    exe_path: Path,
    release_dll: Path,
    expected_dll_sha: str,
) -> dict[str, object]:
    print("==> Step 4: Isolated staging smoke verification (zero external PATH)")
    imported_dlls = parse_pe_imported_dlls(exe_path)
    imported_lower = {name.lower() for name in imported_dlls}
    if any("webview2" in name for name in imported_lower):
        raise SystemExit(f"Release binary unexpectedly imports WebView2: {imported_dlls}")
    if "pdfium.dll" in imported_lower:
        raise SystemExit(
            "Release binary must load `pdfium.dll` dynamically from `<exe_dir>/pdfium.dll`, "
            "not via static PE import."
        )

    with tempfile.TemporaryDirectory(prefix="mosaic-isolated-smoke-") as tmp:
        stage_dir = Path(tmp)
        staged_exe = stage_dir / exe_path.name
        staged_dll = stage_dir / "pdfium.dll"
        shutil.copyfile(exe_path, staged_exe)
        shutil.copyfile(release_dll, staged_dll)

        staged_sha = sha256_file(staged_dll)
        if staged_sha != expected_dll_sha:
            raise SystemExit(
                f"Isolated staged `pdfium.dll` SHA-256 mismatch: "
                f"expected {expected_dll_sha}, got {staged_sha}"
            )

        # Spawn a clean child Python process with empty PATH to prove staged `pdfium.dll`
        # initializes PDFium cleanly from `<staged_dir>/pdfium.dll` with zero PATH dependency.
        clean_env = {"PATH": ""}
        if "SystemRoot" in os.environ:
            clean_env["SystemRoot"] = os.environ["SystemRoot"]
        if "WINDIR" in os.environ:
            clean_env["WINDIR"] = os.environ["WINDIR"]

        probe_code = (
            "import ctypes, sys; "
            "dll = ctypes.WinDLL(sys.argv[1]); "
            "dll.FPDF_InitLibrary.restype = None; "
            "dll.FPDF_DestroyLibrary.restype = None; "
            "dll.FPDF_InitLibrary(); "
            "dll.FPDF_DestroyLibrary(); "
            "print('PDFIUM_INIT_OK')"
        )
        proc = subprocess.run(
            [sys.executable, "-c", probe_code, str(staged_dll)],
            cwd=str(stage_dir),
            env=clean_env,
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0 or "PDFIUM_INIT_OK" not in proc.stdout:
            raise SystemExit(
                "Isolated zero-PATH PDFium DLL load smoke test failed:\n"
                f"  stdout: {proc.stdout.strip()}\n"
                f"  stderr: {proc.stderr.strip()}"
            )

    # Also verify Mosaic's Rust resolver contract (`mosaic_core::pdf::resolve_pdfium_dll_path_from`).
    resolver_test = (
        "pdf::tests::dll_resolver_checks_exe_dir_parent_and_dev_stage_without_system_path"
    )
    proc = run_checked(
        [
            "cargo",
            "test",
            "--release",
            "-p",
            "mosaic-core",
            "--lib",
            resolver_test,
            "--",
            "--exact",
        ],
        cwd=root,
        label="Step 4b: Verify Rust pdf.rs `<exe_dir>/pdfium.dll` resolver without PATH",
        capture=True,
    )
    if "1 passed" not in proc.stdout:
        raise SystemExit(
            f"Expected `1 passed` for `{resolver_test}`, got:\n{proc.stdout.strip()}"
        )

    return {
        "staged_dll_sha256": expected_dll_sha,
        "pe_imports_count": len(imported_dlls),
        "webview2_dependency": False,
        "zero_path_pdfium_init": True,
        "rust_pdf_resolver_verified": True,
    }


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Build and verify Mosaic Windows NSIS and MSI installers with bundled PDFium."
    )
    parser.add_argument(
        "--formats",
        default="nsis,msi",
        help="Comma-separated installer formats to build: nsis, msi (or wix). Default: nsis,msi",
    )
    parser.add_argument(
        "--skip-build",
        action="store_true",
        help="Skip `cargo build --release -p mosaic-app` and package the existing release executable.",
    )
    parser.add_argument(
        "--arch",
        choices=("x64", "arm64"),
        default=None,
        help="Target Windows architecture (default: auto-detect host arch).",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    root = repo_root()
    arch = args.arch or detect_host_arch()
    packager_formats = parse_formats(args.formats)
    config = load_packager_config(root)

    version = str(config["version"])
    out_dir = root / str(config.get("out-dir") or config.get("outDir") or "target/release/packager")
    binaries = config.get("binaries", [])
    main_bin = next((b for b in binaries if b.get("main")), None)
    if not main_bin or not main_bin.get("path"):
        raise SystemExit("Packager.toml is missing a `main = true` binary entry.")
    main_bin_name = Path(str(main_bin["path"])).stem

    manifest, verified_dll = step1_fetch_and_verify_pdfium(root, arch)
    expected_dll_sha = str(manifest["dll_sha256"]).lower()
    exe_path, release_dll = step2_build_and_stage_release(
        root, manifest, verified_dll, skip_build=args.skip_build
    )
    step3_run_cargo_packager(root, packager_formats)

    verified_artifacts: list[dict[str, object]] = []
    if "nsis" in packager_formats:
        nsis_path = out_dir / f"{main_bin_name}_{version}_{arch}-setup.exe"
        verified_artifacts.append(
            verify_nsis_installer(
                root, out_dir, nsis_path, arch, main_bin_name, expected_dll_sha
            )
        )
    if "wix" in packager_formats:
        wix_langs = config.get("wix", {}).get("languages") or ["en-US"]
        for lang_entry in wix_langs:
            lang = lang_entry["identifier"] if isinstance(lang_entry, dict) else str(lang_entry)
            msi_path = out_dir / f"{main_bin_name}_{version}_{arch}_{lang}.msi"
            verified_artifacts.append(
                verify_msi_installer(
                    root, out_dir, msi_path, arch, main_bin_name, expected_dll_sha
                )
            )

    smoke_summary = step4_isolated_staging_smoke(root, exe_path, release_dll, expected_dll_sha)

    summary = {
        "product": config.get("product-name") or config.get("productName"),
        "version": version,
        "arch": arch,
        "pdfium_tag": manifest.get("tag"),
        "pdfium_dll_sha256": expected_dll_sha,
        "installers": verified_artifacts,
        "isolated_smoke": smoke_summary,
    }
    print("\n=== Mosaic Windows Packaging Summary ===")
    print(json.dumps(summary, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
