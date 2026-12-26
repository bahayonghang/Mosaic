//! Synthetic-only GPUI driver. Launched in a dedicated process per case so the NSH
//! executor, allocator high-water mark and diagnostics cannot cross trial boundaries.

mod fixture;
mod native;
mod record;
mod reference;

use std::{env, fs, path::PathBuf};

use gpui_kit::{App, Bounds, Context, Pixels, Window};
use mosaic_core::{
    mosaic::MosaicSurfaceBuffer,
    mosaic_types::{MosaicOp, SourcePoint},
};
use serde::Serialize;

use super::{DocLoadState, MosaicShell, ViewportState};
pub(crate) use metrics::now_ns;
pub(crate) use native::launch;
use record::Input;
#[cfg(test)]
use record::Trial;
pub(crate) use record::{composed, delivered, painted, prepared};
use reference::Reference;

#[cfg(windows)]
use mosaic_core::windows_os::brush_metrics as metrics;

#[cfg(not(windows))]
mod metrics {
    use std::{sync::LazyLock, time::Instant};

    pub fn now_ns() -> u64 {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        START.elapsed().as_nanos() as u64
    }

    pub fn clock_error_ns() -> u64 {
        // Relative headless timings only; never eligible for a display correlation.
        1
    }

    pub fn peak_memory_bytes() -> Option<usize> {
        None
    }
}

type Position = (f32, f32);

pub(crate) struct Config {
    dir: PathBuf,
    case: String,
    hz: usize,
}

impl Config {
    pub(crate) fn from_env() -> Option<Self> {
        let dir = PathBuf::from(env::var_os("MOSAIC_BRUSH_DIR")?);
        let case = env::var("MOSAIC_BRUSH_CASE").unwrap();
        let hz = env::var("MOSAIC_BRUSH_HZ").unwrap().parse().unwrap();
        assert!(dir.is_absolute() && dir.is_dir());
        assert!(matches!(
            case.as_str(),
            "pdf27" | "pdf100" | "image0" | "image90" | "image180" | "image270"
        ));
        assert!(matches!(hz, 125 | 500));
        Some(Self { dir, case, hz })
    }

    fn turns(&self) -> u8 {
        match self.case.as_str() {
            "image90" => 1,
            "image180" => 2,
            "image270" => 3,
            _ => 0,
        }
    }

    fn write(&self, stem: &str, value: &impl Serialize) {
        let temp = self.dir.join(format!("{stem}.tmp"));
        let mut file = std::io::BufWriter::new(fs::File::create_new(&temp).unwrap());
        serde_json::to_writer(&mut file, value).unwrap();
        drop(file.into_inner().unwrap());
        fs::rename(temp, self.dir.join(format!("{stem}.json"))).unwrap();
    }
}

fn active(shell: &MosaicShell) -> (&MosaicSurfaceBuffer, &[MosaicOp]) {
    let id = &shell.workspace.active_document().unwrap().id;
    match &shell.doc_sessions[id] {
        DocLoadState::ReadyPdf(pdf) => (
            &pdf.active_surface.as_ref().unwrap().surface,
            pdf.current_redaction().ops(),
        ),
        DocLoadState::ReadyImage(image) => (&image.surface, image.redaction.ops()),
        _ => panic!("synthetic document did not load"),
    }
}

struct Layout {
    native: bool,
    bounds: Bounds<Pixels>,
    view: ViewportState,
    raster: [u32; 2],
    origin: Position,
    width: f32,
    step: f32,
}

impl Layout {
    fn new(shell: &mut MosaicShell, native: bool, cx: &mut Context<MosaicShell>) -> Self {
        let bounds = shell.viewport_cache.measured_bounds();
        let v = &mut shell.viewport;
        let (dw, dh) = v.display_dimensions();
        let w = dw as f32 * v.zoom;
        let h = dh as f32 * v.zoom;
        let margin = (47. * v.zoom + 12.).max(24.);
        v.pan_x = (v.viewport_width - w) / 2.;
        v.pan_y = (v.viewport_height - h) / 2.;
        let width = w.min(v.viewport_width) - margin * 2.;
        let step = (h.min(v.viewport_height) - margin * 2.) / 3.;
        assert!(width > 0. && step > 94. * v.zoom);
        let origin = (
            f32::from(bounds.origin.x) + v.pan_x.max(0.) + margin,
            f32::from(bounds.origin.y) + v.pan_y.max(0.) + margin,
        );
        let view = v.clone();
        let (surface, _) = active(shell);
        cx.notify();
        Self {
            native,
            bounds,
            view,
            origin,
            width,
            step,
            raster: [surface.width(), surface.height()],
        }
    }

    fn canonical(&self, (x, y): Position) -> SourcePoint {
        let v = &self.view;
        let x = (x - f32::from(self.bounds.origin.x) - v.pan_x) / v.zoom;
        let y = (y - f32::from(self.bounds.origin.y) - v.pan_y) / v.zoom;
        let w = v.image_width as f32;
        let h = v.image_height as f32;
        match v.rotation_quarter_turns {
            0 => SourcePoint::new(x, y),
            1 => SourcePoint::new(y, h - x),
            2 => SourcePoint::new(w - x, h - y),
            _ => SourcePoint::new(w - y, x),
        }
    }

    fn top(&self, fraction: f32) -> Position {
        (self.origin.0 + self.width * fraction, self.origin.1)
    }

    fn sweep(&self, hz: usize) -> Vec<Position> {
        let n = hz * 10;
        let length = self.width * 3. + self.step * 2.;
        let pitch = self.width + self.step;
        (0..if self.native { n } else { 4 })
            .map(|i| {
                let distance = length * i as f32 / (n - 1) as f32;
                let lane = (distance / pitch).floor();
                let along = distance - lane * pitch;
                let x = along.min(self.width);
                let y = (lane + 1.) * self.step + (along - self.width).max(0.);
                (
                    self.origin.0 + if lane == 1. { self.width - x } else { x },
                    self.origin.1 + y,
                )
            })
            .collect()
    }

    fn hover(&self, window: &mut Window, cx: &mut App) {
        for fraction in [0.25, 0.5, 0.75] {
            let now = now_ns();
            Input {
                position: self.top(fraction),
                seq: 0,
                release: false,
                scheduled_ns: now,
                issued_ns: now,
            }
            .dispatch(1, window, cx);
        }
    }
}

#[cfg(test)]
fn headless(cx: &mut gpui_kit::TestAppContext, config: &Config) -> Trial {
    use crate::{fonts::UiFonts, root_plugin::MosaicRootPlugin};
    use gpui_kit::{
        AppContext as _, VisualTestContext, base::Root, px, size, test::TestWindowExt as _,
    };
    use mosaic_core::settings::AppSettings;

    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::base::set_popups_beyond_window(false, cx);
        Root::register_plugin::<MosaicRootPlugin>(cx, MosaicRootPlugin::build);
    });
    let mut entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let fonts = UiFonts::new(
            "Segoe UI".into(),
            vec!["Microsoft YaHei UI".into()],
            "Consolas".into(),
        );
        let shell = cx.new(|cx| {
            let mut s = MosaicShell::new(fonts, AppSettings::default_for_os(None), window, cx);
            fixture::install(config, &mut s, window, cx);
            s
        });
        entity = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = entity.unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
    let layout = vcx.update(|window, cx| {
        let layout = shell.update(cx, |s, cx| Layout::new(s, false, cx));
        window.render_frame(cx);
        layout
    });
    let path = layout.sweep(config.hz);
    vcx.update(|window, cx| {
        let reference = Reference::new(&layout, active(shell.read(cx)).0.source(), &[], &path);
        record::arm(config, &layout, reference, 0);
        layout.hover(window, cx);
        window.render_frame(cx);
    });
    vcx.run_until_parked();
    let start = now_ns();
    let mut queue = Vec::with_capacity(path.len() + 1);
    for i in 0..=path.len() {
        queue.push(Input {
            position: path[i.min(path.len() - 1)],
            seq: i + 1,
            release: i == path.len(),
            scheduled_ns: start + i as u64 * (1_000_000_000 / config.hz as u64),
            issued_ns: now_ns(),
        });
    }
    vcx.update(|window, cx| {
        let count = queue.len();
        for (i, input) in queue.into_iter().enumerate() {
            input.dispatch(count - i, window, cx);
        }
        window.render_frame(cx);
    });
    vcx.run_until_parked();
    let settled = record::paint_count();
    cx.executor().advance_clock(record::SETTLE);
    vcx.run_until_parked();
    vcx.update(|_, cx| record::finish(shell.read(cx), settled))
}

#[cfg(test)]
#[gpui_kit::test]
#[ignore = "just bench-brush headless supplies the trial directory, fixture and cadence"]
fn brush_bench_replay(cx: &mut gpui_kit::TestAppContext) {
    let config = Config::from_env().unwrap();
    let trial = headless(cx, &config);
    config.write("trial", &trial);
    assert!(trial.geometry_ok && trial.pixels_ok && trial.prefix_ok && trial.idle_ok);
    assert_eq!(trial.hover.delivered, 3);
    assert_eq!(trial.hover.converted_bytes, 0);
    assert_eq!(trial.samples.len(), 5);
    let period = 1_000_000_000 / trial.hz as u64;
    for pair in trial.samples.windows(2) {
        assert_eq!(pair[1].scheduled_ns - pair[0].scheduled_ns, period);
        assert!(pair[0].issued_ns <= pair[1].issued_ns);
    }
    for sample in &trial.samples {
        assert!(sample.delivered_ns.unwrap() >= sample.issued_ns);
    }
    assert!(trial.samples.first().unwrap().changing);
    assert!(!trial.samples.last().unwrap().changing);
    assert_eq!(trial.paints.last().unwrap().seq, 5);
    if trial.case == "pdf27" {
        assert_eq!(trial.raster, [827, 1170]);
        let dot = &trial.samples[0];
        assert!(dot.dirty_bytes > 0 && dot.dirty_bytes < 32_768);
        assert_eq!(dot.converted_bytes, 3_870_360);
        assert_eq!(dot.new_images, 1);
    }
}
