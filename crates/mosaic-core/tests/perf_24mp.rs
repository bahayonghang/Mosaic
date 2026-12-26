//! Reproducible release performance & memory benchmark integration tests (`#9`):
//! 1. 24 MP (`6000×4000`, `96 MB` source RGBA) incremental dirty-region redaction latency
//!    (`< 33 ms` in release for single rect, brush segment, and undo dirty-region recompute)
//!    and peak working memory budget (`allocated_working_bytes <= 2.5 × source_bytes`, exact `2.00×`).
//! 2. Deterministic 5-page `lopdf` PDF open, zoom-aware render (`0.5×`, `1.0×`, `1.5×`, `/Rotate 90`),
//!    and **Redacted Page Replacement** export timing + privacy/vector preservation verification.
//!
//! Run with exact timing output:
//! `cargo test --release -p mosaic-core --test perf_24mp -- --nocapture`

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lopdf::{
    Document, Object, Stream,
    content::{Content, Operation},
    dictionary,
};
use tempfile::tempdir;

use mosaic_core::image_loader::SourceImage;
use mosaic_core::mosaic::MosaicSurfaceBuffer;
use mosaic_core::mosaic_types::{MosaicOp, SourcePoint, default_mosaic_sizes};
use mosaic_core::pdf::{
    PDF_DEFAULT_CACHE_MAX_BYTES, PdfCacheKey, PdfPageCache, export_pdf_non_overwriting,
    open_pdf_metadata, render_pdf_page_rgba, resolve_pdfium_dll_path, zoom_render_dimensions,
};
use mosaic_core::settings::DEFAULT_EXPORT_SUFFIX;

#[cfg(target_arch = "aarch64")]
const HOST_PDFIUM_ARCH: &str = "arm64";
#[cfg(not(target_arch = "aarch64"))]
const HOST_PDFIUM_ARCH: &str = "x64";

/// Ensures pinned `pdfium.dll` (staged by `scripts/fetch_pdfium.py`) is present beside the test
/// executable when Cargo places `--release` integration test binaries in a nested build directory.
fn ensure_test_exe_pdfium_dll() -> PathBuf {
    if let Ok(found) = resolve_pdfium_dll_path() {
        return found;
    }

    let workspace_target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target");
    let candidates = [
        workspace_target
            .join("pdfium")
            .join(format!("win-{HOST_PDFIUM_ARCH}"))
            .join("pdfium.dll"),
        workspace_target.join("release").join("pdfium.dll"),
    ];
    let staged_src = candidates
        .into_iter()
        .find(|p| p.is_file())
        .expect("pinned pdfium.dll missing under target/; run `just fetch-pdfium` first");

    let exe_dir = std::env::current_exe()
        .expect("resolve current test executable path")
        .parent()
        .expect("test executable has parent directory")
        .to_path_buf();
    let dest = exe_dir.join("pdfium.dll");
    if !dest.is_file() {
        let tmp = exe_dir.join(format!("pdfium.dll.tmp.{}", std::process::id()));
        fs::copy(&staged_src, &tmp).expect("copy staged pdfium.dll beside test binary");
        if fs::rename(&tmp, &dest).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
    resolve_pdfium_dll_path().expect("resolve pdfium.dll beside release test binary")
}

const WIDTH_24MP: u32 = 6000;
const HEIGHT_24MP: u32 = 4000;
const INCREMENTAL_BUDGET_MS: f64 = 33.0;
const BENCH_ITERATIONS: usize = 5;

fn duration_ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000.0
}

fn median_ms(samples: &mut [f64]) -> f64 {
    samples.sort_by(|a, b| a.total_cmp(b));
    samples[samples.len() / 2]
}

/// Builds a deterministic `6000×4000` (`96 MB`) textured RGBA image quickly without relying on
/// external fixture binaries.
fn build_synthetic_24mp_source() -> Arc<SourceImage> {
    let row_bytes = (WIDTH_24MP as usize) * 4;
    let total_bytes = row_bytes * (HEIGHT_24MP as usize);
    let mut pattern_row_a = vec![0u8; row_bytes];
    let mut pattern_row_b = vec![0u8; row_bytes];

    for x in 0..WIDTH_24MP as usize {
        let base = x * 4;
        let stripe = ((x / 16) % 2) as u8;
        pattern_row_a[base] = if stripe == 0 { 220 } else { 35 };
        pattern_row_a[base + 1] = ((x * 7) & 0xFF) as u8;
        pattern_row_a[base + 2] = if stripe == 0 { 45 } else { 215 };
        pattern_row_a[base + 3] = 255;

        pattern_row_b[base] = if stripe == 0 { 40 } else { 230 };
        pattern_row_b[base + 1] = ((x * 13 + 64) & 0xFF) as u8;
        pattern_row_b[base + 2] = if stripe == 0 { 210 } else { 50 };
        pattern_row_b[base + 3] = 255;
    }

    let mut rgba = vec![0u8; total_bytes];
    for y in 0..HEIGHT_24MP as usize {
        let row_slice = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
        if (y / 16) % 2 == 0 {
            row_slice.copy_from_slice(&pattern_row_a);
        } else {
            row_slice.copy_from_slice(&pattern_row_b);
        }
    }

    Arc::new(
        SourceImage::new(WIDTH_24MP, HEIGHT_24MP, rgba)
            .expect("6000x4000 24 MP RGBA source must satisfy pixel cap"),
    )
}

/// Builds a deterministic 5-page `lopdf` fixture with mixed vector text, color bars, a `/Rotate 90`
/// page, and document bookmarks for reproducible PDF open/render/export benchmarking:
/// - Page 0 (`612×792`): edited (`BENCH-SECRET-P0`)
/// - Page 1 (`612×792`): untouched (`BENCH-PUBLIC-P1`)
/// - Page 2 (`612×792`): edited (`BENCH-SECRET-P2`)
/// - Page 3 (`612×792` + `/Rotate 90` => `792×612`): edited (`BENCH-SECRET-P3-ROT`)
/// - Page 4 (`612×792`): untouched (`BENCH-PUBLIC-P4`)
fn write_five_page_benchmark_pdf(path: &Path) {
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();

    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });

    let page_specs: [(&str, bool, Option<i64>, &str); 5] = [
        ("BENCH-SECRET-P0", true, None, "Section 1 Secret"),
        ("BENCH-PUBLIC-P1", false, None, "Section 2 Public"),
        ("BENCH-SECRET-P2", true, None, "Section 3 Secret"),
        ("BENCH-SECRET-P3-ROT", true, Some(90), "Section 4 Rotated"),
        ("BENCH-PUBLIC-P4", false, None, "Section 5 Public"),
    ];

    let mut page_ids = Vec::with_capacity(page_specs.len());
    for (label, has_stripes, rotate, _) in page_specs {
        let mut ops = Vec::new();
        if has_stripes {
            ops.extend([
                Operation::new("rg", vec![0.92.into(), 0.12.into(), 0.10.into()]),
                Operation::new("re", vec![72.into(), 540.into(), 120.into(), 160.into()]),
                Operation::new("f", vec![]),
                Operation::new("rg", vec![0.10.into(), 0.25.into(), 0.90.into()]),
                Operation::new("re", vec![192.into(), 540.into(), 120.into(), 160.into()]),
                Operation::new("f", vec![]),
            ]);
        }
        ops.extend([
            Operation::new("rg", vec![0.0.into(), 0.0.into(), 0.0.into()]),
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 22.into()]),
            Operation::new("Td", vec![72.into(), 650.into()]),
            Operation::new("Tj", vec![Object::string_literal(label)]),
            Operation::new("ET", vec![]),
        ]);

        let stream_id = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: ops }.encode().unwrap(),
        ));

        let mut page_dict = dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => resources_id,
            "Contents" => stream_id,
        };
        if let Some(angle) = rotate {
            page_dict.set("Rotate", angle);
        }
        page_ids.push(doc.add_object(page_dict));
    }

    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids.iter().copied().map(Object::from).collect::<Vec<_>>(),
            "Count" => page_ids.len() as i64,
        }),
    );

    // Bookmarks pointing to all 5 pages.
    let outlines_id = doc.new_object_id();
    let bm_ids: Vec<_> = (0..page_ids.len()).map(|_| doc.new_object_id()).collect();
    for (idx, &bm_id) in bm_ids.iter().enumerate() {
        let mut bm = dictionary! {
            "Title" => Object::string_literal(page_specs[idx].3),
            "Parent" => outlines_id,
            "Dest" => vec![page_ids[idx].into(), "Fit".into()],
        };
        if idx > 0 {
            bm.set("Prev", bm_ids[idx - 1]);
        }
        if idx + 1 < bm_ids.len() {
            bm.set("Next", bm_ids[idx + 1]);
        }
        doc.objects.insert(bm_id, Object::Dictionary(bm));
    }
    doc.objects.insert(
        outlines_id,
        Object::Dictionary(dictionary! {
            "Type" => "Outlines",
            "First" => bm_ids[0],
            "Last" => *bm_ids.last().unwrap(),
            "Count" => bm_ids.len() as i64,
        }),
    );

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
        "Outlines" => outlines_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.compress();
    doc.save(path).expect("save 5-page benchmark PDF fixture");
}

#[test]
fn bench_24mp_incremental_dirty_region_and_working_memory_budget() {
    let build_start = Instant::now();
    let source = build_synthetic_24mp_source();
    let build_ms = duration_ms(build_start.elapsed());

    let source_bytes = source.byte_len();
    assert_eq!(source_bytes, 6000 * 4000 * 4);
    let default_sizes = default_mosaic_sizes(WIDTH_24MP, HEIGHT_24MP);
    assert_eq!(default_sizes.block_size, 60);
    assert_eq!(default_sizes.brush_radius, 120);

    let mut surface = MosaicSurfaceBuffer::new(Arc::clone(&source));
    let working_bytes = surface.allocated_working_bytes();
    let memory_ratio = working_bytes as f64 / source_bytes as f64;
    assert_eq!(
        working_bytes,
        source_bytes * 2,
        "MosaicSurfaceBuffer must allocate exact 2.00x source RGBA working memory"
    );
    assert!(
        working_bytes * 2 <= source_bytes * 5,
        "working memory ({working_bytes} bytes, {memory_ratio:.2}x) must stay <= 2.5x source RGBA"
    );

    // Warm up Rayon thread pool before timed measurements.
    let warmup_op = MosaicOp::Rect {
        x: 60.0,
        y: 60.0,
        width: 240.0,
        height: 180.0,
        block_size: default_sizes.block_size,
    };
    let warmup_dirty = surface
        .apply_op(&warmup_op, None)
        .expect("warmup rect dirty rect");
    assert!(surface.recompute_dirty_rect(warmup_dirty, &[], None));

    let rect_op = MosaicOp::Rect {
        x: 960.0,
        y: 720.0,
        width: 1200.0,
        height: 720.0,
        block_size: default_sizes.block_size,
    };
    let brush_from = SourcePoint::new(2400.0, 1600.0);
    let brush_to = SourcePoint::new(2820.0, 1780.0);
    let brush_radius = default_sizes.brush_radius as f32;

    let mut rect_samples = Vec::with_capacity(BENCH_ITERATIONS);
    let mut brush_samples = Vec::with_capacity(BENCH_ITERATIONS);
    let mut undo_samples = Vec::with_capacity(BENCH_ITERATIONS);

    for _ in 0..BENCH_ITERATIONS {
        // 1. Incremental single-rect dirty-region update.
        let t_rect = Instant::now();
        let rect_dirty = surface
            .apply_op(&rect_op, None)
            .expect("single-rect dirty region");
        rect_samples.push(duration_ms(t_rect.elapsed()));

        // 2. Incremental brush-segment dirty-region update.
        let t_brush = Instant::now();
        let brush_dirty = surface
            .apply_brush_segment(
                brush_from,
                brush_to,
                brush_radius,
                default_sizes.block_size,
                None,
            )
            .expect("brush-segment dirty region");
        brush_samples.push(duration_ms(t_brush.elapsed()));

        // Verify brush actually modified pixels inside its dirty region.
        let probe_idx = ((1650usize * WIDTH_24MP as usize) + 2550usize) * 4;
        assert_ne!(
            &surface.composite_rgba()[probe_idx..probe_idx + 4],
            &source.rgba[probe_idx..probe_idx + 4],
            "brush segment must redact source pixels"
        );

        // 3. Incremental undo dirty-region recompute (reverting brush while preserving rect).
        let t_undo = Instant::now();
        let undo_ok =
            surface.recompute_dirty_rect(brush_dirty, std::slice::from_ref(&rect_op), None);
        undo_samples.push(duration_ms(t_undo.elapsed()));
        assert!(undo_ok);

        // Brush probe pixel must be restored verbatim after undo.
        assert_eq!(
            &surface.composite_rgba()[probe_idx..probe_idx + 4],
            &source.rgba[probe_idx..probe_idx + 4],
            "undo dirty-region recompute must restore reverted brush region"
        );

        // Clean up rect before next iteration.
        assert!(surface.recompute_dirty_rect(rect_dirty, &[], None));
    }

    // Confirm zero working-memory growth across edits and undos.
    assert_eq!(surface.allocated_working_bytes(), working_bytes);
    assert_eq!(
        surface.composite_rgba(),
        source.rgba.as_slice(),
        "composite must match source verbatim after reverting all ops"
    );

    let rect_med = median_ms(&mut rect_samples);
    let rect_max = rect_samples.iter().copied().fold(0.0_f64, f64::max);
    let brush_med = median_ms(&mut brush_samples);
    let brush_max = brush_samples.iter().copied().fold(0.0_f64, f64::max);
    let undo_med = median_ms(&mut undo_samples);
    let undo_max = undo_samples.iter().copied().fold(0.0_f64, f64::max);

    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "\n[PERF 24MP ({profile})] 6000x4000 source={:.2} MB, working={:.2} MB ({:.2}x <= 2.50x), fixture_build={:.2} ms",
        source_bytes as f64 / 1_000_000.0,
        working_bytes as f64 / 1_000_000.0,
        memory_ratio,
        build_ms,
    );
    println!(
        "[PERF 24MP ({profile})] incremental_rect (1200x720, bs=60): median={rect_med:.2} ms, max={rect_max:.2} ms (budget < {INCREMENTAL_BUDGET_MS:.0} ms)"
    );
    println!(
        "[PERF 24MP ({profile})] incremental_brush_segment (r=120):    median={brush_med:.2} ms, max={brush_max:.2} ms (budget < {INCREMENTAL_BUDGET_MS:.0} ms)"
    );
    println!(
        "[PERF 24MP ({profile})] incremental_undo_dirty_recompute:     median={undo_med:.2} ms, max={undo_max:.2} ms (budget < {INCREMENTAL_BUDGET_MS:.0} ms)"
    );

    // Enforce strict < 33 ms interactive budget in release builds; debug builds still validate
    // memory and pixel-correctness invariants without flaking under unoptimized instrumentation.
    #[cfg(not(debug_assertions))]
    {
        assert!(
            rect_med < INCREMENTAL_BUDGET_MS,
            "24 MP incremental rect median {rect_med:.2} ms exceeded {INCREMENTAL_BUDGET_MS:.0} ms budget"
        );
        assert!(
            brush_med < INCREMENTAL_BUDGET_MS,
            "24 MP incremental brush segment median {brush_med:.2} ms exceeded {INCREMENTAL_BUDGET_MS:.0} ms budget"
        );
        assert!(
            undo_med < INCREMENTAL_BUDGET_MS,
            "24 MP incremental undo recompute median {undo_med:.2} ms exceeded {INCREMENTAL_BUDGET_MS:.0} ms budget"
        );
    }
}

#[test]
fn bench_multipage_pdf_open_zoom_render_and_redacted_page_replacement() {
    let dll_path = ensure_test_exe_pdfium_dll();
    assert!(dll_path.is_file());

    let dir = tempdir().expect("tempdir");
    let src_pdf = dir.path().join("bench_5page.pdf");
    write_five_page_benchmark_pdf(&src_pdf);
    let src_size = fs::metadata(&src_pdf).expect("stat source PDF").len();

    // 1. Metadata open timing.
    let t_open = Instant::now();
    let meta = open_pdf_metadata(&src_pdf).expect("open 5-page PDF metadata via pinned pdfium.dll");
    let open_ms = duration_ms(t_open.elapsed());
    assert_eq!(meta.page_count, 5);
    assert_eq!(meta.page_dimensions[0], (1700, 2200));
    assert_eq!(meta.page_dimensions[3], (2200, 1700));

    // 2. Zoom-aware renders populated into bounded LRU cache.
    let mut cache = PdfPageCache::default();
    let (p0_w, p0_h) = meta.page_dimensions[0];
    let (p2_w, p2_h) = meta.page_dimensions[2];
    let (p3_w, p3_h) = meta.page_dimensions[3];

    let (z05_w, z05_h) = zoom_render_dimensions(p0_w, p0_h, 0.5);
    let t_r05 = Instant::now();
    let img_05 = render_pdf_page_rgba(&src_pdf, 0, z05_w, z05_h).expect("render page 0 @ 0.5x");
    let render_05_ms = duration_ms(t_r05.elapsed());
    cache.insert(PdfCacheKey::new(0, z05_w, z05_h), Arc::clone(&img_05));

    let t_r10 = Instant::now();
    let img_10 = render_pdf_page_rgba(&src_pdf, 0, p0_w, p0_h).expect("render page 0 @ 1.0x");
    let render_10_ms = duration_ms(t_r10.elapsed());
    cache.insert(PdfCacheKey::new(0, p0_w, p0_h), Arc::clone(&img_10));

    let (z15_w, z15_h) = zoom_render_dimensions(p2_w, p2_h, 1.5);
    let t_r15 = Instant::now();
    let img_15 = render_pdf_page_rgba(&src_pdf, 2, z15_w, z15_h).expect("render page 2 @ 1.5x");
    let render_15_ms = duration_ms(t_r15.elapsed());
    cache.insert(PdfCacheKey::new(2, z15_w, z15_h), Arc::clone(&img_15));

    let t_rrot = Instant::now();
    let img_rot = render_pdf_page_rgba(&src_pdf, 3, p3_w, p3_h).expect("render /Rotate 90 page 3");
    let render_rot_ms = duration_ms(t_rrot.elapsed());
    cache.insert(PdfCacheKey::new(3, p3_w, p3_h), Arc::clone(&img_rot));

    assert!(
        cache.total_bytes() <= PDF_DEFAULT_CACHE_MAX_BYTES,
        "PDF page cache ({} bytes) exceeded default {} byte cap",
        cache.total_bytes(),
        PDF_DEFAULT_CACHE_MAX_BYTES
    );

    // 3. Redacted Page Replacement export (Pages 0, 2, 3 edited; Pages 1, 4 untouched vectors).
    let page_ops = vec![
        vec![MosaicOp::Rect {
            x: 180.0,
            y: 180.0,
            width: 560.0,
            height: 480.0,
            block_size: 32,
        }],
        vec![],
        vec![MosaicOp::Stroke {
            points: vec![
                SourcePoint::new(200.0, 260.0),
                SourcePoint::new(620.0, 420.0),
            ],
            radius: 48.0,
            block_size: 32,
        }],
        vec![MosaicOp::Rect {
            x: 240.0,
            y: 200.0,
            width: 640.0,
            height: 460.0,
            block_size: 32,
        }],
        vec![],
    ];

    let mut progress_steps = 0usize;
    let t_export = Instant::now();
    let exported =
        export_pdf_non_overwriting(&src_pdf, &page_ops, DEFAULT_EXPORT_SUFFIX, |_, _| {
            progress_steps += 1
        })
        .expect("Redacted Page Replacement export of 5-page PDF");
    let export_ms = duration_ms(t_export.elapsed());
    let exported_size = fs::metadata(&exported).expect("stat exported PDF").len();
    assert_eq!(progress_steps, 5);

    // 4. Re-open exported PDF and verify structure & Redacted Page Replacement invariants.
    let t_reopen = Instant::now();
    let exported_meta = open_pdf_metadata(&exported).expect("re-open exported PDF metadata");
    let reopen_warm_ms = duration_ms(t_reopen.elapsed());
    assert_eq!(exported_meta.page_count, 5);
    assert_eq!(exported_meta.page_dimensions, meta.page_dimensions);

    let loaded = Document::load(&exported).expect("parse exported PDF with lopdf");
    assert_eq!(loaded.get_pages().len(), 5);
    for (page_num, secret) in [
        (1u32, "BENCH-SECRET-P0"),
        (3u32, "BENCH-SECRET-P2"),
        (4u32, "BENCH-SECRET-P3-ROT"),
    ] {
        let text = loaded.extract_text(&[page_num]).unwrap_or_default();
        assert!(
            !text.contains(secret),
            "edited PDF page {page_num} must not retain extractable text `{secret}` (got {text:?})"
        );
    }
    for (page_num, public_text) in [(2u32, "BENCH-PUBLIC-P1"), (5u32, "BENCH-PUBLIC-P4")] {
        let text = loaded
            .extract_text(&[page_num])
            .expect("extract vector text from untouched page");
        assert!(
            text.contains(public_text),
            "untouched PDF page {page_num} must retain vector text `{public_text}` (got {text:?})"
        );
    }

    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "\n[PERF PDF 5-page ({profile})] src={src_size} B -> exported={exported_size} B, cache={:.2} MiB",
        cache.total_bytes() as f64 / (1024.0 * 1024.0)
    );
    println!(
        "[PERF PDF 5-page ({profile})] open_pdf_metadata (5p cold+init):      {open_ms:.2} ms"
    );
    println!(
        "[PERF PDF 5-page ({profile})] open_pdf_metadata (5p warm re-open):   {reopen_warm_ms:.2} ms"
    );
    println!(
        "[PERF PDF 5-page ({profile})] render page 0 @ 0.5x ({z05_w}x{z05_h}):        {render_05_ms:.2} ms"
    );
    println!(
        "[PERF PDF 5-page ({profile})] render page 0 @ 1.0x ({p0_w}x{p0_h}):       {render_10_ms:.2} ms"
    );
    println!(
        "[PERF PDF 5-page ({profile})] render page 2 @ 1.5x ({z15_w}x{z15_h}):       {render_15_ms:.2} ms"
    );
    println!(
        "[PERF PDF 5-page ({profile})] render page 3 /Rotate 90 ({p3_w}x{p3_h}):   {render_rot_ms:.2} ms"
    );
    println!(
        "[PERF PDF 5-page ({profile})] export Redacted Page Replacement (3/5): {export_ms:.2} ms"
    );
}
