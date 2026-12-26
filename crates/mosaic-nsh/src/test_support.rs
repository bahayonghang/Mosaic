use nsh_core::{
    ApproxTextEngine, AttributedText, Core, EventKind, EventPayload, MountBatch, MountItem, NodeId,
    Points, Size, TextEngine, TextLayout,
    element::{Environment, JsEvent, Root},
    platform::{Idiom, InputModality, Os},
    tailwind::state,
    time::Clock,
};

pub fn mount(root: Root, channel: &str, width: f32) -> (Core<ApproxTextEngine>, MountBatch) {
    mount_scaled(root, channel, width, 1.0)
}

fn mount_scaled(
    root: Root,
    channel: &str,
    width: f32,
    font_scale: f32,
) -> (Core<ApproxTextEngine>, MountBatch) {
    mount_with_engine(ApproxTextEngine, root, channel, width, font_scale)
}

fn mount_with_engine<T: TextEngine + 'static>(
    engine: T,
    root: Root,
    channel: &str,
    width: f32,
    font_scale: f32,
) -> (Core<T>, MountBatch) {
    let window = Size::new(Points(width), Points(568.0));
    let mut app = Core::new(engine, window);
    apply_font_scale(&mut app, window, font_scale);
    let mut access = nsh_core::access::Access::default();
    access.declared.host.push(channel.to_owned());
    app.set_access(access.into());
    for set in crate::ui_sets() {
        app.extend_components(set);
    }
    app.mount_root(&root);
    let batch = app.commit().expect("surface mounted");
    (app, batch)
}

fn apply_font_scale(
    app: &mut Core<impl TextEngine + 'static>,
    window: Size<Points>,
    font_scale: f32,
) {
    // Like nsh-engine: the environment informs layout callbacks, the core scales glyphs.
    app.set_font_scale(font_scale);
    app.set_environment(Environment {
        window,
        font_scale,
        os: Os::Windows,
        idiom: Idiom::Desktop,
        ..Default::default()
    });
}

pub fn control(batch: &MountBatch, label: &str) -> Option<NodeId> {
    batch.items.iter().find_map(|item| match item {
        MountItem::ViewProps { id, props }
            if props.accessibility.label.as_deref() == Some(label) =>
        {
            Some(*id)
        }
        MountItem::AccessibilityLabel { id, label: name } if name.as_deref() == Some(label) => {
            Some(*id)
        }
        _ => None,
    })
}

pub fn text_contains(batch: &MountBatch, fragment: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item, MountItem::Text { text, .. } if text.text.contains(fragment)))
}

/// Inspect the actual runs handed to the renderer, not their parent control or its theme.
fn check_run(
    app: &Core<impl TextEngine + 'static>,
    batch: &MountBatch,
    label: &str,
    px: f32,
) -> nsh_core::Measurement {
    let (id, style) = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Text { id, text, .. }
                if text.text == label && (text.spans[0].style.font_size.0 - px).abs() < 0.01 =>
            {
                Some((*id, text.spans[0].style))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label}: no {px}px run"));
    let bounds = app.measure(id).unwrap();
    assert!(matches!(style.font_weight, 400 | 600));
    assert!(style.font_variant.has(nsh_core::FontVariant::TABULAR_NUMS));
    assert!(style.line_height.0 >= px * 1.25, "{label}: {style:?}");
    assert!(
        bounds.frame.size.height.0 + 1.0 >= style.line_height.0,
        "{label}: {bounds:?}"
    );
    bounds
}

#[test]
fn commands_and_headings_reach_the_renderer_without_a_compact_discount() {
    use crate::empty_state::WORKSPACE_ACTION_CHANNEL;
    use crate::folder_tree::FOLDER_TREE_ACTION_CHANNEL;
    use crate::settings_surface::SETTINGS_ACTION_CHANNEL;
    use crate::{EmptyStateSurface, FolderTreeSurface, SettingsSurface};
    for scale in [1.0, 2.0] {
        let (app, batch) = mount_scaled(
            Root::of::<EmptyStateSurface>(),
            WORKSPACE_ACTION_CHANNEL,
            900.0,
            scale,
        );
        check_run(&app, &batch, "打开文件夹", 15.0 * scale);
        check_run(&app, &batch, "拖入图片、PDF 或文件夹", 24.0 * scale);
        check_run(&app, &batch, "支持 JPG、PNG、WebP、BMP、PDF", 14.0 * scale);
        let (app, batch) = mount_scaled(
            Root::of::<FolderTreeSurface>(),
            FOLDER_TREE_ACTION_CHANNEL,
            240.0,
            scale,
        );
        check_run(&app, &batch, "文件", 17.0 * scale);
        check_run(&app, &batch, "重置", 15.0 * scale);
        for width in [900.0, 1280.0] {
            let (mut app, batch) = mount_scaled(
                Root::of::<SettingsSurface>(),
                SETTINGS_ACTION_CHANNEL,
                width,
                scale,
            );
            check_run(&app, &batch, "外观", 24.0 * scale);
            check_run(&app, &batch, "主题", 17.0 * scale);
            check_run(&app, &batch, "跟随系统", 15.0 * scale);
            let export = control(&batch, "导出").unwrap();
            app.component_event(export, EventKind::Press, &EventPayload::None);
            let details = app.commit().unwrap();
            check_run(&app, &details, "恢复默认", 15.0 * scale);
            let (field, style) = details
                .items
                .iter()
                .find_map(|item| match item {
                    MountItem::Input { id, config } => Some((*id, config.style)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(style.font_size.0, 15.0 * scale);
            assert!(app.measure(field).unwrap().frame.size.height.0 >= 15.0 * scale * 1.4 + 8.0);
            app.component_event(
                control(&batch, "关于").unwrap(),
                EventKind::Press,
                &EventPayload::None,
            );
            let about = app.commit().unwrap();
            check_run(&app, &about, "系统信息", 17.0 * scale);
        }
    }
}

#[test]
fn typography_preview_reflows_in_place_and_keeps_the_logical_value_at_large_os_scale() {
    use crate::settings_surface::{
        SETTINGS_ACTION_CHANNEL, SETTINGS_STATE_EVENT, SettingsSurface, SettingsSurfaceState,
    };
    for width in [400.0, 480.0, 760.0, 761.0, 900.0, 1280.0] {
        let (mut app, page) = mount(
            Root::of::<SettingsSurface>(),
            SETTINGS_ACTION_CHANNEL,
            width,
        );
        let tab = control(&page, "字体与大小").unwrap();
        app.component_event(tab, EventKind::Press, &EventPayload::None);
        let details = app.commit().unwrap();
        let decrease = control(&details, "减小字号").unwrap();
        let increase = control(&details, "增大字号").unwrap();
        let family = control(&details, "界面字体").unwrap();
        let reset = control(&details, "恢复默认").unwrap();
        check_run(&app, &details, "PDF 第 3 页，共 12 页", 15.0);
        for (ui_font_size, scale) in [(14, 14.0 / 15.0), (20, 2.0), (15, 1.0)] {
            let state = SettingsSurfaceState {
                ui_font_size,
                ..Default::default()
            };
            app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(state).unwrap());
            apply_font_scale(&mut app, Size::new(Points(width), Points(568.0)), scale);
            let update = app.commit().unwrap();
            check_run(&app, &update, "字体与大小", 24.0 * scale);
            let setting_label = check_run(&app, &update, "界面字号", 17.0 * scale);
            check_run(&app, &update, "PDF 第 3 页，共 12 页", 15.0 * scale);
            let preview = check_run(&app, &update, "报告_Q2_2026.pdf", 14.0 * scale);
            if width >= 900.0 {
                assert!(
                    preview.page.y.0 + preview.frame.size.height.0 <= 568.0,
                    "{width} at {scale}: mixed preview below the fold: {preview:?}"
                );
            }
            check_run(&app, &update, &format!("{ui_font_size} px"), 14.0 * scale);
            check_run(&app, &update, "界面字体", 15.0 * scale);
            check_run(&app, &update, "恢复默认", 15.0 * scale);
            let first = app.measure(decrease).unwrap();
            let wrapped =
                first.page.y.0 >= setting_label.page.y.0 + setting_label.frame.size.height.0;
            if width == 400.0 {
                assert!(wrapped, "insufficient label space at scale {scale}");
            } else if !wrapped {
                assert!(
                    first.page.x.0 - setting_label.page.x.0 >= 120.0 + 16.0,
                    "{width} at {scale}: {first:?}, {setting_label:?}"
                );
            }
            for id in [tab, decrease, increase, family, reset] {
                let bounds = app.measure(id).unwrap();
                assert!(
                    bounds.page.x.0 >= 0.0 && bounds.page.x.0 + bounds.frame.size.width.0 <= width,
                    "{width} at {scale}: {bounds:?}"
                );
                assert!(
                    bounds.page.y.0 + bounds.frame.size.height.0 <= 568.0,
                    "{width} at {scale}: {bounds:?}"
                );
            }
        }
    }
}

#[test]
fn font_picker_wraps_long_names_and_keeps_the_preview_and_reset_reachable() {
    use crate::settings_surface::{
        SETTINGS_ACTION_CHANNEL, SETTINGS_FONTS_EVENT, SettingsFonts, SettingsSurface,
    };
    let name = format!("示例 {} Bold", "WIDE".repeat(28));
    for width in [480.0, 761.0, 900.0, 1280.0] {
        let (mut app, page) = mount_scaled(
            Root::of::<SettingsSurface>(),
            SETTINGS_ACTION_CHANNEL,
            width,
            2.0,
        );
        app.component_event(
            control(&page, "字体与大小").unwrap(),
            EventKind::Press,
            &EventPayload::None,
        );
        let typography = app.commit().unwrap();
        let trigger = control(&typography, "界面字体").unwrap();
        app.component_event(trigger, EventKind::Press, &EventPayload::None);
        let picker = app.commit().unwrap();
        let list = control(&picker, "字体列表").unwrap();
        let names = SettingsFonts {
            session_id: 0,
            families: std::slice::from_ref(&name).into(),
        };
        app.host_event(SETTINGS_FONTS_EVENT, &serde_json::to_value(names).unwrap());
        let loaded = app.commit().unwrap();
        let selected = control(&loaded, &name).expect("full accessible name");
        let text = check_run(&app, &loaded, &name, 30.0);
        assert!(text.frame.size.height.0 > 60.0, "long row wraps at {width}");
        let bounds = app.measure(list).unwrap();
        assert!(
            text.page.x.0 + text.frame.size.width.0 <= bounds.page.x.0 + bounds.frame.size.width.0
        );
        app.component_event(selected, EventKind::Press, &EventPayload::None);
        let chosen = app.commit().unwrap();
        assert!(text_contains(&chosen, &name));
        for label in ["界面字体", "恢复默认"] {
            let button = app.measure(control(&typography, label).unwrap()).unwrap();
            assert!(
                button.page.y.0 + button.frame.size.height.0 <= 568.0,
                "{width}: {label} below the fold after selection: {button:?}"
            );
        }
    }
}

#[test]
fn larger_rendered_names_keep_a_full_line_and_a_separate_remove_target() {
    use crate::folder_tree::{
        FOLDER_TREE_ACTION_CHANNEL, FOLDER_TREE_STATE_EVENT, FolderTreeSurface,
        FolderTreeSurfaceState,
    };
    use mosaic_core::workspace::{DocumentKind, ImportDocumentInput, Workspace};

    let name = "原件-身份证明-Mosaic-0123456789.pdf";
    let mut workspace = Workspace::new();
    workspace.import_batch(vec![ImportDocumentInput::from_path(
        name,
        DocumentKind::Pdf,
    )]);
    let snapshot =
        serde_json::to_value(FolderTreeSurfaceState::from_workspace(&workspace)).unwrap();
    for width in [180.0, 240.0, 420.0] {
        let (mut app, _) = mount_scaled(
            Root::of::<FolderTreeSurface>(),
            FOLDER_TREE_ACTION_CHANNEL,
            width,
            2.0,
        );
        app.host_event(FOLDER_TREE_STATE_EVENT, &snapshot);
        let batch = app.commit().unwrap();
        check_run(&app, &batch, name, 30.0);
        let row = app.measure(control(&batch, name).unwrap()).unwrap();
        let remove = app
            .measure(control(&batch, &format!("移除 {name}")).unwrap())
            .unwrap();
        assert!(row.frame.size.height.0 >= 45.0);
        assert!(row.page.x.0 + row.frame.size.width.0 <= remove.page.x.0);
        assert!(remove.page.x.0 + remove.frame.size.width.0 <= width);
    }
}

#[test]
fn short_tree_can_scroll_from_folder_commands_to_a_document_during_export() {
    use crate::folder_tree::{
        FOLDER_TREE_ACTION_CHANNEL, FOLDER_TREE_STATE_EVENT, FolderTreeSurface,
        FolderTreeSurfaceState,
    };
    use mosaic_core::workspace::{DocumentKind, ImportDocumentInput, Workspace};

    let mut workspace = Workspace::new();
    workspace.import_batch(vec![
        ImportDocumentInput::from_path(r"D:\group\example.pdf", DocumentKind::Pdf)
            .with_folder(r"D:\group", vec![]),
    ]);
    let state = FolderTreeSurfaceState::from_workspace_with_export_busy(&workspace, true);
    assert!(state.tree.has_folders);
    let snapshot = serde_json::to_value(state).unwrap();
    // Remaining height below the title strip and multi-line PDF export status.
    for (width, height) in [(240., 240.), (180., 180.)] {
        let (mut app, _) = mount_with_engine(
            FullEmText,
            Root::of::<FolderTreeSurface>(),
            FOLDER_TREE_ACTION_CHANNEL,
            width,
            3.,
        );
        app.host_event(FOLDER_TREE_STATE_EVENT, &snapshot);
        let batch = app.commit().unwrap();
        let row = control(&batch, "example.pdf").expect("expanded PDF row");
        let window = Size::new(Points(width), Points(height));
        app.set_viewport(window);
        apply_font_scale(&mut app, window, 3.);
        let update = app.commit().unwrap();
        let (scroller, content) = update
            .items
            .iter()
            .chain(&batch.items)
            .find_map(|item| match item {
                MountItem::ScrollContent { id, size } => Some((*id, *size)),
                _ => None,
            })
            .unwrap();
        let viewport = app.measure(scroller).unwrap().frame.size.height;
        assert!(
            viewport >= app.measure(row).unwrap().frame.size.height,
            "{width}: {viewport:?}"
        );
        app.set_scroll_offset(
            scroller,
            nsh_core::Point::new(Points(0.), content.height - viewport),
            0,
        );
        app.commit();
        let rect = app.measure(row).unwrap();
        assert!(
            rect.page.y.0 >= 0. && rect.page.y + rect.frame.size.height <= window.height,
            "{rect:?}"
        );
    }
}

// ApproxTextEngine budgets 0.55 em even for Chinese. Model full-em advances
// without changing the mounted font sizes, line heights or viewport.
struct FullEmText;

impl TextEngine for FullEmText {
    type Prepared = <ApproxTextEngine as TextEngine>::Prepared;

    fn prepare(&self, text: &AttributedText) -> Self::Prepared {
        ApproxTextEngine.prepare(text)
    }

    fn measure(&self, text: &Self::Prepared, width: Option<Points>) -> Size<Points> {
        let size = ApproxTextEngine.measure(text, width.map(|w| w * 0.55));
        Size::new(size.width / 0.55, size.height)
    }

    fn layout(&self, text: &Self::Prepared, size: Size<Points>) -> TextLayout {
        ApproxTextEngine.layout(text, size)
    }
}

#[test]
fn settings_rail_keeps_back_and_every_category_visible_at_maximum_text_size() {
    use crate::settings_surface::{SETTINGS_ACTION_CHANNEL, SettingsSurface};

    let (mut app, page) = mount_with_engine(
        FullEmText,
        Root::of::<SettingsSurface>(),
        SETTINGS_ACTION_CHANNEL,
        900.0,
        1.0,
    );
    let items = ["返回工作台", "外观", "字体与大小", "导出", "关于"]
        .map(|label| (label, control(&page, label).unwrap()));
    // 900×600 less the title strip, then a work area shorter than the usual minimum.
    for (height, os_scale, rail) in [
        (568.0, 2.25, 54.0),
        (320.0, 2.25, 54.0),
        (320.0, 1.5, 54.0),
        (568.0, 1.5, 232.0),
    ] {
        let window = Size::new(Points(900.0), Points(height));
        app.set_viewport(window);
        apply_font_scale(&mut app, window, 20.0 / 15.0 * os_scale);
        let update = app.commit().unwrap();
        let mut bottom = 0.0;
        for (label, id) in items {
            let rect = app.measure(id).unwrap();
            assert!(
                rect.page.y.0 >= bottom && rect.frame.size.height.0 >= 40.0,
                "{height}: {label} overlaps or shrank: {rect:?}"
            );
            bottom = rect.page.y.0 + rect.frame.size.height.0;
            assert!(bottom <= height, "{height}: {label} is clipped: {rect:?}");
            assert!(
                rect.page.x.0 >= 0.0
                    && rect.frame.size.width.0 >= 20.0
                    && rect.page.x.0 + rect.frame.size.width.0 <= rail,
                "{height}: {label} outside the rail: {rect:?}"
            );
            if rail == 232.0 {
                let run = check_run(&app, &update, label, 20.0 * os_scale);
                assert!(
                    run.page.x >= rect.page.x
                        && run.page.x + run.frame.size.width <= rect.page.x + rect.frame.size.width
                        && run.page.y >= rect.page.y
                        && run.page.y.0 + run.frame.size.height.0 <= bottom,
                    "{label} extends outside its target: {run:?}, {rect:?}"
                );
            }
        }
    }
}

#[test]
fn even_a_work_area_shorter_than_the_icon_stack_can_reveal_about_and_back() {
    use crate::settings_surface::{SETTINGS_ACTION_CHANNEL, SettingsSurface};
    let (mut app, page) = mount_scaled(
        Root::of::<SettingsSurface>(),
        SETTINGS_ACTION_CHANNEL,
        900.0,
        20.0 / 15.0 * 2.25,
    );
    let window = Size::new(Points(900.0), Points(200.0));
    app.set_viewport(window);
    apply_font_scale(&mut app, window, 3.0);
    let update = app.commit().unwrap();
    let (rail, content) = update
        .items
        .iter()
        .chain(&page.items)
        .find_map(|item| match item {
            MountItem::ScrollContent { id, size } if app.measure(*id)?.page.x.0 == 0.0 => {
                Some((*id, *size))
            }
            _ => None,
        })
        .expect("the icon rail must scroll when it cannot fit");
    let bottom = content.height.0 - app.measure(rail).unwrap().frame.size.height.0;
    for (label, y) in [("关于", bottom), ("返回工作台", 0.0)] {
        let id = control(&page, label).unwrap();
        app.set_scroll_offset(rail, nsh_core::Point::new(Points(0.0), Points(y)), 0);
        app.commit();
        let rect = app.measure(id).unwrap();
        assert!(
            rect.page.y.0 >= 0.0 && rect.page.y + rect.frame.size.height <= window.height,
            "{label}: {rect:?}"
        );
    }
    assert_hint(
        &mut app,
        control(&page, "返回工作台").unwrap(),
        InputModality::Keyboard,
        "返回工作台",
    );
}

#[test]
fn enlarged_theme_choices_wrap_without_overlapping_the_next_setting() {
    use crate::settings_surface::{SETTINGS_ACTION_CHANNEL, SettingsSurface};
    for width in [480.0, 760.0, 761.0, 900.0, 1280.0] {
        let (app, batch) = mount_scaled(
            Root::of::<SettingsSurface>(),
            SETTINGS_ACTION_CHANNEL,
            width,
            2.0,
        );
        let bounds = |label| app.measure(control(&batch, label).unwrap()).unwrap();
        let next_row = bounds("纯色");
        for label in ["跟随系统", "浅色", "深色", "OLED 纯黑"] {
            let card = bounds(label);
            assert!(
                card.page.x.0 + card.frame.size.width.0 <= width,
                "{width}: {label} {card:?}"
            );
            assert!(card.page.y.0 + card.frame.size.height.0 <= next_row.page.y.0);
            check_run(&app, &batch, label, 30.0);
        }
    }
}

#[test]
fn enlarged_suffix_prompt_scrolls_from_its_title_to_all_three_actions() {
    use crate::settings_surface::{
        SETTINGS_ACTION_CHANNEL, SETTINGS_STATE_EVENT, SettingsSurface, SettingsSurfaceState,
    };

    // A 900×600 window leaves 568px below the title bar. Apply 225% OS enlargement once.
    let (mut app, page) = mount_scaled(
        Root::of::<SettingsSurface>(),
        SETTINGS_ACTION_CHANNEL,
        900.0,
        20.0 / 15.0 * 2.25,
    );
    let state = SettingsSurfaceState {
        ui_font_size: 20,
        ..Default::default()
    };
    app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(state).unwrap());
    app.commit();
    app.component_event(
        control(&page, "导出").unwrap(),
        EventKind::Press,
        &EventPayload::None,
    );
    let export = app.commit().unwrap();
    app.component_event(
        control(&export, "导出文件名后缀").unwrap(),
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "_审阅".into(),
            count: 1,
        },
    );
    app.commit();
    app.component_event(
        control(&page, "返回工作台").unwrap(),
        EventKind::Press,
        &EventPayload::None,
    );
    let prompt = app.commit().unwrap();
    let title = check_run(&app, &prompt, "保存导出后缀？", 51.0);
    assert!(title.page.y.0 >= 0.0);
    let actions = ["继续编辑", "放弃更改", "保存后缀"].map(|label| {
        check_run(&app, &prompt, label, 45.0);
        control(&prompt, label).unwrap()
    });
    let assert_visible = |app: &Core<ApproxTextEngine>, height| {
        for id in actions {
            let rect = app.measure(id).unwrap();
            assert!(rect.page.x.0 >= 0.0 && rect.page.x.0 + rect.frame.size.width.0 <= 900.0);
            assert!(rect.page.y.0 >= 0.0 && rect.page.y.0 + rect.frame.size.height.0 <= height);
        }
    };
    assert_visible(&app, 568.0);

    // ApproxTextEngine uses 0.55em even for CJK. Force overflow with a shorter viewport.
    let window = Size::new(Points(900.0), Points(320.0));
    app.set_viewport(window);
    apply_font_scale(&mut app, window, 3.0);
    let resized = app.commit().unwrap();
    let (scroller, content) = resized
        .items
        .iter()
        .chain(&prompt.items)
        .find_map(|item| match item {
            MountItem::ScrollContent { id, size } => Some((*id, *size)),
            _ => None,
        })
        .expect("the prompt must scroll when its wrapped actions exceed the viewport");
    let save = app.measure(actions[2]).unwrap();
    assert!(save.page.y.0 + save.frame.size.height.0 > window.height.0);
    let bottom = content.height.0 - app.measure(scroller).unwrap().frame.size.height.0;
    let offset = nsh_core::Point::new(Points(0.0), Points(bottom));
    app.set_scroll_offset(scroller, offset, 0);
    app.commit();
    assert_visible(&app, 320.0);
}

#[test]
fn confirmation_readouts_and_actions_have_room_for_enlarged_text() {
    use crate::{
        ConfirmDialogSurface,
        confirm_dialog::{
            CONFIRM_DIALOG_ACTION_CHANNEL, CONFIRM_DIALOG_STATE_EVENT, ConfirmDialogState,
        },
    };
    use mosaic_core::overlay::ConfirmDialogKind;

    for scale in [1.0, 2.0] {
        let (mut app, _) = mount_scaled(
            Root::of::<ConfirmDialogSurface>(),
            CONFIRM_DIALOG_ACTION_CHANNEL,
            460.0,
            scale,
        );
        let prompt = ConfirmDialogState {
            dialog: Some(ConfirmDialogKind::CloseWindow {
                unexported_count: 12,
            }),
        };
        app.host_event(
            CONFIRM_DIALOG_STATE_EVENT,
            &serde_json::to_value(prompt).unwrap(),
        );
        let dialog = app.commit().unwrap();
        check_run(&app, &dialog, "退出 Mosaic？", 17.0 * scale);
        check_run(&app, &dialog, "12", 14.0 * scale);
        check_run(&app, &dialog, "仍然退出", 15.0 * scale);
        for label in ["取消", "仍然退出"] {
            let button = app.measure(control(&dialog, label).unwrap()).unwrap();
            assert!(button.page.x.0 >= 0.0 && button.page.x.0 + button.frame.size.width.0 <= 460.0);
            assert!(button.frame.size.height.0 >= 15.0 * scale * 1.5);
        }
    }
}

pub fn assert_hint(
    app: &mut Core<ApproxTextEngine>,
    id: NodeId,
    modality: InputModality,
    label: &str,
) -> MountBatch {
    let clock = Clock::manual(std::time::SystemTime::UNIX_EPOCH);
    let _clock = clock.enter();
    app.set_input_modality(modality);
    if modality == InputModality::Pointer {
        let mouse = EventPayload::Mouse(nsh_core::MouseEvent::default());
        app.component_event(id, EventKind::MouseEnter, &mouse);
        app.commit();
        clock.advance_to(nsh_core::time::now() + std::time::Duration::from_millis(500));
        app.run_component_tasks();
    } else {
        app.set_states(id, state::FOCUSED);
        app.component_event(id, EventKind::Focus, &EventPayload::None);
    }
    let batch = app.commit();
    let mut events = Vec::new();
    app.take_events(&mut events);
    for event in events {
        if let JsEvent::Event(id, EventKind::Show, payload) = event {
            app.component_event(id, EventKind::Show, &payload);
        }
    }
    let overlay = app.commit().expect("hint overlay");
    assert!(
        text_contains(&overlay, label),
        "{modality:?} must disclose {label}"
    );
    batch.unwrap_or(overlay)
}
