//! Pure-Rust Embedded NSH Surfaces and the shared app-owned narrow UI wrapper (`ui`) over `nsh/base`.

pub mod empty_state;
pub mod ui;

pub use empty_state::EmptyStateSurface;

/// Returns the NSH UI registries required by Mosaic's pure-Rust embedded surfaces.
pub fn ui_sets() -> Vec<nsh_core::element::Registry> {
    vec![nsh_base::registry()]
}
