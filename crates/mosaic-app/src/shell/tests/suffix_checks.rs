use std::{fs, path::Path};

use gpui_kit::{
    Entity, EntityInputHandler as _, TestAppContext, VisualTestContext, test::TestWindowExt as _,
};
use mosaic_core::{settings::load_settings_from, theme::ThemeMode, windows_os::query_text_scale};

use crate::{shell::MosaicShell, toolbar::TOOLBAR_EXPORT_ID};

use super::{Glyphs, keys, label, wait_for_surface, workbench_window};

fn open_export(vcx: &mut VisualTestContext, preview: &str) {
    keys(vcx, &["ctrl-,"]);
    wait_for_surface(vcx, &["跟随系统"], &["导出文件名后缀"]);
    keys(vcx, &["down", "down"]);
    wait_for_surface(vcx, &[preview], &["跟随系统"]);
    keys(vcx, &["tab"]);
}

fn replace(vcx: &mut VisualTestContext, text: &str) {
    vcx.update(|window, cx| {
        window.press("ctrl-a", cx);
        window.input(text, cx);
    });
}

// Start on Increase and leave focus on the family trigger.
pub(super) fn choose_font(vcx: &mut VisualTestContext, query: &str, family: &str) {
    keys(vcx, &["tab", "enter"]);
    wait_for_surface(vcx, &["搜索本机字体", "Arial", "Consolas"], &[]);
    replace(vcx, query);
    wait_for_surface(vcx, &[query, family], &["没有匹配的字体"]);
    keys(vcx, &["down", "enter"]);
    wait_for_surface(
        vcx,
        &[&format!("所选字体：{family}"), "界面字体"],
        &["搜索本机字体"],
    );
}

#[track_caller]
fn wait_for_prompt(vcx: &mut VisualTestContext) {
    wait_for_surface(
        vcx,
        &["保存后缀", "放弃更改", "继续编辑"],
        &["退出 Mosaic？", "返回工作台"],
    );
}

fn edited_image(cx: &mut TestAppContext, dir: &Path) -> (Entity<MosaicShell>, VisualTestContext) {
    let image = dir.join("证书.png");
    image::RgbaImage::from_fn(8, 5, |x, y| image::Rgba([x as u8, y as u8, 110, 255]))
        .save(&image)
        .unwrap();
    let (shell, mut vcx) = workbench_window(cx, dir.join("settings.json"), 900., 600.);
    vcx.update(|window, cx| {
        shell.update(cx, |s, cx| s.import_paths_async(vec![image], window, cx));
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        shell.update(cx, |s, cx| assert!(s.rotate_active_image(1, cx)));
    });
    (shell, vcx)
}

pub(super) fn window_exit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (shell, mut vcx) = edited_image(cx, dir.path());
    open_export(&mut vcx, "证书_打码版.jpg");
    replace(&mut vcx, "_bad/");
    // No frame or engine roundtrip between the edit and the native close request.
    assert!(!vcx.simulate_close());
    wait_for_prompt(&mut vcx);
    assert!(!vcx.simulate_close());
    keys(&mut vcx, &["shift-tab", "enter"]);
    wait_for_surface(
        &mut vcx,
        &["证书_bad/.jpg", "保留字符"],
        &["退出 Mosaic？", "放弃更改"],
    );
    assert!(!path.exists());
    replace(&mut vcx, "  _隐A9  ");
    assert!(!vcx.simulate_close());
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书_隐A9.jpg"], &["放弃更改"]);
    replace(&mut vcx, "  _审阅A9  ");
    assert!(!vcx.simulate_close());
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["shift-tab", "enter"]);
    wait_for_surface(&mut vcx, &["退出 Mosaic？", "仍然退出"], &["放弃更改"]);
    assert_eq!(load_settings_from(&path, None).export_suffix, "_审阅A9");
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书_审阅A9.jpg"], &["退出 Mosaic？"]);
    assert!(!vcx.simulate_close());
    wait_for_surface(&mut vcx, &["退出 Mosaic？"], &["保存后缀"]);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书_审阅A9.jpg"], &["退出 Mosaic？"]);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书.png"], &["保存后缀", "返回工作台"]);
    // A queued Enter and close must neither reuse the last saved suffix nor prompt twice.
    open_export(&mut vcx, "证书_审阅A9.jpg");
    replace(&mut vcx, "  𠀀  ");
    keys(&mut vcx, &["enter"]);
    assert!(!vcx.simulate_close());
    wait_for_surface(&mut vcx, &["退出 Mosaic？"], &["保存后缀"]);
    assert_eq!(load_settings_from(&path, None).export_suffix, "𠀀");
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书𠀀.jpg"], &["退出 Mosaic？"]);
    cx.update(|cx| assert_eq!(shell.read(cx).workspace.unexported_count(), 1));
}

pub(super) fn ime(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (shell, mut vcx) = workbench_window(cx, path.clone(), 900., 600.);
    open_export(&mut vcx, "证书_打码版.jpg");
    replace(&mut vcx, "_A");
    wait_for_surface(&mut vcx, &["证书_A.jpg"], &[]);
    let view = cx.update(|cx| shell.read(cx).settings_view.clone());
    vcx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(None, "shu", None, window, cx);
            assert_eq!(view.marked_text_range(window, cx), Some(2..5));
        });
        window.press("enter", cx);
        view.update(cx, |view, cx| {
            view.replace_text_in_range(None, "书", window, cx);
            assert_eq!(view.marked_text_range(window, cx), None);
        });
    });
    wait_for_surface(&mut vcx, &["证书_A书.jpg"], &["保存后缀"]);
    assert!(!path.exists(), "confirming the candidate is not Save");
    vcx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(None, "稿", None, window, cx);
            assert!(view.marked_text_range(window, cx).is_some());
        });
    });
    assert!(!vcx.simulate_close());
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书_A书稿.jpg"], &["放弃更改"]);
    assert!(!path.exists());
    keys(&mut vcx, &["enter", "escape"]);
    wait_for_surface(&mut vcx, &["打开文件夹"], &["返回工作台", "保存后缀"]);
    assert_eq!(load_settings_from(&path, None).export_suffix, "_A书稿");

    open_export(&mut vcx, "证书_A书稿.jpg");
    let handle = vcx.update(|window, cx| {
        use crate::shell::NshShellEvent;
        use mosaic_nsh::settings_surface::{SettingsMessage, SettingsSurfaceAction};

        shell.update(cx, |s, cx| {
            let stale = SettingsMessage {
                session_id: s.settings_session_id - 1,
                action: SettingsSurfaceAction::SaveExportSuffix {
                    export_suffix: "_上次草稿".into(),
                },
            };
            s.handle_nsh_event(NshShellEvent::Settings(stale), window, cx);
        });
        window.window_handle()
    });
    replace(&mut vcx, "_放弃");
    assert!(!vcx.simulate_close());
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["tab", "tab", "enter"]);
    // With no unexported documents, Discard must actually resume window close.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while cx.windows().contains(&handle) {
        assert!(std::time::Instant::now() < deadline, "close did not resume");
        vcx.update(|window, cx| window.render_frame(cx));
        vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(load_settings_from(&path, None).export_suffix, "_A书稿");
}

pub(super) fn guard_and_refresh(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (shell, mut vcx) = edited_image(cx, dir.path());
    open_export(&mut vcx, "证书_打码版.jpg");
    replace(&mut vcx, "  ");
    keys(&mut vcx, &["escape"]);
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["导出后缀不能为空"], &["放弃更改"]);
    let mixed = "中A9𠀀".repeat(8);
    replace(&mut vcx, &format!("{mixed}Z"));
    wait_for_surface(&mut vcx, &["当前 33 个字符"], &[]);
    vcx.deactivate_window();
    vcx.update(|window, cx| {
        window.activate_window();
        shell.update(cx, |s, cx| {
            s.refresh_os_and_sync(window, cx, false);
            s.set_export_lock(true, Some("正在导出…".into()), cx);
        });
    });
    wait_for_surface(&mut vcx, &["当前 33 个字符", "导出完成后再关闭窗口"], &[]);
    // Back via the navigation rail, without saving on blur.
    keys(&mut vcx, &["shift-tab", "shift-tab", "enter"]);
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["tab", "enter"]);
    wait_for_surface(&mut vcx, &["当前 33 个字符"], &["放弃更改"]);
    assert!(!path.exists());
    replace(&mut vcx, &mixed);
    wait_for_surface(&mut vcx, &[&mixed], &["导出后缀过长"]);
    assert!(!vcx.simulate_close());
    wait_for_prompt(&mut vcx);
    // The workspace changed while the decision was pending. Close must re-evaluate
    // unexported edits, and must not remove the window while the export lock is held.
    vcx.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.rotate_active_image(-1, cx));
            assert_eq!(s.workspace.unexported_count(), 0);
        });
    });
    keys(&mut vcx, &["tab", "tab", "enter"]);
    wait_for_surface(
        &mut vcx,
        &["证书_打码版.jpg", "导出完成后再关闭窗口"],
        &["退出 Mosaic？", "放弃更改"],
    );
    vcx.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.export_in_progress);
            s.set_export_lock(false, None, cx);
        });
    });
    wait_for_surface(&mut vcx, &["证书_打码版.jpg"], &["导出完成后再关闭窗口"]);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书.png"], &["返回工作台", "保存后缀"]);
    assert!(!path.exists());

    open_export(&mut vcx, "证书_打码版.jpg");
    replace(&mut vcx, &mixed);
    wait_for_surface(&mut vcx, &[&mixed], &[]);
    keys(&mut vcx, &["enter", "escape"]);
    wait_for_surface(&mut vcx, &["证书.png"], &["返回工作台", "保存后缀"]);
    assert_eq!(load_settings_from(&path, None).export_suffix, mixed);
}

fn export(vcx: &mut VisualTestContext, dir: &Path, name: &str, source: &[u8]) {
    wait_for_surface(vcx, &["证书.png"], &["返回工作台", "保存后缀"]);
    vcx.update(|window, cx| window.click(TOOLBAR_EXPORT_ID, cx));
    vcx.run_until_parked();
    assert_eq!(image::image_dimensions(dir.join(name)).unwrap(), (5, 8));
    assert_eq!(fs::read(dir.join("证书.png")).unwrap(), source);
}

pub(super) fn typography_and_export(cx: &mut TestAppContext, glyphs: &Glyphs) {
    let dir = tempfile::tempdir().unwrap();
    let (shell, mut vcx) = edited_image(cx, dir.path());
    let source = fs::read(dir.path().join("证书.png")).unwrap();
    export(&mut vcx, dir.path(), "证书_打码版.png", &source);
    let before = image::open(dir.path().join("证书_打码版.png")).unwrap();
    let transform = |cx: &mut gpui_kit::App| {
        let vp = &shell.read(cx).viewport;
        assert!(vp.is_fitted && vp.viewport_height > 0.);
        (vp.zoom, vp.pan_x, vp.pan_y)
    };
    let original = cx.update(transform);
    keys(&mut vcx, &["ctrl-,"]);
    wait_for_surface(&mut vcx, &["跟随系统"], &[]);
    keys(&mut vcx, &["down"]);
    wait_for_surface(&mut vcx, &["15 px"], &[]);
    keys(&mut vcx, &["tab", "tab"]);
    let preview = "PDF 第 3 页，共 12 页";
    let em = 15. * query_text_scale();
    glyphs.surface(&mut vcx, &[label(preview, em).family("Segoe UI")]);
    choose_font(&mut vcx, "aRi", "Arial");
    glyphs.surface(
        &mut vcx,
        &[
            label(preview, em).family("Arial"),
            label(preview, em).family("Segoe UI").hidden(),
        ],
    );
    keys(&mut vcx, &["shift-tab"]);
    for size in 16..=20 {
        keys(&mut vcx, &["enter"]);
        wait_for_surface(&mut vcx, &[&format!("{size} px")], &["重试"]);
    }
    let saved = load_settings_from(&dir.path().join("settings.json"), None);
    assert_eq!(saved.ui_font_family.as_deref(), Some("Arial"));
    assert_eq!(saved.ui_font_size, 20);
    keys(&mut vcx, &["escape"]);
    wait_for_surface(&mut vcx, &["证书.png"], &["返回工作台"]);
    assert_eq!(cx.update(transform), original);
    glyphs.surface(
        &mut vcx,
        &[label("导出", 20. * query_text_scale())
            .at(TOOLBAR_EXPORT_ID)
            .family("Arial")],
    );
    export(&mut vcx, dir.path(), "证书_打码版_2.png", &source);
    let after = image::open(dir.path().join("证书_打码版_2.png")).unwrap();
    assert_eq!(after.as_bytes(), before.as_bytes());
}

pub(super) fn typography_retry(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"export_suffix":"_已保存","theme":"dark"}"#).unwrap();
    let (_, mut vcx) = workbench_window(cx, path.clone(), 900., 600.);
    for (draft, preview, invalid) in [
        ("  _隐A/9  ", "证书_隐A/9.jpg", true),
        ("  _隐A9  ", "证书_隐A9.jpg", false),
    ] {
        open_export(&mut vcx, "证书_已保存.jpg");
        replace(&mut vcx, draft);
        wait_for_surface(&mut vcx, &[preview, draft], &[]);
        keys(&mut vcx, &["shift-tab"]);
        wait_for_surface(&mut vcx, &[preview], &[]);
        keys(&mut vcx, &["up"]);
        wait_for_surface(&mut vcx, &["15 px"], &[preview]);

        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        keys(&mut vcx, &["tab", "tab", "enter"]);
        wait_for_surface(
            &mut vcx,
            &["16 px", "所选字体：系统默认", "未能保存到本机", "重试"],
            &["所选字体：Arial"],
        );
        vcx.update(|window, _| {
            assert_eq!(window.rem_size(), gpui_kit::px(16. * query_text_scale()));
        });
        keys(&mut vcx, &["tab", "enter"]);
        wait_for_surface(&mut vcx, &["搜索本机字体", "字体列表", "Arial"], &[]);
        replace(&mut vcx, "不存在");
        // GPUI retains the last screen-reader announcement even after the
        // option is gone. Check the result list, not an isolated name.
        wait_for_surface(
            &mut vcx,
            &["没有匹配的字体", "所选字体：系统默认"],
            &["字体列表"],
        );
        keys(&mut vcx, &["escape"]);
        wait_for_surface(
            &mut vcx,
            &["界面字体", "16 px", "重试"],
            &["搜索本机字体", "放弃更改"],
        );
        keys(&mut vcx, &["shift-tab"]);
        choose_font(&mut vcx, "aRi", "Arial");
        keys(
            &mut vcx,
            &["shift-tab", "shift-tab", "shift-tab", "shift-tab"],
        );
        wait_for_surface(&mut vcx, &["16 px", "Arial", "重试"], &[]);
        keys(&mut vcx, &["down"]);
        wait_for_surface(&mut vcx, &[preview, "重试"], &["16 px"]);
        keys(&mut vcx, &["down"]);
        wait_for_surface(
            &mut vcx,
            &["首选：Arial", "实际：Arial", "回退", "重试"],
            &[preview, "16 px"],
        );
        keys(&mut vcx, &["up", "up"]);
        wait_for_surface(&mut vcx, &["16 px", "Arial", "重试"], &["实际：Arial"]);
        fs::remove_dir(&path).unwrap();
        keys(&mut vcx, &["tab", "enter"]);
        wait_for_surface(&mut vcx, &["16 px"], &["重试", "未能保存到本机"]);
        let retried = load_settings_from(&path, None);
        assert_eq!(retried.ui_font_size, 16);
        assert_eq!(retried.ui_font_family.as_deref(), Some("Arial"));
        assert_eq!(retried.export_suffix, "_已保存");

        // Retry unmounts on success; the last tab stop is typography Reset.
        keys(&mut vcx, &["shift-tab", "enter"]);
        wait_for_surface(
            &mut vcx,
            &["15 px", "所选字体：系统默认"],
            &["重试", "所选字体：Arial"],
        );
        keys(
            &mut vcx,
            &["shift-tab", "shift-tab", "shift-tab", "shift-tab"],
        );
        wait_for_surface(&mut vcx, &["15 px"], &[]);
        keys(&mut vcx, &["down"]);
        if invalid {
            wait_for_surface(&mut vcx, &[preview, draft, "保留字符"], &[]);
        } else {
            wait_for_surface(&mut vcx, &[preview, draft], &["保留字符"]);
        }
        let reset = load_settings_from(&path, None);
        assert_eq!(reset.ui_font_size, 15);
        assert_eq!(reset.ui_font_family, None);
        assert_eq!(reset.theme, ThemeMode::Dark);
        assert_eq!(reset.export_suffix, "_已保存");
        keys(&mut vcx, &["escape"]);
        wait_for_prompt(&mut vcx);
        keys(&mut vcx, &["tab", "tab", "enter"]);
        wait_for_surface(&mut vcx, &["打开文件夹"], &["返回工作台"]);
    }
}

pub(super) fn retry_exports(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (shell, mut vcx) = edited_image(cx, dir.path());
    let source = fs::read(dir.path().join("证书.png")).unwrap();
    fs::create_dir(&path).unwrap();
    open_export(&mut vcx, "证书_打码版.jpg");
    replace(&mut vcx, "_待保存");
    wait_for_surface(&mut vcx, &["证书_待保存.jpg"], &[]);
    keys(&mut vcx, &["escape"]);
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["shift-tab", "enter"]);
    wait_for_surface(
        &mut vcx,
        &["证书_待保存.jpg", "未能保存后缀"],
        &["放弃更改"],
    );
    replace(&mut vcx, "_新草稿");
    wait_for_surface(&mut vcx, &["证书_新草稿.jpg"], &[]);
    keys(&mut vcx, &["shift-tab"]);
    wait_for_surface(&mut vcx, &["证书_新草稿.jpg"], &[]);
    keys(&mut vcx, &["up", "up"]);
    wait_for_surface(&mut vcx, &["跟随系统"], &["证书_新草稿.jpg"]);
    // Change a live preference after the failed suffix save, then retry only that write.
    keys(&mut vcx, &["shift-tab", "shift-tab", "space"]);
    wait_for_surface(&mut vcx, &["未能保存到本机", "重试"], &[]);
    fs::remove_dir(&path).unwrap();
    keys(&mut vcx, &["tab", "tab", "tab", "enter"]);
    wait_for_surface(&mut vcx, &["跟随系统"], &["重试", "未能保存到本机"]);
    let live = load_settings_from(&path, None);
    assert!(live.reduce_transparency);
    assert_eq!(live.export_suffix, "_打码版");
    keys(&mut vcx, &["escape"]);
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["tab", "enter"]);
    wait_for_surface(
        &mut vcx,
        &["证书_新草稿.jpg", "未能保存后缀"],
        &["放弃更改"],
    );
    replace(&mut vcx, "_最终");
    wait_for_surface(&mut vcx, &["证书_最终.jpg"], &[]);
    keys(&mut vcx, &["escape"]);
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["tab", "tab", "enter"]);
    export(&mut vcx, dir.path(), "证书_打码版.png", &source);

    // A failed appearance write must not roll the live preference back when Save succeeds.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    keys(&mut vcx, &["ctrl-,"]);
    wait_for_surface(&mut vcx, &["跟随系统"], &["导出文件名后缀"]);
    vcx.update(|window, cx| {
        window.press("tab", cx);
        shell.update(cx, |s, cx| {
            s.material.os.high_contrast = true;
            s.sync_visual_state(window, cx);
            s.push_settings_surface_state(cx);
        });
    });
    wait_for_surface(&mut vcx, &["系统已开启高对比度模式"], &[]);
    keys(&mut vcx, &["left"]);
    wait_for_surface(&mut vcx, &["未能保存到本机"], &[]);
    fs::remove_dir(&path).unwrap();
    keys(&mut vcx, &["shift-tab", "shift-tab"]);
    wait_for_surface(&mut vcx, &["跟随系统"], &[]);
    keys(&mut vcx, &["down", "down"]);
    wait_for_surface(&mut vcx, &["证书_打码版.jpg"], &["证书_最终.jpg"]);
    keys(&mut vcx, &["tab", "tab"]);
    replace(&mut vcx, "  _最终  ");
    wait_for_surface(&mut vcx, &["证书_最终.jpg"], &[]);
    keys(&mut vcx, &["escape"]);
    wait_for_prompt(&mut vcx);
    keys(&mut vcx, &["shift-tab", "enter"]);
    export(&mut vcx, dir.path(), "证书_最终.png", &source);
    let reloaded = load_settings_from(&path, None);
    assert_eq!(reloaded.theme, ThemeMode::Black);
    assert!(reloaded.reduce_transparency);
    assert_eq!(reloaded.export_suffix, "_最终");
}
