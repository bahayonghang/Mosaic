//! Pure-Rust Embedded NSH Surfaces and the shared app-owned narrow UI wrapper (`ui`) over `nsh/base`.

pub mod confirm_dialog;
pub mod empty_state;
pub mod folder_tree;
pub mod settings_surface;
#[cfg(test)]
mod test_support;
pub mod ui;

pub use confirm_dialog::ConfirmDialogSurface;
pub use empty_state::EmptyStateSurface;
pub use folder_tree::FolderTreeSurface;
pub use settings_surface::SettingsSurface;
pub use ui::ui_sets;
