# Reproduce the continuous brush benchmark

Use [#19](https://github.com/bahayonghang/Mosaic/issues/19) for the instrumentation-only baseline SHA and its headless results. [#25](https://github.com/bahayonghang/Mosaic/issues/25) owns the paired Windows capture. A short replay can show how many bytes the Host Shell prepares for a small edit. Only the foreground run measures when redaction reaches the display.

## Build and run

Use separate clean checkouts of the full baseline and candidate revisions. On Windows x64, install Git, `just`, Python 3.11 or later, the MSVC build tools and the toolchain in `rust-toolchain.toml`. Populate Cargo's locked dependency cache before going offline. Use the same compiler, target, profile defaults and Python on both checkouts. Do not override optimization flags, run other builds in the same target directory, or change settings during capture.

Run these commands at each checkout root, starting without a `target` directory:

```console
git rev-parse HEAD
git status --porcelain
cargo metadata --frozen --format-version 1 --no-deps
just fetch-pdfium
just bench-brush headless
```

The second command must print nothing. `scripts/fetch_pdfium.py` verifies the bundled `chromium/8179` archive and the extracted `pdfium.dll` against its pinned SHA-256 digests. It stages the DLL and notices beside each exact Cargo artifact, including relocated test binaries. No DLL from `PATH` is used.

The runner builds both profiles, without `--release` for Debug and with it for Release. For a manual build, run these commands in **each** profile:

```console
cargo test --frozen -p mosaic-app --features brush-bench --bin mosaic-app --no-run
cargo build --frozen -p mosaic-app --features brush-bench --bin mosaic-app
```

`headless` launches the ignored `brush_bench_replay` test in its own process for each profile, case and rate (24 rows). It queues the first four scheduled positions as a burst, then releases at the fourth. It uses a 1280 × 800 logical window, three hover moves, no timed warm-up and a controlled 500 ms idle advance. The rate selects path spacing, not wall-clock pacing. Every row comes from Host Shell dispatch, composition, preview and paint. Check `correct` and the exit status. `unverified` with `headless-no-display` is expected even when all correctness checks pass.

To inspect amplification, filter the Debug and Release rows to `case=pdf27` and the same `rate_hz`. Compare `work.converted_bytes_per_input.p50` with `work.dirty_bytes_per_input.p50`, and record `raster`, totals, `new_images` and `counts.paints`. A complete 827 × 1170 BGRA conversion costs 3,870,360 bytes. Dirty Region cost depends on the block-aligned area. Neither a conversion nor a new image identity proves that a frame appeared.

## Capture and compare

Use the same local foreground Windows machine with PowerShell and CIM available. Keep the same power plan, power mode, AC/DC source, GPU driver and DPI. Use an unobstructed, unrotated primary SDR display at **60 Hz**, output 0 of the default adapter, with Desktop Duplication and per-monitor v2 awareness available. Keep the entire viewport on that display. Disable notifications, overlays, sleep, screen locking and variable refresh. Do not touch the window, pointer or keyboard during a trial. The host requests 1280 × 800 logical pixels. The actual viewport must remain fixed across both matrices.

```console
just bench-brush capture
```

Run this once in each clean checkout. Each capture has 72 independent trials: Debug and Release, six cases, 125 and 500 Hz, three runs each. The command prints `reports/brush/<run-id>/summary.json` and replaces it atomically after each trial. A slow baseline may take **hours per trial** to drain a 5,000-event queue, especially with a rotated 24 MP image in Debug. The watchdog allows four hours per trial. A timeout or missing replay output is not a latency result.

If interrupted, use the same checkout and build artifacts:

```console
just bench-brush capture --resume reports/brush/<run-id>/summary.json
```

Only an `in-progress` checkpoint with an intact prefix of verified trials, including measured speed failures, can resume. Revision, executable hashes, compiler, host and protocol must match. Pending rows are `not-run`. An interrupted trial restarts. Completed trials are not retried or replaced. Start a fresh matrix if the environment changes or evidence is unavailable.

From the candidate checkout, give the two local summaries in baseline-first order:

```console
just bench-brush compare <baseline-summary.json> <candidate-summary.json>
```

`capture` keeps slow measurements and returns success for a complete, valid matrix even if the speed targets were missed. `compare` checks both inputs for completeness, compatibility and correctness before enforcing the time limits on the candidate alone. Exit 0 means the candidate meets the gates, 1 means a candidate speed failure, and 2 means comparison is unavailable. Missing, duplicate, incompatible, stale or ambiguous evidence cannot pass. The comparison contains the matched, unrounded P95 values and candidate-minus-baseline differences. No pooling or best-of-three selection is allowed.

## Fixed workload and clocks

The versioned `protocol` object records schema 1, `brush-v1`, the PDFium pin and SHA-256 fingerprints of the canonical generator recipes. Keep the recipes and clock mapping identical across revisions. The files contain synthetic content only.

- `mosaic-texture-v1`, seed 19: opaque grayscale stripes. A pixel is white if `(x % 23 < 11)` XOR `((y // 17 + 19) % 2 == 1)` and black otherwise.
- `pdf27` and `pdf100`: page 1 of a three-page PDF, 595.44 × 842.04 points, 1654 × 2339 canonical at 200 DPI. The 27% and 100% views use 827 × 1170 and 1654 × 2339 active rasters respectively.
- `image0`, `image90`, `image180`, `image270`: one 6000 × 4000 image, stored unrotated. Fit the rotated dimensions inside the viewport minus 64 logical pixels per dimension, clamped to 5% through 100%. All cases use block size 23 and radius 47.
- `sweep-v1`: center the view. Inset the visible raster/viewport intersection on all sides by `max(24, 47 × zoom + 12)` logical pixels. Divide the height into four equally spaced horizontal lanes including the top and bottom edges. Warm up on the top lane for two seconds at the requested rate and drain it. Hover at 25%, 50% and 75% of that lane without pressing or preparing a new preview. Draw the three remaining lanes left to right, right to left and left to right, connecting them vertically. Space points uniformly by polyline distance including both endpoints. The separate lanes expose fresh coverage throughout the recording.

At rate `f`, generate `N = 10 × f` drawing samples. Sequence 1 presses at `t0`; sequences 2 through N move at `t0 + (seq - 1) / f`. Release at the same endpoint at `t0 + 10 s`. That gives 1,250 or 5,000 scheduled drawing samples **plus** one release. The independent producer timestamps each input immediately before enqueueing it. The UI callback records delivery separately. Windows QueryPerformanceCounter (QPC) ticks and DXGI `LastPresentTime` use the same origin. Convert ticks by integer `ticks × 1,000,000,000 / frequency`. The declared tick uncertainty is `ceil(1,000,000,000 / frequency)` ns and must not exceed 100 µs. There is no wall-clock offset or inferred callback timestamp.

The schedule must be exact. Require at least two seconds of warm-up, at least ten seconds from press issue to release issue, strictly increasing issue times, a measured rate `N / elapsed_seconds` within 1% of nominal, and a maximum absolute issue-time deviation no greater than half a period (4 ms at 125 Hz, 1 ms at 500 Hz). Every measured second must contain new coverage. Cadence is measured at input, not from displayed frame count.

## Reading a summary

The UTF-8 JSON records the full Git revision, clean state, compiler, executable digests, sanitized hardware and OS settings, and a one-way Windows installation fingerprint. Rows identify profile, case, orientation, zoom, rate and run. Times are integer nanoseconds. `stages` gives population, P50, P95, P99 and maximum for input queue age, UI dispatch, composition, preview preparation, paint, paint-to-display, displayed frame gaps and input-to-display latency. Timings overlap: UI dispatch includes synchronous work. `first_dot_ns` and `release_ns` are measured separately. Percentiles use one-based nearest rank `ceil(p × n)` after sorting each row. Release must be at most 33,300,000 ns at P95. Debug `pdf27` must be at most 50,000,000 ns. Other Debug rows are report-only for speed, not for evidence. A measured 33.31 ms fails a 33.3 ms gate even if both print as 33.3 ms.

- Check every delivered position and ordered operation, including repeats. The geometric reference classifies new pixel-center coverage independently of color, checks final pixels and verifies ordered prefix witnesses against the actual prepared image. Missing required geometry or a failed hover or idle control is a failure. The idle control checks for extra viewport paints after settling; it does not certify the separate 60-second native idle budget.
- `counts` separates generated, delivered, coalesced before delivery, coverage-changing and displayed samples. A lost change fails. `batched` counts delivered inputs beyond one per distinct painted prefix. `replaced_preparations` counts prepared updates superseded before paint. `nondisplayed_prefixes` counts painted prefixes without an independently qualifying displayed frame, not driver-reported dropped presents.
- `dxgi-duplication-qpc-v1` calibrates pristine patches at marker 0, reads two reference cells and a 16-bit sequence in 5-DIP cells, and checks changed synthetic patches along the path. The marker must match an already painted image prefix. Cursor-only updates do not qualify. Missing or skipped presents carry all pending changing inputs forward to the first qualifying displayed prefix, using each original timestamp. A failed patch does not qualify. A release marker with persistently absent required pixels fails. A missing marker, missed desktop updates, ambiguous ordering or unavailable observation leaves the evidence unverified. The release still needs a displayed frame even though it repeats a point.
- `work` reports Dirty Region pixels and bytes, converted bytes, new image identities, peak queue depth and the process peak working set before final reference validation. `estimated_submitted_bytes` estimates new atlas payload, not physical GPU transfers. Backend traffic and GPU residency are `null` because no backend instrumentation measured them. Missing data never means zero.

Keep `reports/` local. Share sanitized summaries, revisions, protocol identifiers and reproduction settings in the issues, not console logs, personal paths, raw samples, screenshots or document data. The controlled-clock checks run with `python -B scripts/test_bench_brush.py` and `python -B scripts/test_brush_display.py`. Neither opens a native benchmark window.
