#!/usr/bin/env python3
"""Stage the bundled bblanchon/pdfium-binaries Windows release, strictly offline."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import tarfile
from pathlib import Path

# Matches pdfium-render 0.9.8's default pdfium_8179 bindings.
PDFIUM_TAG = "chromium/8179"
BUNDLE_DIR = Path("assets/pdfium") / PDFIUM_TAG.replace("/", "-")
PDFIUM_DLL_MEMBER = "bin/pdfium.dll"
NOTICES = "PDFium-LICENSES.txt"
PINNED_ARCHIVES = {
    "x64": {
        "archive_name": "pdfium-win-x64.tgz",
        "sha256": "836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6",
        "dll_sha256": "b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965",
    },
    "arm64": {
        "archive_name": "pdfium-win-arm64.tgz",
        "sha256": "9c659bf0cd9bdefcbf7ec0e4b1675c2961e0fdfd4ce097b411efd9742832fe06",
        "dll_sha256": "c46794087ccaa8023e7960743482820140341bf3a7a1650dec33d2af0619a114",
    },
}


def detect_host_arch() -> str:
    machine = platform.machine().strip().lower()
    if machine in ("amd64", "x86_64", "x64"):
        return "x64"
    if machine in ("arm64", "aarch64"):
        return "arm64"
    raise SystemExit(f"Unsupported Windows architecture: {machine}")


def sha256_file(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def stage_bytes(path: Path, data: bytes, verify_only: bool) -> None:
    if path.is_file() and path.read_bytes() == data:
        return
    if verify_only:
        raise SystemExit(f"Missing or mismatched PDFium file: {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f"{path.name}.tmp.{os.getpid()}")
    try:
        tmp.write_bytes(data)
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)


def stage_dll(
    source: tarfile.TarFile | Path, path: Path, expected: str, verify_only: bool
) -> None:
    if path.is_file() and sha256_file(path) == expected:
        return
    if verify_only:
        raise SystemExit(f"Missing or mismatched PDFium DLL: {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f"{path.name}.tmp.{os.getpid()}")
    try:
        if isinstance(source, Path):
            stream = source.open("rb")
        else:
            member = source.getmember(PDFIUM_DLL_MEMBER)
            if not member.isfile():
                raise SystemExit(f"Invalid PDFium archive member: {member.name}")
            stream = source.extractfile(member)
        with stream as src, tmp.open("wb") as dest:
            shutil.copyfileobj(src, dest, length=1024 * 1024)
        if sha256_file(tmp) != expected:
            raise SystemExit("Bundled pdfium.dll failed SHA-256 verification.")
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)


def license_notices(archive: tarfile.TarFile) -> bytes:
    parts = []
    for member in archive:
        if member.isfile() and (member.name == "LICENSE" or member.name.startswith("licenses/")):
            with archive.extractfile(member) as src:
                parts.append(member.name.encode() + b"\n\n" + src.read())
    return b"\n\n".join(parts)


def stage_pdfium(
    root: Path,
    arch: str,
    spec: dict[str, str],
    *,
    dest_dir: Path | None = None,
    verify_only: bool = False,
) -> None:
    bundle = root / BUNDLE_DIR / spec["archive_name"]
    if not bundle.is_file():
        raise SystemExit(f"Missing offline PDFium bundle for {arch}: {bundle}. Restore it locally.")
    if sha256_file(bundle) != spec["sha256"]:
        raise SystemExit(f"PDFium bundle failed SHA-256 verification: {bundle}. Restore it locally.")

    target = root / "target"
    stage = target / "pdfium" / f"win-{arch}"
    destinations = [dest_dir] if dest_dir else [
        stage, target / "debug", target / "debug/deps", target / "release"
    ]
    with tarfile.open(bundle, mode="r:gz") as archive:
        notices = license_notices(archive)
        source: tarfile.TarFile | Path = archive
        for directory in destinations:
            dll = directory / "pdfium.dll"
            stage_dll(source, dll, spec["dll_sha256"], verify_only)
            stage_bytes(directory / NOTICES, notices, verify_only)
            source = destinations[0] / "pdfium.dll"

    if dest_dir is None:
        dll = stage / "pdfium.dll"
        manifest = {
            "tag": PDFIUM_TAG,
            "arch": arch,
            "archive_name": spec["archive_name"],
            "archive_rel_path": bundle.relative_to(root).as_posix(),
            "archive_sha256": spec["sha256"],
            "dll_member": PDFIUM_DLL_MEMBER,
            "dll_rel_path": dll.relative_to(root).as_posix(),
            "dll_sha256": spec["dll_sha256"],
            "dll_size": dll.stat().st_size,
            "notices_sha256": hashlib.sha256(notices).hexdigest(),
        }
        stage_bytes(stage / "MANIFEST.json", (json.dumps(manifest, indent=2) + "\n").encode(), verify_only)
    print(f"OK: bundled PDFium {PDFIUM_TAG} ({arch}), SHA-256 verified offline")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=sorted(PINNED_ARCHIVES), help="Default: host architecture.")
    parser.add_argument("--dest-dir", type=Path, help="Stage only beside this Cargo profile's executable.")
    parser.add_argument("--verify-only", action="store_true", help="Check without writing any files.")
    args = parser.parse_args()
    arch = args.arch or detect_host_arch()
    stage_pdfium(
        Path(__file__).resolve().parent.parent, arch, PINNED_ARCHIVES[arch],
        dest_dir=args.dest_dir, verify_only=args.verify_only,
    )


if __name__ == "__main__":
    main()
