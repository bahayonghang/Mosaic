//! Independent producer, GPUI foreground consumer. No display time is inferred
//! here: the external observer must see a marker *and* changed desktop pixels.

use std::{thread, time::Duration};

use gpui_kit::{App, AsyncWindowContext, Entity, Window};
use serde::Serialize;

use super::{
    Config, Input, Layout, MosaicShell, Position, Reference, active, fixture, now_ns, record,
};
use crate::shell::{SettingsStore, window_hwnd};

#[derive(Serialize)]
struct Ready {
    hwnd: isize,
    viewport: [f32; 4],
    probes: Vec<(usize, f32, f32)>,
}

fn produce(hz: usize, path: Vec<Position>) -> async_channel::Receiver<Input> {
    // Capacity includes the release: even the slow baseline never back-pressures
    // the producer, and the queue can hold only this one finite synthetic drag.
    let (tx, rx) = async_channel::bounded(path.len() + 1);
    thread::spawn(move || {
        let period = 1_000_000_000 / hz as u64;
        let mut start = 0;
        for i in 0..=path.len() {
            let position = path[i.min(path.len() - 1)];
            let target = start + i as u64 * period;
            if i != 0 {
                let remaining = target.saturating_sub(now_ns());
                if remaining > 1_000_000 {
                    thread::sleep(Duration::from_nanos(remaining - 1_000_000));
                }
                while now_ns() < target {
                    std::hint::spin_loop();
                }
            }
            let issued_ns = now_ns();
            if i == 0 {
                start = issued_ns;
            }
            if tx
                .try_send(Input {
                    position,
                    seq: i + 1,
                    release: i == path.len(),
                    scheduled_ns: start + i as u64 * period,
                    issued_ns,
                })
                .is_err()
            {
                return;
            }
        }
    });
    rx
}

async fn replay(cx: &mut AsyncWindowContext, hz: usize, path: Vec<Position>) -> u64 {
    let count = path.len() + 1;
    let rx = produce(hz, path);
    let mut start = 0;
    for i in 0..count {
        let input = rx.recv().await.unwrap();
        if i == 0 {
            start = input.issued_ns;
        }
        // Re-enter the foreground queue per event. A recv loop alone can drain
        // an entire backlog without ever yielding to GPUI's pending frames.
        let queue = rx.clone();
        cx.spawn(async move |cx| {
            cx.update(|window, cx| input.dispatch(queue.len() + 1, window, cx))
                .unwrap();
        })
        .await;
    }
    now_ns() - start
}

async fn until(cx: &mut AsyncWindowContext, condition: impl Fn() -> bool) -> bool {
    let deadline = now_ns() + 10_000_000_000;
    while !condition() {
        if now_ns() >= deadline {
            return false;
        }
        cx.background_executor()
            .timer(Duration::from_millis(16))
            .await;
    }
    true
}

pub(crate) fn launch(
    config: Config,
    shell: Entity<MosaicShell>,
    window: &mut Window,
    cx: &mut App,
) {
    let hwnd = window_hwnd(window).expect("desktop capture requires Windows");
    shell.update(cx, |s, cx| {
        s.settings_store = SettingsStore::at(config.dir.join("settings.json"));
        fixture::install(&config, s, window, cx);
    });
    window
        .spawn(cx, async move |cx| {
            let timer = cx.background_executor().clone();
            // The viewport's first layout reports actual client bounds via defer.
            let deadline = now_ns() + 10_000_000_000;
            let layout = loop {
                let layout = cx
                    .update(|_, cx| {
                        shell.update(cx, |s, cx| {
                            (s.viewport.viewport_width > 0. && s.viewport.viewport_height > 0.)
                                .then(|| Layout::new(s, true, cx))
                        })
                    })
                    .unwrap();
                if let Some(layout) = layout {
                    break layout;
                }
                assert!(now_ns() < deadline, "no viewport layout");
                timer.timer(Duration::from_millis(16)).await;
            };
            let warmup: Vec<_> = (0..config.hz * 2)
                .map(|i| layout.top(i as f32 / (config.hz * 2 - 1) as f32))
                .collect();
            let path = layout.sweep(config.hz);
            let ready = Ready {
                hwnd,
                viewport: [
                    layout.bounds.origin.x.into(),
                    layout.bounds.origin.y.into(),
                    layout.view.viewport_width,
                    layout.view.viewport_height,
                ],
                probes: path
                    .iter()
                    .enumerate()
                    .map(|(i, &(x, y))| (i + 1, x, y))
                    .collect(),
            };
            let source = cx
                .update(|_, cx| active(shell.read(cx)).0.source().clone())
                .unwrap();
            let (layout, warmup, path, reference) = timer
                .spawn(async move {
                    let reference = Reference::new(&layout, &source, &warmup, &path);
                    (layout, warmup, path, reference)
                })
                .await;
            let warmup_ns = replay(cx, config.hz, warmup).await;
            timer.timer(record::SETTLE).await;
            record::arm(&config, &layout, reference, warmup_ns);
            cx.update(|window, cx| layout.hover(window, cx)).unwrap();
            assert!(
                until(cx, record::marker_ready).await,
                "missing pristine paint"
            );
            timer.timer(record::SETTLE).await;
            config.write("ready", &ready);
            let go = config.dir.join("go");
            let deadline = now_ns() + 120_000_000_000;
            while !go.exists() {
                assert!(now_ns() < deadline, "no display observer");
                timer.timer(Duration::from_millis(20)).await;
            }
            replay(cx, config.hz, path).await;
            // A missing final paint must produce a failed trial, not an endless run.
            until(cx, record::released).await;
            timer.timer(record::SETTLE).await;
            let settled = record::paint_count();
            timer.timer(record::SETTLE).await;
            cx.update(|_, cx| {
                let trial = record::finish(shell.read(cx), settled);
                config.write("trial", &trial);
                cx.quit();
            })
            .unwrap();
        })
        .detach();
}
