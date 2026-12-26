//! Pure-Rust Embedded NSH Surfaces and the shared app-owned narrow UI wrapper (`ui`) over `nsh/base`.

pub mod about_surface;
pub mod confirm_dialog;
pub mod empty_state;
pub mod folder_tree;
pub mod settings_surface;
pub mod ui;

pub use about_surface::AboutSurface;
pub use confirm_dialog::ConfirmDialogSurface;
pub use empty_state::EmptyStateSurface;
pub use folder_tree::FolderTreeSurface;
pub use settings_surface::SettingsSurface;
pub use ui::ui_sets;
