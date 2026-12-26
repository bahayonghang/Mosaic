#!/usr/bin/env python3
"""Fetch, SHA-256 verify, and stage pinned Windows PDFium binaries for Mosaic.

Pins `bblanchon/pdfium-binaries` release tag `chromium/8179` (1:1 parity with
`pdfium-render 0.9.8`'s default `pdfium_8179` feature) and stages `pdfium.dll`
inside gitignored `target/` without relying on system `PATH`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import sys
import tarfile
import urllib.error
import urllib.request
from pathlib import Path

PDFIUM_TAG = "chromium/8179"
PDFIUM_CACHE_SUBDIR = "chromium-8179"
PDFIUM_DLL_MEMBER = "bin/pdfium.dll"

PINNED_ARCHIVES: dict[str, dict[str, str]] = {
    "x64": {
        "archive_name": "pdfium-win-x64.tgz",
        "url": "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-win-x64.tgz",
        "sha256": "836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6",
    },
    "arm64": {
        "archive_name": "pdfium-win-arm64.tgz",
        "url": "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-win-arm64.tgz",
        "sha256": "9c659bf0cd9bdefcbf7ec0e4b1675c2961e0fdfd4ce097b411efd9742832fe06",
    },
}

STAGE_REL_PATHS = (
    Path("target/debug/pdfium.dll"),
    Path("target/debug/deps/pdfium.dll"),
    Path("target/release/pdfium.dll"),
)


def repo_root() -> Path:
    return Path(__file__).resolve().parent.parent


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


def verify_sha256_or_delete(path: Path, expected_sha256: str, label: str) -> None:
    actual = sha256_file(path)
    if actual != expected_sha256.lower():
        try:
            path.unlink(missing_ok=True)
        except OSError:
            pass
        raise SystemExit(
            f"SHA-256 verification FAILED for {label} ({path.name}):\n"
            f"  expected: {expected_sha256.lower()}\n"
            f"  actual:   {actual}\n"
            "Corrupt file has been deleted."
        )


def download_archive(url: str, dest: Path, expected_sha256: str) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    part_path = dest.with_name(f"{dest.name}.part")
    part_path.unlink(missing_ok=True)

    print(f"Downloading {url} ...")
    req = urllib.request.Request(
        url,
        headers={"User-Agent": "Mosaic-fetch-pdfium/1.0"},
    )
    try:
        with urllib.request.urlopen(req, timeout=120) as resp, part_path.open("wb") as out:
            shutil.copyfileobj(resp, out, length=1024 * 1024)
    except (urllib.error.URLError, OSError) as exc:
        part_path.unlink(missing_ok=True)
        raise SystemExit(f"Failed to download PDFium archive from {url}: {exc}") from exc

    verify_sha256_or_delete(part_path, expected_sha256, dest.name)
    os.replace(part_path, dest)
    print(f"Verified archive SHA-256: {expected_sha256}")


def extract_pdfium_dll(archive_path: Path, dll_dest: Path) -> str:
    dll_dest.parent.mkdir(parents=True, exist_ok=True)
    tmp_dest = dll_dest.with_name(f"{dll_dest.name}.tmp")
    tmp_dest.unlink(missing_ok=True)

    with tarfile.open(archive_path, mode="r:gz") as tf:
        target_member = None
        for member in tf.getmembers():
            normalized = member.name.lstrip("./").replace("\\", "/")
            if normalized == PDFIUM_DLL_MEMBER and member.isfile():
                target_member = member
                break
        if target_member is None:
            raise SystemExit(
                f"Expected `{PDFIUM_DLL_MEMBER}` inside {archive_path.name}, but member was missing."
            )
        src = tf.extractfile(target_member)
        if src is None:
            raise SystemExit(f"Unable to read `{PDFIUM_DLL_MEMBER}` from {archive_path.name}.")
        with src, tmp_dest.open("wb") as out:
            shutil.copyfileobj(src, out, length=1024 * 1024)

    os.replace(tmp_dest, dll_dest)
    return sha256_file(dll_dest)


def copy_if_needed(src: Path, dst: Path, expected_sha256: str) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    if dst.is_file() and sha256_file(dst) == expected_sha256:
        return
    tmp = dst.with_name(f"{dst.name}.tmp.{os.getpid()}")
    try:
        shutil.copyfile(src, tmp)
        os.replace(tmp, dst)
    except OSError:
        tmp.unlink(missing_ok=True)
        raise


def write_manifest(
    manifest_path: Path,
    arch: str,
    spec: dict[str, str],
    dll_rel_path: str,
    dll_sha256: str,
    dll_size: int,
) -> None:
    payload = {
        "tag": PDFIUM_TAG,
        "arch": arch,
        "archive_name": spec["archive_name"],
        "archive_url": spec["url"],
        "archive_sha256": spec["sha256"],
        "dll_member": PDFIUM_DLL_MEMBER,
        "dll_rel_path": dll_rel_path,
        "dll_sha256": dll_sha256,
        "dll_size": dll_size,
    }
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = manifest_path.with_name(f"{manifest_path.name}.tmp")
    tmp.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, manifest_path)


def verify_only(root: Path, arch: str, spec: dict[str, str]) -> int:
    archive_path = root / "target" / "pdfium" / "cache" / PDFIUM_CACHE_SUBDIR / spec["archive_name"]
    stage_dir = root / "target" / "pdfium" / f"win-{arch}"
    dll_path = stage_dir / "pdfium.dll"
    manifest_path = stage_dir / "MANIFEST.json"

    if not archive_path.is_file():
        print(f"MISSING cached archive: {archive_path.relative_to(root)}", file=sys.stderr)
        return 1
    verify_sha256_or_delete(archive_path, spec["sha256"], spec["archive_name"])

    if not manifest_path.is_file():
        print(f"MISSING manifest: {manifest_path.relative_to(root)}", file=sys.stderr)
        return 1
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if (
        manifest.get("tag") != PDFIUM_TAG
        or manifest.get("arch") != arch
        or manifest.get("archive_sha256") != spec["sha256"]
    ):
        print("Manifest metadata mismatch against pinned PDFium spec.", file=sys.stderr)
        return 1

    expected_dll_sha = str(manifest.get("dll_sha256", "")).lower()
    if len(expected_dll_sha) != 64:
        print("Manifest missing valid dll_sha256.", file=sys.stderr)
        return 1

    if not dll_path.is_file():
        print(f"MISSING staged DLL: {dll_path.relative_to(root)}", file=sys.stderr)
        return 1
    if sha256_file(dll_path) != expected_dll_sha:
        print(f"DLL SHA-256 mismatch at {dll_path.relative_to(root)}", file=sys.stderr)
        return 1

    for rel in STAGE_REL_PATHS:
        target = root / rel
        if not target.is_file() or sha256_file(target) != expected_dll_sha:
            print(f"Staged copy missing or mismatched: {rel.as_posix()}", file=sys.stderr)
            return 1

    print(
        f"OK: PDFium {PDFIUM_TAG} ({arch}) verified "
        f"(archive={spec['sha256'][:12]}..., dll={expected_dll_sha[:12]}...)"
    )
    return 0


def run_fetch(root: Path, arch: str, spec: dict[str, str]) -> int:
    archive_path = root / "target" / "pdfium" / "cache" / PDFIUM_CACHE_SUBDIR / spec["archive_name"]
    stage_dir = root / "target" / "pdfium" / f"win-{arch}"
    dll_path = stage_dir / "pdfium.dll"
    manifest_path = stage_dir / "MANIFEST.json"

    if archive_path.is_file():
        verify_sha256_or_delete(archive_path, spec["sha256"], spec["archive_name"])
    else:
        download_archive(spec["url"], archive_path, spec["sha256"])

    dll_sha256 = extract_pdfium_dll(archive_path, dll_path)
    dll_size = dll_path.stat().st_size
    dll_rel = f"target/pdfium/win-{arch}/pdfium.dll"
    write_manifest(manifest_path, arch, spec, dll_rel, dll_sha256, dll_size)

    for rel in STAGE_REL_PATHS:
        copy_if_needed(dll_path, root / rel, dll_sha256)

    print(
        f"Staged PDFium {PDFIUM_TAG} ({arch}): {dll_rel} "
        f"({dll_size} bytes, sha256={dll_sha256})"
    )
    return 0


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Fetch, verify SHA-256, and stage pinned PDFium Windows binaries."
    )
    parser.add_argument(
        "--arch",
        choices=sorted(PINNED_ARCHIVES.keys()),
        default=None,
        help="Target Windows architecture (default: auto-detect host arch).",
    )
    parser.add_argument(
        "--verify-only",
        action="store_true",
        help="Verify cached archive, MANIFEST.json, and staged pdfium.dll copies without downloading.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    arch = args.arch or detect_host_arch()
    spec = PINNED_ARCHIVES[arch]
    root = repo_root()

    if args.verify_only:
        return verify_only(root, arch, spec)
    return run_fetch(root, arch, spec)


if __name__ == "__main__":
    raise SystemExit(main())
