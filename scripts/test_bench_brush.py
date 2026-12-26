"""Controlled clocks and display evidence at the brush report boundary."""

import copy
import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path

from bench_brush import EvidenceError, compare, empty_row, main, matrix, protocol, resume_rows, summarize


MS = 1_000_000
START = 100_000 * MS


def recording(hz=125, case="pdf27", profile="release", latency=24 * MS):
    """An on-time synthetic producer, two samples per displayed batch, plus release."""
    step = 1_000_000_000 // hz
    n = 10 * hz
    samples, paints, frames = [], [], []
    for i in range(n + 1):
        t = START + i * step
        samples.append({
            "seq": i + 1, "scheduled_ns": t, "issued_ns": t, "delivered_ns": t + MS,
            "changing": i < n, "ui_ns": 50_000, "compose_ns": 10_000, "preview_ns": 20_000,
            "dirty_bytes": 14400 if i < n else 0, "converted_bytes": 3870360 if i < n else 0,
            "new_images": int(i < n), "queue_depth": 1,
        })
        if i % 2 or i == n:
            paints.append({"seq": i + 1, "paint_ns": t + 2 * MS, "duration_ns": 100_000,
                           "submitted_bytes": 3870360 if i < n else 0})
            frames.append({"seq": i + 1, "display_ns": t + latency, "pixels_ok": True})
    trial = {
        "case": case, "hz": hz, "mode": "capture", "profile": profile, "warmup_ns": 2_000 * MS,
        "fixture_id": "mosaic-texture-v1", "trace_id": "sweep-v1", "clock_error_ns": 100,
        "raster": [827, 1170], "zoom": 0.27, "viewport": [1000, 688], "geometry_ok": True,
        "pixels_ok": True, "prefix_ok": True, "idle_ok": True, "peak_memory_bytes": 256_000_000,
        "hover": {"delivered": 3, "converted_bytes": 0, "ui_ns": [1000, 900, 1100]},
        "samples": samples, "paints": paints,
    }
    display = {"method": "dxgi-duplication-qpc-v1", "reason": None, "frames": frames,
               "dpi": 96, "refresh_hz": 60.0, "viewport": [1000, 688]}
    return trial, display


def capture():
    rows = []
    # Use one recording per rate. Controlled durations, never native measurements.
    for hz in (125, 500):
        trial, display = recording(hz)
        for case, zoom, raster in (
            ("pdf27", 0.27, [827, 1170]), ("pdf100", 1.0, [1654, 2339]),
            ("image0", 0.156, [6000, 4000]), ("image90", 0.104, [6000, 4000]),
            ("image180", 0.156, [6000, 4000]), ("image270", 0.104, [6000, 4000]),
        ):
            for profile in ("debug", "release"):
                trial.update(case=case, zoom=zoom, raster=raster, profile=profile)
                row = summarize(trial, display)
                for run in (1, 2, 3):
                    rows.append(dict(copy.deepcopy(row), run=run))
    return {
        "mode": "capture", "revision": "a" * 40, "clean": True, "protocol": protocol(),
        "build": {"rustc": "rustc 1.100.1", "target": "x86_64-pc-windows-msvc",
                  "debug": "2" * 64, "release": "3" * 64},
        "host": {"system": "Windows", "os_build": "10.0.22631", "machine": "a" * 64,
                 "cpu": "Controlled CPU", "gpu": "Test GPU", "driver": "1.2.3",
                 "power_mode": "Balanced"},
        "rows": rows,
    }


class BrushReport(unittest.TestCase):
    def test_skipped_present_charges_batched_inputs_until_real_display(self):
        trial, display = recording()
        # Queued together and delivered late. Their issued times must stay distinct.
        trial["samples"][0]["delivered_ns"] = START + 9 * MS
        display["frames"].pop(0)
        display["frames"][-1]["display_ns"] += 200 * MS
        row = summarize(trial, display)
        self.assertEqual(row["counts"]["batched"], 625)
        self.assertEqual(row["counts"]["nondisplayed_prefixes"], 1)
        self.assertEqual(row["counts"]["displayed"], 1250)
        self.assertEqual(row["counts"]["missing"], 0)
        self.assertEqual(row["stages"]["queue_age"]["max"], 9 * MS)
        self.assertEqual(row["stages"]["latency"], {
            "n": 1250, "p50": 32 * MS, "p95": 32 * MS, "p99": 32 * MS, "max": 48 * MS,
        })
        self.assertEqual(row["first_dot_ns"], 48 * MS)
        self.assertEqual(row["release_ns"], 224 * MS)
        self.assertEqual(row["counts"]["replaced_preparations"], 625)
        self.assertEqual(row["work"]["converted_bytes"], 4_837_950_000)
        self.assertEqual(row["work"]["dirty_bytes"], 18_000_000)
        self.assertEqual(row["work"]["new_images"], 1250)
        self.assertEqual(row["work"]["estimated_submitted_bytes"], 2_418_975_000)
        self.assertIsNone(row["work"]["backend_transfer_bytes"])
        self.assertTrue(row["work"]["gpu_unavailable_reason"])
        self.assertEqual(row["verdict"], "pass")

    def test_pixels_not_marker_and_missing_evidence_not_failure(self):
        trial, display = recording()
        display["frames"][0]["pixels_ok"] = False
        self.assertEqual(summarize(trial, display)["first_dot_ns"], 48 * MS)
        display["frames"][-1]["pixels_ok"] = False
        failed = summarize(trial, display)
        self.assertEqual(failed["verdict"], "fail")
        self.assertIsNone(failed["release_ns"])
        display["reason"] = "obstructed"
        self.assertEqual(summarize(trial, display)["verdict"], "unverified")
        display["reason"] = None
        display["frames"].clear()
        row = summarize(trial, display)
        self.assertEqual(row["verdict"], "unverified")
        self.assertIsNone(row["stages"]["latency"])
        self.assertIsNone(row["first_dot_ns"])
        trial["geometry_ok"] = False
        self.assertEqual(summarize(trial, display)["verdict"], "fail")

    def test_unrounded_per_run_nearest_rank_and_report_only_debug(self):
        trial, display = recording(latency=25_310_000)
        row = summarize(trial, display)
        self.assertEqual(row["stages"]["latency"]["p95"], 33_310_000)
        self.assertEqual(row["verdict"], "fail")
        trial.update(profile="debug", case="pdf100", zoom=1, raster=[1654, 2339])
        self.assertEqual(summarize(trial, display)["verdict"], "report")
        trial["prefix_ok"] = False
        self.assertEqual(summarize(trial, display)["verdict"], "fail")

    def test_reject_empty_ambiguous_unscheduled_or_uncalibrated_evidence(self):
        for defect in (
            lambda t, d: t["samples"].clear(),
            lambda t, d: t["samples"][2].update(seq=2),
            lambda t, d: t.update(clock_error_ns=1_000_000),
            lambda t, d: d["frames"][2].update(display_ns=START),
            lambda t, d: d["frames"][2].update(seq=5),  # no corresponding paint
            lambda t, d: t["samples"][2].update(issued_ns=START + 21 * MS),
            lambda t, d: t["samples"][2].update(scheduled_ns=START),
            lambda t, d: t["samples"][0].update(delivered_ns=START - 1),
            lambda t, d: t["samples"][-1].update(delivered_ns=None),
            lambda t, d: d.update(refresh_hz=120),
            lambda t, d: d.update(method="paint"),
            lambda t, d: d.update(viewport=[720, 400]),
        ):
            trial, display = recording()
            defect(trial, display)
            with self.subTest(defect=defect):
                row = summarize(trial, display)
                self.assertNotIn(row["verdict"], ("pass", "report"))
                self.assertTrue(row["reason"])

    def test_ordered_geometry_required_even_for_unchanged_samples(self):
        trial, display = recording()
        trial["samples"][2].update(delivered_ns=None)
        self.assertEqual(summarize(trial, display)["verdict"], "fail")
        trial["samples"][2].update(changing=False)
        row = summarize(trial, display)
        self.assertEqual(row["verdict"], "pass")
        self.assertEqual(row["counts"]["coalesced"], 1)
        trial["geometry_ok"] = False
        self.assertEqual(summarize(trial, display)["verdict"], "fail")

    def test_headless_measures_work_without_display_claims(self):
        trial, _ = recording()
        trial.update(mode="headless", warmup_ns=0, samples=trial["samples"][:5],
                     paints=trial["paints"][:2])
        trial["samples"][-1]["changing"] = False
        trial["paints"].append({"seq": 5, "paint_ns": START + 40 * MS, "duration_ns": 100,
                                 "submitted_bytes": 3870360})
        row = summarize(trial, None)
        self.assertEqual(row["verdict"], "unverified")
        self.assertTrue(row["correct"])
        self.assertEqual(row["source"], "gpui-headless")
        self.assertIsNone(row["stages"]["latency"])
        self.assertIsNone(row["counts"]["displayed"])
        self.assertIsNone(row["cadence"]["actual_hz"])
        self.assertEqual(row["work"]["dirty_bytes"], 72000)
        self.assertEqual(row["work"]["converted_bytes"], 19351800)
        trial["hover"]["converted_bytes"] = 1
        self.assertEqual(summarize(trial, None)["verdict"], "fail")


class Comparison(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.baseline = capture()
        # Slow release rows are valid observations; never enforce a baseline P95.
        cls.baseline["rows"][3] = summarize(*recording(latency=80 * MS))

    def setUp(self):
        self.candidate = copy.deepcopy(self.baseline)
        self.candidate["revision"] = "b" * 40
        self.candidate["rows"][3] = summarize(*recording(latency=25_300_000))

    def test_72_matched_rows_and_only_candidate_gated_without_pooling(self):
        self.candidate["rows"].reverse()
        result = compare(self.baseline, self.candidate)
        self.assertEqual(result["verdict"], "pass")
        self.assertEqual(len(result["rows"]), 72)
        self.candidate["rows"][-4] = summarize(*recording(latency=25_310_000))
        result = compare(self.baseline, self.candidate)
        self.assertEqual(result["verdict"], "fail")
        failed = [r for r in result["rows"] if r["verdict"] == "fail"]
        self.assertEqual(len(failed), 1)
        self.assertEqual(failed[0]["candidate_p95_ns"], 33_310_000)
        self.assertEqual(failed[0]["baseline_p95_ns"], 88 * MS)
        self.assertEqual(failed[0]["run"], 1)

    def test_incomplete_incompatible_or_forged_capture_cannot_pass(self):
        for change in (
            lambda c, r: c.update(mode="headless"),
            lambda c, r: c.update(revision="b" * 39),
            lambda c, r: c.update(revision="a" * 40),
            lambda c, r: c.update(clean=False),
            lambda c, r: c.update(reason="host-changed"),
            lambda c, r: c["rows"][15].update(zoom=0.11),
            lambda c, r: c["protocol"].update(trace_sha256="0" * 64),
            lambda c, r: c["host"].update(driver=None),
            lambda c, r: c["host"].update(cpu="different"),
            lambda c, r: c["build"].pop("debug"),
            lambda c, r: c["rows"].pop(),
            lambda c, r: c["rows"].append(r),
            lambda c, r: r.update(run=2),
            lambda c, r: r.update(orientation_deg=90),
            lambda c, r: r.update(zoom=0.5),
            lambda c, r: r["display"].update(dpi=192, viewport=[2000, 1376]),
            lambda c, r: r["display"].update(method="paint"),
            lambda c, r: r.update(clock_error_ns=None),
            lambda c, r: r["cadence"].update(actual_hz=500),
            lambda c, r: r["cadence"]["abs_deviation_ns"].update(max=5 * MS),
            lambda c, r: r["counts"].update(missing=1),
            lambda c, r: r["counts"].update(generated=0),
            lambda c, r: r["checks"].update(prefix_ok=False),
            lambda c, r: r.update(release_ns=None),
            lambda c, r: r["stages"].pop("queue_age"),
            lambda c, r: r["stages"]["latency"].update(n=0),
            lambda c, r: r["stages"]["latency"].update(p95=float("nan")),
            lambda c, r: r["work"].pop("dirty_bytes"),
            lambda c, r: r["work"].update(peak_memory_bytes=0),
            lambda c, r: r["work"].update(converted_bytes=0),
            lambda c, r: r["work"].update(dirty_bytes=4, dirty_pixels=1),
            lambda c, r: r.update(source="gpui-headless"),
            lambda c, r: r.update(reason="missing-evidence"),
        ):
            candidate = copy.deepcopy(self.candidate)
            change(candidate, candidate["rows"][0])
            with self.subTest(change=change):
                with self.assertRaises(EvidenceError):
                    compare(self.baseline, candidate)

    def test_resume_preserves_slow_rows_and_refuses_mixed_build_or_host(self):
        ordered = list(matrix("capture"))
        self.assertEqual(len(ordered), 72)
        prefix = [self.baseline["rows"][i] for i in (0, 1, 2, 36, 37, 38)]
        prefix[0] = summarize(*recording(profile="debug", latency=80 * MS))
        saved = dict(self.baseline, reason="in-progress",
                     rows=prefix + [empty_row(*k, "not-run") for k in ordered[6:]])
        current = {k: v for k, v in self.baseline.items() if k != "rows"}
        rows = resume_rows(saved, current)
        self.assertEqual(rows[:6], prefix)
        self.assertEqual(rows[6]["reason"], "not-run")
        for invalid in (
            dict(current, revision="c" * 40),
            dict(current, clean=False),
            dict(current, build=dict(current["build"], release="5" * 64)),
            dict(current, host=dict(current["host"], machine="b" * 64)),
        ):
            with self.assertRaises(EvidenceError):
                resume_rows(saved, invalid)
        saved["rows"][7] = saved["rows"][0]
        with self.assertRaises(EvidenceError):
            resume_rows(saved, current)
        with self.assertRaises(EvidenceError):
            compare(saved, self.candidate)

    def test_compare_cli_fails_closed_and_saves_unrounded_per_run_results(self):
        with tempfile.TemporaryDirectory() as temp, redirect_stdout(io.StringIO()), \
                redirect_stderr(io.StringIO()):
            root = Path(temp) / "reports" / "brush"
            baseline, candidate = Path(temp) / "slow.json", Path(temp) / "new build.json"
            baseline.write_text(json.dumps(self.baseline), encoding="utf-8")
            args = ["compare", str(baseline), str(candidate)]
            self.assertNotEqual(main(args, root), 0)
            self.candidate["rows"][3] = summarize(*recording(latency=25_310_000))
            candidate.write_text(json.dumps(self.candidate), encoding="utf-8")
            self.assertEqual(main(args, root), 1)
            reports = [json.loads(f.read_text(encoding="utf-8")) for f in root.glob("*/summary.json")]
            failed = next(r for r in reports if r["verdict"] == "fail")
            self.assertEqual(len(failed["rows"]), 72)
            self.assertNotIn(str(root), json.dumps(failed))
            self.candidate["rows"][3] = summarize(*recording())
            data = json.dumps(self.candidate)
            candidate.write_text('{"mode":"headless",' + data[1:], encoding="utf-8")
            self.assertNotEqual(main(args, root), 0)
            candidate.write_text(data, encoding="utf-8")
            self.assertEqual(main(args, root), 0)

    def test_missing_baseline_or_candidate_debug_evidence_is_not_an_exemption(self):
        baseline = copy.deepcopy(self.baseline)
        baseline["rows"][6]["stages"]["latency"] = None
        with self.assertRaises(EvidenceError):
            compare(baseline, self.candidate)
        self.candidate["rows"][6]["checks"]["geometry_ok"] = False
        with self.assertRaises(EvidenceError):
            compare(self.baseline, self.candidate)


if __name__ == "__main__":
    unittest.main()
