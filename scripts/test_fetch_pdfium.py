"""Exercise the shipped archive with empty build directories and no download cache."""

import os
import shutil
import tempfile
import unittest
from pathlib import Path

from fetch_pdfium import BUNDLE_DIR, NOTICES, PINNED_ARCHIVES, sha256_file, stage_pdfium


class OfflinePdfium(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.spec = PINNED_ARCHIVES["x64"]
        self.bundle = self.root / BUNDLE_DIR / self.spec["archive_name"]
        self.bundle.parent.mkdir(parents=True)
        self.debug = self.root / "target/debug/pdfium.dll"

    def install_bundle(self):
        source = Path(__file__).resolve().parent.parent / BUNDLE_DIR / self.bundle.name
        shutil.copyfile(source, self.bundle)

    def test_clean_profiles_repair_damage_and_keep_current_dll_in_place(self):
        self.install_bundle()
        for profile in ("debug", "release"):
            with self.subTest(profile=profile):
                dest = self.root / "target" / profile
                dll = dest / "pdfium.dll"
                stage_pdfium(self.root, "x64", self.spec, dest_dir=dest)
                self.assertEqual(sha256_file(dll), self.spec["dll_sha256"])
                self.assertIn(b"licenses/pdfium.txt", (dest / NOTICES).read_bytes())
                with dll.open("rb") as current:
                    stage_pdfium(self.root, "x64", self.spec, dest_dir=dest)
                    self.assertTrue(os.path.samestat(dll.stat(), os.fstat(current.fileno())))
                dll.write_bytes(b"corrupt")
                stage_pdfium(self.root, "x64", self.spec, dest_dir=dest)
                self.assertEqual(sha256_file(dll), self.spec["dll_sha256"])

    def test_missing_or_corrupt_bundle_is_not_replaced_from_cache_or_deleted(self):
        self.install_bundle()
        old_cache = self.root / "target/pdfium/cache" / BUNDLE_DIR.name / self.bundle.name
        old_cache.parent.mkdir(parents=True)
        self.bundle.replace(old_cache)
        with self.assertRaisesRegex(SystemExit, "Missing offline PDFium"):
            stage_pdfium(self.root, "x64", self.spec)
        self.bundle.write_bytes(b"bad bundle")
        with self.assertRaisesRegex(SystemExit, "SHA-256"):
            stage_pdfium(self.root, "x64", self.spec)
        self.assertEqual(self.bundle.read_bytes(), b"bad bundle")
        self.assertFalse(self.debug.exists())

    def test_wrong_dll_pin_never_publishes_extracted_file(self):
        self.install_bundle()
        with self.assertRaisesRegex(SystemExit, "SHA-256"):
            stage_pdfium(self.root, "x64", dict(self.spec, dll_sha256="0" * 64), dest_dir=self.debug.parent)
        self.assertFalse(self.debug.exists())

    def test_verify_only_detects_damage_without_repairing_it(self):
        self.install_bundle()
        stage_pdfium(self.root, "x64", self.spec)
        self.debug.write_bytes(b"truncated")
        with self.assertRaisesRegex(SystemExit, "mismatched PDFium DLL"):
            stage_pdfium(self.root, "x64", self.spec, verify_only=True)
        self.assertEqual(self.debug.read_bytes(), b"truncated")


if __name__ == "__main__":
    unittest.main()
