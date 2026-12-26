use std::{cell::RefCell, time::Duration};

use gpui_kit::{
    App, Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    RenderImage, Window, fill, point, px, size,
};
use mosaic_core::{mosaic_types::DirtyRect, theme::ThemeTokens};
use serde::Serialize;

use super::{Config, Layout, Position, Reference, metrics, now_ns};
use crate::{shell::MosaicShell, theme_bridge::to_gpui_hsla};

pub(super) const SETTLE: Duration = Duration::from_millis(500);

#[derive(Default, Serialize)]
pub(super) struct Sample {
    pub seq: usize,
    pub scheduled_ns: u64,
    pub issued_ns: u64,
    pub delivered_ns: Option<u64>,
    pub changing: bool,
    pub ui_ns: u64,
    pub compose_ns: u64,
    pub preview_ns: u64,
    pub dirty_bytes: usize,
    pub converted_bytes: usize,
    pub new_images: usize,
    pub queue_depth: usize,
}

#[derive(Default, Serialize)]
pub(super) struct Hover {
    pub delivered: usize,
    pub converted_bytes: usize,
    ui_ns: Vec<u64>,
}

#[derive(Serialize)]
pub(super) struct Paint {
    pub seq: usize,
    paint_ns: u64,
    duration_ns: u64,
    submitted_bytes: usize,
}

#[derive(Serialize)]
pub(super) struct Trial {
    pub case: String,
    pub hz: usize,
    profile: &'static str,
    mode: &'static str,
    fixture_id: &'static str,
    trace_id: &'static str,
    clock_error_ns: u64,
    warmup_ns: u64,
    pub raster: [u32; 2],
    zoom: f32,
    viewport: [f32; 2],
    pub geometry_ok: bool,
    pub pixels_ok: bool,
    pub prefix_ok: bool,
    pub idle_ok: bool,
    peak_memory_bytes: Option<usize>,
    pub hover: Hover,
    pub samples: Vec<Sample>,
    pub paints: Vec<Paint>,
}

struct Recording {
    trial: Trial,
    reference: Reference,
    active: Option<Sample>,
    // The baseline replaces the entire image on every preparation. Associate the
    // immutable atlas key with its covered prefix, never with the latest cursor.
    image: Option<(usize, usize)>,
    submitted: Option<usize>,
    marker_ready: bool,
    bounds: Bounds<Pixels>,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

fn recording(f: impl FnOnce(&mut Recording)) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(r) = slot {
            f(r);
        }
    });
}

pub(super) fn arm(config: &Config, layout: &Layout, reference: Reference, warmup_ns: u64) {
    let count = reference.witnesses.len() + 1;
    RECORDING.set(Some(Recording {
        trial: Trial {
            case: config.case.clone(),
            hz: config.hz,
            mode: if layout.native { "capture" } else { "headless" },
            profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            fixture_id: "mosaic-texture-v1",
            trace_id: "sweep-v1",
            clock_error_ns: metrics::clock_error_ns(),
            warmup_ns,
            raster: layout.raster,
            viewport: [layout.view.viewport_width, layout.view.viewport_height],
            zoom: layout.view.zoom,
            geometry_ok: true,
            pixels_ok: false,
            prefix_ok: true,
            idle_ok: false,
            peak_memory_bytes: None,
            hover: Hover::default(),
            samples: Vec::with_capacity(count),
            paints: Vec::with_capacity(count + 32),
        },
        reference,
        active: None,
        image: None,
        submitted: None,
        marker_ready: false,
        bounds: layout.bounds,
    }));
}

pub(super) fn marker_ready() -> bool {
    RECORDING.with_borrow(|slot| slot.as_ref().unwrap().marker_ready)
}

pub(super) fn released() -> bool {
    RECORDING.with_borrow(|slot| {
        let r = slot.as_ref().unwrap();
        r.trial
            .paints
            .last()
            .is_some_and(|p| p.seq == r.reference.witnesses.len() + 1)
    })
}

pub(super) fn paint_count() -> usize {
    RECORDING.with_borrow(|slot| slot.as_ref().unwrap().trial.paints.len())
}

pub(super) fn finish(shell: &MosaicShell, settled: usize) -> Trial {
    let Recording {
        mut trial,
        reference,
        ..
    } = RECORDING.take().unwrap();
    trial.peak_memory_bytes = metrics::peak_memory_bytes();
    let (surface, history) = super::active(shell);
    trial.idle_ok = trial.paints.len() == settled;
    trial.geometry_ok &= history == reference.ops && shell.active_brush_stroke.is_none();
    trial.pixels_ok = reference.pixels_match(surface.source(), surface.composite_rgba());
    trial.prefix_ok &= trial
        .paints
        .last()
        .is_some_and(|p| p.seq == reference.witnesses.len() + 1);
    trial
}

pub(super) struct Input {
    pub position: Position,
    pub seq: usize,
    pub release: bool,
    pub scheduled_ns: u64,
    pub issued_ns: u64,
}

impl Input {
    pub fn dispatch(self, depth: usize, window: &mut Window, cx: &mut App) {
        let position = point(px(self.position.0), px(self.position.1));
        let button = MouseButton::Left;
        let event = if self.release {
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            })
        } else if self.seq == 1 {
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            })
        } else {
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: (self.seq != 0).then_some(button),
                ..Default::default()
            })
        };
        recording(|r| {
            r.active = Some(Sample {
                seq: self.seq,
                scheduled_ns: self.scheduled_ns,
                issued_ns: self.issued_ns,
                queue_depth: depth,
                ..Default::default()
            });
        });
        let start = now_ns();
        window.dispatch_event(event, cx);
        let duration = now_ns() - start;
        recording(|r| {
            let mut s = r.active.take().unwrap();
            s.ui_ns = duration;
            if self.seq == 0 {
                let hover = &mut r.trial.hover;
                hover.delivered += usize::from(s.delivered_ns.is_some());
                hover.ui_ns.push(duration);
                hover.converted_bytes += s.converted_bytes;
                return;
            }
            if self.release {
                // The protocol repeats the final position. Only the exact image
                // carrying that last move can also witness the released prefix.
                if let Some((_, prefix)) = &mut r.image
                    && *prefix + 1 == s.seq
                    && s.delivered_ns.is_some()
                {
                    *prefix = s.seq;
                }
            } else {
                s.changing = r.reference.witnesses[s.seq - 1].is_some();
            }
            r.trial.samples.push(s);
        });
    }
}

pub(crate) fn delivered() {
    recording(|r| {
        if let Some(s) = &mut r.active {
            r.trial.geometry_ok &= s.delivered_ns.replace(now_ns()).is_none();
        }
    });
}

pub(crate) fn composed(start: u64, dirty: Option<DirtyRect>) {
    let elapsed = now_ns() - start;
    recording(|r| {
        if let Some(s) = &mut r.active {
            s.compose_ns += elapsed;
            if let Some(rect) = dirty {
                s.dirty_bytes += rect.width as usize * rect.height as usize * 4;
            }
        }
    });
}

pub(crate) fn prepared(start: u64, image: Option<&RenderImage>) {
    let elapsed = now_ns() - start;
    recording(|r| {
        if let (Some(s), Some(image)) = (&mut r.active, image) {
            s.preview_ns += elapsed;
            s.converted_bytes += image.as_bytes(0).unwrap().len();
            s.new_images += usize::from(r.image.is_none_or(|(id, _)| id != image.id.0));
            if s.seq != 0 && s.delivered_ns.is_some() && s.dirty_bytes > 0 {
                r.image = Some((image.id.0, s.seq));
            }
        }
    });
}

pub(crate) fn painted(
    start: u64,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    image: &RenderImage,
    ok: bool,
) {
    let end = now_ns();
    recording(|r| {
        let seq = r
            .image
            .filter(|(id, _)| *id == image.id.0)
            .map_or(0, |(_, seq)| seq);
        let t = &mut r.trial;
        t.prefix_ok &= ok && bounds == r.bounds;
        if seq != 0 {
            let bytes = image.as_bytes(0).unwrap();
            t.prefix_ok &= t.paints.last().is_none_or(|p| p.seq <= seq)
                && r.reference
                    .witnesses
                    .iter()
                    .take(seq)
                    .flatten()
                    .all(|w| w.matches(bytes));
            // Estimate one atlas insertion per newly submitted immutable image,
            // not one transfer per conversion or per draw of a cached image.
            let submitted_bytes = if r.submitted.replace(image.id.0) == Some(image.id.0) {
                0
            } else {
                bytes.len()
            };
            if t.paints.len() < t.paints.capacity() {
                t.paints.push(Paint {
                    seq,
                    paint_ns: end,
                    duration_ns: end - start,
                    submitted_bytes,
                });
            } else {
                t.prefix_ok = false;
            }
        } else if !t.paints.is_empty() {
            t.prefix_ok = false;
        }
        if t.mode == "capture" {
            r.marker_ready = true;
            let white = to_gpui_hsla(ThemeTokens::light().on_accent);
            let black = to_gpui_hsla(ThemeTokens::oled().window_bg);
            for i in 0..18 {
                let lit = i == 0 || (i >= 2 && seq & (1 << (i - 2)) != 0);
                let origin = bounds.origin + point(px(4. + 5. * i as f32), px(4.));
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(5.), px(5.))),
                    if lit { white } else { black },
                ));
            }
        }
    });
}
