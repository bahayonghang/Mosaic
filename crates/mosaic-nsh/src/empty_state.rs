//! Live pure-Rust Embedded NSH Surface demonstrating the shared narrow UI wrapper (`#2` spike).

use nsh_base::theme;
use nsh_core::prelude::*;

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiTextRole, ui_badge, ui_button, ui_card, ui_pixel_mark_lg,
    ui_text,
};

/// Root pure-Rust Embedded NSH Surface hosted inside Mosaic's GPUI Kit window.
///
/// Consumes exclusively `crate::ui::*` primitives to verify:
/// 1. Live pure-Rust NSH rendering over `nsh-platform-gpui` (zero QuickJS).
/// 2. Reactive theme & light/dark/OLED projection from the GPUI Kit host.
/// 3. Windows DirectWrite CJK glyph rendering (`Microsoft YaHei UI`).
/// 4. Keyboard `Tab`/`Shift+Tab` focus traversal and pointer activation across the GPUI↔NSH seam.
#[component]
pub fn EmptyStateSurface() -> impl IntoElement {
    let last_action = signal(SharedString::from(
        "拖入图片、PDF 或文件夹，或点击下方按钮开始",
    ));
    let press_count = signal(0_u32);

    let on_open_files = move || {
        let n = press_count.get_untracked() + 1;
        press_count.set(n);
        last_action.set(SharedString::from(format!(
            "已触发「打开文件」交互（第 {n} 次）— 完整导入将在工单 #4 接入"
        )));
    };
    let on_open_folder = move || {
        let n = press_count.get_untracked() + 1;
        press_count.set(n);
        last_action.set(SharedString::from(format!(
            "已触发「打开文件夹」交互（第 {n} 次）— 完整目录扫描将在工单 #4 接入"
        )));
    };

    view()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .bg(move || theme().background)
        .p_6()
        .child(
            ui_card()
                .w(px(460.0))
                .items_center()
                .gap_4()
                .child(ui_pixel_mark_lg())
                .child(
                    view()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(ui_text("拖入图片、PDF 或文件夹", UiTextRole::Title))
                        .child(ui_text(
                            "支持 JPG、PNG、WebP、BMP、PDF；导出到新文件，不覆盖原文件",
                            UiTextRole::Meta,
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(ui_button(
                            "打开文件",
                            UiButtonVariant::Primary,
                            UiButtonSize::Md,
                            on_open_files,
                        ))
                        .child(ui_button(
                            "打开文件夹",
                            UiButtonVariant::Secondary,
                            UiButtonSize::Md,
                            on_open_folder,
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(ui_badge("Ctrl+O"))
                        .child(ui_text("打开文件", UiTextRole::Meta)),
                )
                .child(ui_text(move || last_action.get(), UiTextRole::Meta)),
        )
}
