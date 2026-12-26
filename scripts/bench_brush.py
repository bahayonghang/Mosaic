#!/usr/bin/env python3
"""Measure synthetic Host Shell brush strokes, or check two complete Windows captures."""

from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import math
import os
import platform
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from threading import Timer

from fetch_pdfium import PDFIUM_TAG, PINNED_ARCHIVES, sha256_file

ROOT = Path(__file__).resolve().parent.parent

PROFILES = ("debug", "release")
CASES = ("pdf27", "pdf100", "image0", "image90", "image180", "image270")
RATES = (125, 500)
FIXTURE = "mosaic-texture-v1"
TRACE = "sweep-v1"
OBSERVER = "dxgi-duplication-qpc-v1"
SECOND = 1_000_000_000
CHECKS = ("geometry_ok", "pixels_ok", "prefix_ok", "idle_ok")
HOST_FIELDS = ("system", "os_build", "machine", "cpu", "gpu", "driver", "power_mode")


def protocol():
    # Fingerprints cover the recipes rather than PDF object IDs or timing noise.
    fixture = (f"{FIXTURE};seed=19;255*((x%23<11)^((y//17+19)%2==1));opaque;"
               "pdf=3x595.44x842.04pt:DeviceGray:1654x2339:p1;image=6000x4000")
    trace = (f"{TRACE};block=23;radius=47;visible-inset=max(24,47*zoom+12);"
             "4-lanes;hover=3;warmup=top:2s;L-R-L-R:arclength;125/500Hz:10s+release")
    return {
        "schema_version": 1, "harness_version": "brush-v1", "clock": "qpc-ns-v1",
        "fixture_id": FIXTURE, "fixture_sha256": hashlib.sha256(fixture.encode()).hexdigest(),
        "trace_id": TRACE, "trace_sha256": hashlib.sha256(trace.encode()).hexdigest(),
        "pdfium": PDFIUM_TAG, "dll_sha256": PINNED_ARCHIVES["x64"]["dll_sha256"],
    }


def matrix(mode):
    return itertools.product(PROFILES, CASES, RATES, (1, 2, 3) if mode == "capture" else (1,))


class EvidenceError(ValueError):
    """Only fixed diagnostic codes belong in reports, never raw exceptions or paths."""


def require(condition, code):
    if not condition:
        raise EvidenceError(code)


def uint(value):
    return type(value) is int and value >= 0


def dimensions(pair):
    return isinstance(pair, list) and len(pair) == 2 and all(uint(v) and v for v in pair)


def orientation(case):
    return int(case[5:]) if case.startswith("image") else 0


def validate_view(row):
    case, zoom = row["case"], row["zoom"]
    expected = {"pdf27": [827, 1170], "pdf100": [1654, 2339]}.get(case, [6000, 4000])
    require(dimensions(row["raster"]) and row["raster"] == expected, "wrong-active-raster")
    viewport = row["viewport"]
    require(isinstance(viewport, list) and len(viewport) == 2 and
            all(type(v) in (int, float) and math.isfinite(v) and v > 0 for v in viewport),
            "invalid-viewport")
    require(type(zoom) in (int, float) and 0 < zoom <= 1, "invalid-zoom")
    if case.startswith("pdf"):
        expected_zoom = 0.27 if case == "pdf27" else 1
    else:
        w, h = (4000, 6000) if orientation(case) % 180 else (6000, 4000)
        expected_zoom = max(0.05, min((viewport[0] - 64) / w, (viewport[1] - 64) / h, 1))
    require(math.isclose(zoom, expected_zoom, abs_tol=1e-6), "wrong-zoom")


def validate_display(display, viewport):
    require(display["method"] == OBSERVER and display["reason"] is None, "no-observation")
    dpi, hz = display["dpi"], display["refresh_hz"]
    require(uint(dpi) and dpi > 0 and type(hz) in (int, float) and 59.9 <= hz <= 60.1,
            "invalid-display")
    require(dimensions(display["viewport"]) and all(
        abs(logical * dpi / 96 - physical) <= 1
        for logical, physical in zip(viewport, display["viewport"])
    ), "viewport-mismatch")


def validate_cadence(row):
    cadence, hz = row["cadence"], row["rate_hz"]
    require(row["warmup_ns"] >= 2 * SECOND and cadence["span_ns"] >= 10 * SECOND,
            "short-recording")
    actual = 10 * hz * SECOND / cadence["span_ns"]
    require(cadence["actual_hz"] == actual and abs(actual - hz) <= hz / 100 and
            cadence["abs_deviation_ns"]["max"] <= SECOND // hz // 2, "invalid-cadence")


def distribution(values):
    """Nearest rank, retaining integer nanoseconds through the comparison."""
    ordered = sorted(values)
    n = len(ordered)
    if not n:
        return None
    return {"n": n, **{f"p{k}": ordered[(k * n - 1) // 100] for k in (50, 95, 99)},
            "max": ordered[-1]}


def limit_ns(profile, case):
    if profile == "release":
        return 33_300_000
    return 50_000_000 if case == "pdf27" else None


def measure_input(row, trial):
    samples, paints = trial["samples"], trial["paints"]
    native, hz = trial["mode"] == "capture", row["rate_hz"]
    require(trial["fixture_id"] == FIXTURE and trial["trace_id"] == TRACE, "wrong-generator")
    require(len(samples) == (10 * hz + 1 if native else 5), "incomplete-input")
    require(uint(trial["clock_error_ns"]) and trial["clock_error_ns"] <= 100_000, "clock-error")
    validate_view(row)

    first = samples[0]
    previous_issue = previous_delivery = -1
    delivered, lost = [], 0
    for i, s in enumerate(samples):
        issued, delivery = s["issued_ns"], s["delivered_ns"]
        require(uint(s["seq"]) and s["seq"] == i + 1 and type(s["changing"]) is bool,
                "ambiguous-input")
        require(uint(issued) and (issued > previous_issue if native else issued >= previous_issue),
                "invalid-input-clock")
        previous_issue = issued
        if native:
            require(uint(s["scheduled_ns"]) and
                    s["scheduled_ns"] == first["scheduled_ns"] + i * (SECOND // hz), "wrong-schedule")
        if delivery is None:
            lost += s["changing"]
            continue
        require(uint(delivery) and delivery >= max(previous_delivery, issued), "invalid-delivery")
        require(all(uint(s[k]) for k in ("ui_ns", "compose_ns", "preview_ns", "new_images",
                                         "queue_depth", "converted_bytes", "dirty_bytes")),
                "invalid-work")
        previous_delivery = delivery
        delivered.append(s)

    if native:
        span = previous_issue - first["issued_ns"]
        row["cadence"].update(span_ns=span, actual_hz=10 * hz * SECOND / span,
                              abs_deviation_ns=distribution(abs(s["issued_ns"] - s["scheduled_ns"])
                                                            for s in samples))

    changing = [s for s in delivered if s["changing"]]
    row["counts"].update(generated=len(samples), delivered=len(delivered), changing=len(changing),
                         coalesced=len(samples) - len(delivered), lost_changes=lost)
    if lost or samples[-1]["delivered_ns"] is None:
        row["correct"] = False
    require(changing and changing[0]["seq"] == 1, "empty-coverage")
    if native:
        # An initial dot followed by repeated coordinates is not a ten-second drag.
        require(len({(s["seq"] - 1) // hz for s in changing if s is not samples[-1]}) == 10,
                "incomplete-coverage-trace")

    painted = {}
    previous_paint = previous_seq = 0
    for p in paints:
        seq, timestamp = p["seq"], p["paint_ns"]
        require(all(uint(p[k]) for k in ("seq", "paint_ns", "duration_ns", "submitted_bytes"))
                and previous_seq <= seq <= len(samples) and previous_paint <= timestamp,
                "ambiguous-paint")
        if seq:
            delivery = samples[seq - 1]["delivered_ns"]
            require(delivery is not None and delivery <= timestamp, "paint-before-input")
            painted.setdefault(seq, timestamp)
        previous_paint, previous_seq = timestamp, seq
    require(previous_seq == len(samples), "missing-final-paint")

    hover = trial["hover"]
    require(hover["delivered"] == len(hover["ui_ns"]) == 3 and all(map(uint, hover["ui_ns"]))
            and uint(hover["converted_bytes"]), "missing-hover")
    if hover["converted_bytes"]:
        row["correct"] = False
    row["hover"] = {"delivered": hover["delivered"], "converted_bytes": hover["converted_bytes"],
                    "ui_ns": distribution(hover["ui_ns"])}
    row["stages"].update({
        "queue_age": distribution(s["delivered_ns"] - s["issued_ns"] for s in delivered),
        "ui": distribution(s["ui_ns"] for s in delivered),
        "compose": distribution(s["compose_ns"] for s in delivered),
        "preview": distribution(s["preview_ns"] for s in delivered),
        "paint": distribution(p["duration_ns"] for p in paints),
    })
    replaced = pending = 0
    for s in delivered:
        if s["new_images"]:
            replaced += pending
            pending = 1
        if s["seq"] in painted:
            pending = 0
    row["counts"].update(batched=len(delivered) - len(painted), paints=len(paints),
                         painted_prefixes=len(painted), replaced_preparations=replaced)
    work = {k: sum(s[k] for s in delivered) for k in ("converted_bytes", "dirty_bytes", "new_images")}
    work.update(dirty_pixels=work["dirty_bytes"] // 4,
                dirty_bytes_per_input=distribution(s["dirty_bytes"] for s in delivered),
                converted_bytes_per_input=distribution(s["converted_bytes"] for s in delivered),
                estimated_submitted_bytes=sum(p["submitted_bytes"] for p in paints),
                backend_transfer_bytes=None, gpu_residency_bytes=None,
                gpu_unavailable_reason="backend-not-instrumented",
                peak_memory_bytes=trial["peak_memory_bytes"],
                queue_depth_peak=max(s["queue_depth"] for s in delivered))
    row["work"] = work
    return painted, changing


def measure_display(row, display, painted, changing, release_sample):
    validate_display(display, row["viewport"])
    require(display["frames"], "empty-observation")
    latencies, gaps, presentation = [], [], []
    last_seq = 0
    previous = release = None
    seen_seq = seen_time = 0
    for frame in display["frames"]:
        seq, t = frame["seq"], frame["display_ns"]
        require(uint(seq) and seq >= seen_seq and uint(t) and t > seen_time
                and type(frame["pixels_ok"]) is bool, "ambiguous-display")
        seen_seq, seen_time = seq, t
        if not seq:
            continue
        require(seq in painted and painted[seq] <= t, "uncorrelated-paint")
        if not frame["pixels_ok"] or seq == last_seq:
            continue
        if previous is not None:
            gaps.append(t - previous)
        presentation.append(t - painted[seq])
        while len(latencies) < len(changing) and changing[len(latencies)]["seq"] <= seq:
            latencies.append(t - changing[len(latencies)]["issued_ns"])
        if seq == release_sample["seq"]:
            release = t - release_sample["issued_ns"]
        last_seq, previous = seq, t
    row["counts"].update(displayed=len(latencies), missing=len(changing) - len(latencies),
                         frames=len(presentation), nondisplayed_prefixes=len(painted) - len(presentation))
    row["stages"].update(latency=distribution(latencies), frame_gap=distribution(gaps),
                         paint_to_display=distribution(presentation))
    row.update(first_dot_ns=latencies[0] if latencies else None, release_ns=release)
    if seen_seq == release_sample["seq"] and release is None:
        row["correct"] = False
    require(release is not None and len(latencies) == len(changing), "missing-final-display")


def empty_row(profile, case, hz, run, reason):
    return {
        "profile": profile, "case": case, "rate_hz": hz, "run": run, "orientation_deg": orientation(case),
        "source": None, "time_unit": "ns", "limit_ns": limit_ns(profile, case),
        "verdict": "unverified", "reason": reason,
        "correct": None, "counts": {"displayed": None, "missing": None},
        "cadence": {"span_ns": None, "actual_hz": None, "abs_deviation_ns": None},
        "stages": {"latency": None, "frame_gap": None, "paint_to_display": None},
        "first_dot_ns": None, "release_ns": None, "display": None, "work": None,
    }


def summarize(trial, display, run=1):
    """Reduce one bounded trial immediately. No samples or personal data enter the report."""
    row = empty_row(trial["profile"], trial["case"], trial["hz"], run, None)
    checks = {k: trial[k] for k in CHECKS}
    row.update(source="gpui-headless" if trial["mode"] == "headless" else "gpui-native",
               checks=checks, correct=all(v is True for v in checks.values()),
               **{k: trial[k] for k in ("raster", "zoom", "viewport", "warmup_ns", "clock_error_ns")})
    if display is not None:
        row["display"] = {k: display.get(k) for k in ("method", "reason", "dpi", "refresh_hz", "viewport")}
    try:
        painted, changing = measure_input(row, trial)
        require(trial["mode"] == "capture", "headless-no-display")
        require(display is not None, "no-observer")
        measure_display(row, display, painted, changing, trial["samples"][-1])
        validate_cadence(row)
        peak = row["work"]["peak_memory_bytes"]
        require(uint(peak) and peak > 0, "missing-peak-memory")
    except EvidenceError as error:
        row["reason"] = str(error)
    if not row["correct"]:
        row.update(verdict="fail", reason="incorrect-coverage-or-control")
    elif row["reason"] is None:
        limit = row["limit_ns"]
        if limit is None:
            row["verdict"] = "report"
        elif row["stages"]["latency"]["p95"] > limit:
            row.update(verdict="fail", reason="p95-over-limit")
        else:
            row["verdict"] = "pass"
    return row


def validate_distribution(stats, population):
    if not population:
        require(stats is None, "unexpected-population")
        return
    require(uint(stats["n"]) and stats["n"] == population, "wrong-population")
    ranks = [stats[k] for k in ("p50", "p95", "p99", "max")]
    require(all(map(uint, ranks)) and ranks == sorted(ranks), "invalid-percentile")


def validate_row(row):
    profile, case, hz, run = (row[k] for k in ("profile", "case", "rate_hz", "run"))
    require(profile in PROFILES and case in CASES and uint(hz) and hz in RATES and uint(run)
            and run in (1, 2, 3) and row["orientation_deg"] == orientation(case), "wrong-case")
    require(row["source"] == "gpui-native" and row["time_unit"] == "ns" and uint(row["clock_error_ns"]) and
            row["clock_error_ns"] <= 100_000 and uint(row["warmup_ns"]), "invalid-clock")
    validate_view(row)
    validate_display(row["display"], row["viewport"])
    cadence = row["cadence"]
    require(uint(cadence["span_ns"]), "invalid-span")
    validate_distribution(cadence["abs_deviation_ns"], hz * 10 + 1)
    validate_cadence(row)
    require(row["correct"] is True and all(row["checks"][k] is True for k in CHECKS),
            "incorrect-coverage-or-control")
    hover = row["hover"]
    require(hover["delivered"] == 3 and uint(hover["converted_bytes"])
            and not hover["converted_bytes"], "invalid-hover")
    validate_distribution(hover["ui_ns"], 3)

    c, work, stages = row["counts"], row["work"], row["stages"]
    require(all(map(uint, c.values())) and c["generated"] == 10 * hz + 1 and
            c["delivered"] + c["coalesced"] == c["generated"] and
            c["delivered"] == c["batched"] + c["painted_prefixes"] and
            c["paints"] >= c["painted_prefixes"] == c["nondisplayed_prefixes"] + c["frames"]
            and c["frames"] > 0 and c["missing"] == c["lost_changes"] == 0 and
            10 <= c["displayed"] == c["changing"] <= c["delivered"], "invalid-counts")
    for k in ("dirty_bytes", "converted_bytes", "new_images", "queue_depth_peak",
              "dirty_pixels", "estimated_submitted_bytes", "peak_memory_bytes"):
        require(uint(work[k]), "invalid-work")
    require(work["peak_memory_bytes"] > 0 and work["dirty_pixels"] * 4 == work["dirty_bytes"]
            and c["replaced_preparations"] <= work["new_images"] and
            work["backend_transfer_bytes"] is None and work["gpu_residency_bytes"] is None and
            work["gpu_unavailable_reason"] == "backend-not-instrumented", "inconsistent-work")
    for k in ("dirty_bytes", "converted_bytes"):
        stats = work[k + "_per_input"]
        validate_distribution(stats, c["delivered"])
        require(0 < stats["max"] <= work[k] <= stats["max"] * c["delivered"], "wrong-byte-total")
    for k in ("queue_age", "compose", "ui", "preview"):
        validate_distribution(stages[k], c["delivered"])
    validate_distribution(stages["paint"], c["paints"])
    validate_distribution(stages["paint_to_display"], c["frames"])
    validate_distribution(stages["frame_gap"], c["frames"] - 1)
    validate_distribution(stages["latency"], c["displayed"])
    require(uint(row["release_ns"]) and uint(row["first_dot_ns"]) and
            row["first_dot_ns"] <= stages["latency"]["max"], "missing-endpoints")
    # Recompute the threshold from case + profile, never trust the file's claimed pass.
    limit = limit_ns(profile, case)
    slow = limit is not None and stages["latency"]["p95"] > limit
    expected = "fail" if slow else "report" if limit is None else "pass"
    require(row["limit_ns"] == limit and row["verdict"] == expected and
            row["reason"] == ("p95-over-limit" if slow else None), "inconsistent-verdict")
    return profile, case, hz, run


def validate_provenance(summary):
    require(summary["mode"] == "capture" and summary["protocol"] == protocol(),
            "incompatible-protocol")
    require(summary["clean"] is True and re.fullmatch("[0-9a-f]{40}", summary["revision"]),
            "unknown-build")
    host, build = summary["host"], summary["build"]
    require(host["system"] == "Windows" and
            all(isinstance(host[k], str) and host[k].strip() for k in HOST_FIELDS) and
            re.fullmatch("[0-9a-f]{64}", host["machine"]), "incomplete-host")
    require(build["target"] == "x86_64-pc-windows-msvc" and build["rustc"].startswith("rustc ")
            and all(isinstance(build[k], str) and re.fullmatch("[0-9a-f]{64}", build[k])
                    for k in PROFILES), "incomplete-build")


def validate_capture(summary):
    require(summary.get("reason") is None, "incomplete-capture")
    validate_provenance(summary)
    require(len(summary["rows"]) == 72, "incomplete-matrix")
    rows = {}
    for row in summary["rows"]:
        require(row["verdict"] != "unverified", "unverified-row")
        key = validate_row(row)
        require(key not in rows, "duplicate-row")
        rows[key] = row
    require(rows.keys() == set(matrix("capture")), "incomplete-matrix")
    first = summary["rows"][0]
    require(all(r["display"] == first["display"] and r["viewport"] == first["viewport"]
                for r in rows.values()), "variable-display")
    return rows


def compare(baseline, candidate):
    """Match by trial key, not file order. Only the candidate must meet the speed gates."""
    try:
        before, after = validate_capture(baseline), validate_capture(candidate)
        require(baseline["revision"] != candidate["revision"], "same-revision")
        require(baseline["host"] == candidate["host"] and
                baseline["build"]["rustc"] == candidate["build"]["rustc"], "different-host-or-compiler")
        pairs = []
        for key in matrix("capture"):
            old, new = before[key], after[key]
            require(all(old[k] == new[k] for k in ("zoom", "raster", "viewport", "display")),
                    "different-view")
            a, b = (r["stages"]["latency"]["p95"] for r in (old, new))
            pairs.append({
                **{k: new[k] for k in ("case", "profile", "rate_hz", "run", "limit_ns", "verdict")},
                "baseline_p95_ns": a, "candidate_p95_ns": b, "delta_ns": b - a,
            })
    except (KeyError, TypeError, AttributeError, OverflowError) as error:
        raise EvidenceError("malformed-summary") from error
    return {
        "mode": "compare", "protocol": protocol(), "baseline_revision": baseline["revision"],
        "candidate_revision": candidate["revision"], "rows": pairs,
        "verdict": "fail" if any(r["verdict"] == "fail" for r in pairs) else "pass",
    }


def read_json(path):
    def unique(pairs):
        obj = dict(pairs)
        require(len(obj) == len(pairs), "duplicate-json-key")
        return obj

    with path.open(encoding="utf-8") as file:
        return json.load(file, object_pairs_hook=unique)


def output(*args, timeout=None):
    return subprocess.check_output(args, cwd=ROOT, text=True, encoding="utf-8", timeout=timeout).strip()


def host_info():
    host = dict.fromkeys(HOST_FIELDS)
    host.update(system=platform.system(), os_build=platform.version(), cpu=platform.processor())
    if sys.platform != "win32":
        return host

    import ctypes
    import uuid
    import winreg

    try:
        # Bind both reports to this Windows installation without publishing its GUID.
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Cryptography") as key:
            machine = winreg.QueryValueEx(key, "MachineGuid")[0]
            host["machine"] = hashlib.sha256(("brush-v1:" + machine).encode()).hexdigest()
        command = """
        $ErrorActionPreference='Stop'
        [Console]::OutputEncoding=[System.Text.Encoding]::UTF8
        $gpu=Get-CimInstance Win32_VideoController | Sort-Object Name
        @{ cpu=((Get-CimInstance Win32_Processor).Name -join '; ');
           gpu=($gpu.Name -join '; '); driver=($gpu.DriverVersion -join '; ') } |
           ConvertTo-Json -Compress
        """
        info = json.loads(output("powershell.exe", "-NoProfile", "-NonInteractive",
                                 "-Command", command, timeout=30))
        for key in ("cpu", "gpu", "driver"):
            host[key] = info[key]
        # Win32_PowerPlan CIM access is restricted in some remote sessions. The
        # read-only power API returns the active plan without administrative access.
        power = ctypes.windll.powrprof
        scheme = ctypes.c_void_p()
        if power.PowerGetActiveScheme(None, ctypes.byref(scheme)):
            return host
        try:
            plan = uuid.UUID(bytes_le=ctypes.string_at(scheme, 16))
        finally:
            ctypes.windll.kernel32.LocalFree(scheme)
        overlay = ctypes.create_string_buffer(16)
        status = ctypes.create_string_buffer(12)  # SYSTEM_POWER_STATUS
        if (not power.PowerGetEffectiveOverlayScheme(overlay)
                and ctypes.windll.kernel32.GetSystemPowerStatus(status) and status.raw[0] in (0, 1)):
            mode = uuid.UUID(bytes_le=overlay.raw)
            host["power_mode"] = f"{plan} / {mode} / {'AC' if status.raw[0] else 'DC'}"
    except (OSError, subprocess.SubprocessError, AttributeError, KeyError, ValueError):
        # Missing fields stay null. A local CPU probe is still useful; compare refuses it.
        pass
    return host


def build_replay(mode, profile):
    headless = mode == "headless"
    args = ["cargo", "test" if headless else "build", "--frozen", "-p", "mosaic-app",
            "--features", "brush-bench", "--bin", "mosaic-app", "--message-format=json-render-diagnostics"]
    if headless:
        args.append("--no-run")
    if profile == "release":
        args.append("--release")
    artifacts = []
    for line in output(*args).splitlines():
        item = json.loads(line)
        if (item["reason"] == "compiler-artifact" and item["target"]["name"] == "mosaic-app"
                and item["executable"] and item["profile"]["test"] == headless):
            artifacts.append(Path(item["executable"]))
    require(len(artifacts) == 1, "missing-replay-binary")
    exe = artifacts[0]
    subprocess.run([sys.executable, "-B", "scripts/fetch_pdfium.py", "--arch", "x64",
                    "--dest-dir", exe.parent], cwd=ROOT, check=True)
    return exe


def replay(directory, exe, mode, key):
    profile, case, hz, run = key
    with tempfile.TemporaryDirectory(dir=directory) as temp:
        trial_dir = Path(temp)
        env = dict(os.environ, MOSAIC_BRUSH_DIR=str(trial_dir.resolve()), MOSAIC_BRUSH_CASE=case,
                   MOSAIC_BRUSH_HZ=str(hz), RUST_LOG="off")
        display = None
        if mode == "headless":
            subprocess.run([exe, "brush_bench_replay", "--ignored", "--nocapture"], cwd=ROOT,
                           env=env, stdout=subprocess.DEVNULL, check=True)
        else:
            from brush_display import observe

            with subprocess.Popen([exe], cwd=ROOT, env=env) as process:
                # Never truncate a slow baseline at the end of the input schedule.
                watchdog = Timer(4 * 3600, process.kill)
                watchdog.start()
                try:
                    display = observe(trial_dir, process)
                    require(process.wait() == 0, "replay-failed")
                finally:
                    watchdog.cancel()
                    if process.poll() is None:
                        process.kill()
        trial = read_json(trial_dir / "trial.json")
        require((trial["mode"], trial["profile"], trial["case"], trial["hz"]) ==
                (mode, profile, case, hz), "wrong-trial")
        return summarize(trial, display, run)


def checkout():
    return (output("git", "rev-parse", "HEAD"),
            not output("git", "--no-optional-locks", "status", "--porcelain"))


def resume_rows(saved, current):
    """Continue only an intact prefix from this exact checkout, host and binaries."""
    validate_provenance(current)
    require(saved.get("reason") == "in-progress" and
            all(saved[k] == current[k] for k in ("mode", "protocol", "clean", "revision", "host", "build")),
            "resume-provenance-mismatch")
    rows = saved["rows"]
    require(len(rows) == 72, "incomplete-checkpoint")
    pending = False
    for row, key in zip(rows, matrix("capture")):
        if row["reason"] == "not-run":
            pending = True
            require(row == empty_row(*key, "not-run"), "invalid-pending-trial")
        else:
            require(not pending and validate_row(row) == key and row["display"] == rows[0]["display"]
                    and row["viewport"] == rows[0]["viewport"], "invalid-checkpoint")
    return rows


def save(directory, summary):
    temp = directory / "summary.tmp"
    temp.write_text(json.dumps(summary, allow_nan=False, ensure_ascii=False, indent=2) + "\n",
                    encoding="utf-8")
    temp.replace(directory / "summary.json")


def collect(mode, directory, resume=False):
    revision, clean = checkout()
    rustc = output("rustc", "-vV").splitlines()
    build = {"rustc": rustc[0], "target": next(s[6:] for s in rustc if s.startswith("host: "))}
    host = host_info()
    summary = {"mode": mode, "protocol": protocol(), "revision": revision, "clean": clean,
               "host": host, "build": build, "rows": []}
    binaries = {}
    for profile in PROFILES:
        try:
            binary = build_replay(mode, profile)
            build[profile] = sha256_file(binary)
            binaries[profile] = binary
        except (subprocess.SubprocessError, OSError, ValueError):
            build[profile] = None
    if resume:
        summary["rows"] = resume_rows(read_json(directory / "summary.json"), summary)
    else:
        summary["rows"] = [empty_row(*key, "not-run") for key in matrix(mode)]
    if mode == "capture":
        summary["reason"] = "in-progress"
        save(directory, summary)
    for i, key in enumerate(matrix(mode)):
        if summary["rows"][i]["reason"] != "not-run":
            continue
        print(*key, end=": ", flush=True)
        try:
            require(key[0] in binaries, "build-unavailable")
            row = replay(directory, binaries[key[0]], mode, key)
        except EvidenceError as error:
            row = empty_row(*key, str(error))
        except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError, IndexError) as error:
            row = empty_row(*key, f"missing-or-invalid-trial:{type(error).__name__}")
        summary["rows"][i] = row
        print(row["verdict"], row["reason"] or "", flush=True)
        if mode == "capture":
            if checkout() != (revision, clean) or host != host_info():
                summary["reason"] = "checkout-or-host-changed"
                return summary, 2
            save(directory, summary)
    summary["clean"] = clean and checkout() == (revision, True)
    if mode == "capture":
        del summary["reason"]
        try:
            validate_capture(summary)
        except EvidenceError as error:
            summary["reason"] = str(error)
        return summary, 2 if summary.get("reason") else 0
    good = all(r["correct"] and r["reason"] == "headless-no-display" for r in summary["rows"])
    return summary, 0 if good else 1


def main(argv=None, reports=ROOT / "reports" / "brush"):
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("headless", help="check short Debug and Release replays, no display verdict")
    capture = modes.add_parser("capture", help="record all 72 Windows trials; preserve slow baselines")
    capture.add_argument("--resume", type=Path, help="continue an interrupted local summary.json")
    check = modes.add_parser("compare", help="validate both captures; enforce candidate gates")
    check.add_argument("baseline", type=Path)
    check.add_argument("candidate", type=Path)
    args = parser.parse_args(argv)
    reports.mkdir(parents=True, exist_ok=True)
    resume = args.mode == "capture" and args.resume is not None
    if resume:
        path = args.resume.resolve()
        if path.name != "summary.json" or path.parent.parent != reports.resolve() or not path.is_file():
            parser.error("resume requires reports/brush/<run-id>/summary.json")
        directory = path.parent
    else:
        directory = Path(tempfile.mkdtemp(prefix=time.strftime("%Y%m%d-%H%M%S-"), dir=reports))
    print(f"reports/brush/{directory.name}/summary.json", flush=True)
    if args.mode == "compare":
        try:
            summary = compare(read_json(args.baseline), read_json(args.candidate))
            status = int(summary["verdict"] != "pass")
        except (OSError, ValueError) as error:
            reason = str(error) if isinstance(error, EvidenceError) else "missing-or-invalid-json"
            summary = {"mode": "compare", "protocol": protocol(), "verdict": "unverified", "reason": reason}
            status = 2
        print(summary["verdict"], summary.get("reason", ""))
    else:
        try:
            summary, status = collect(args.mode, directory, resume)
        except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError, AttributeError) as error:
            print(str(error) if isinstance(error, EvidenceError) else type(error).__name__, file=sys.stderr)
            return 2
    save(directory, summary)
    return status


if __name__ == "__main__":
    sys.exit(main())
