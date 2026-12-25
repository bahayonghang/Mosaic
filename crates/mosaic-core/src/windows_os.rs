//! Documented Windows OS capability queries and DWM attribute synchronization (`gpui-windows.md`).

use crate::material::OsCapabilities;

/// Queries real OS capabilities (Windows build via `RtlGetVersion`, High Contrast, Reduced Motion).
///
/// `system_dark_mode` can be seeded or overridden by GPUI's `WindowAppearance` observer.
pub fn query_os_capabilities(system_dark_mode: bool) -> OsCapabilities {
    #[cfg(windows)]
    {
        OsCapabilities {
            windows_build: query_windows_build_number(),
            high_contrast: query_high_contrast(),
            system_transparency_enabled: query_system_transparency(),
            system_dark_mode,
            reduce_motion: query_reduce_motion(),
        }
    }
    #[cfg(not(windows))]
    {
        OsCapabilities {
            windows_build: None,
            high_contrast: false,
            system_transparency_enabled: true,
            system_dark_mode,
            reduce_motion: false,
        }
    }
}

/// Synchronizes `DWMWA_USE_IMMERSIVE_DARK_MODE` on the given `HWND` (`gpui-windows.md` §1).
///
/// Must be called unconditionally at four lifecycle moments:
/// 1. Before the first frame
/// 2. On every system appearance callback
/// 3. On every window activation
/// 4. On every theme/material settings change
pub fn sync_dwm_dark_mode(hwnd: isize, is_dark: bool) -> Result<(), i32> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
        };
        let value: i32 = if is_dark { 1 } else { 0 };
        // SAFETY: `hwnd` is a live window handle supplied by the caller; `value` lives for the call.
        let hr = unsafe {
            DwmSetWindowAttribute(
                hwnd as *mut c_void,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if hr == 0 { Ok(()) } else { Err(hr) }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, is_dark);
        Ok(())
    }
}

/// Restores `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_DEFAULT` after leaving Acrylic (`gpui-windows.md` §6).
pub fn restore_dwm_default_corners(hwnd: isize) -> Result<(), i32> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DwmSetWindowAttribute,
        };
        let pref = DWMWCP_DEFAULT;
        // SAFETY: `hwnd` is a live window handle supplied by the caller; `pref` lives for the call.
        let hr = unsafe {
            DwmSetWindowAttribute(
                hwnd as *mut c_void,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const pref).cast::<c_void>(),
                std::mem::size_of_val(&pref) as u32,
            )
        };
        if hr == 0 { Ok(()) } else { Err(hr) }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Ok(())
    }
}

#[cfg(windows)]
fn query_windows_build_number() -> Option<u32> {
    // Debug-only override for testing Win10 fallback (`gpui-windows.md` §1); release ignores it.
    if cfg!(debug_assertions)
        && let Ok(val) = std::env::var("MOSAIC_DEBUG_WIN_BUILD")
        && let Ok(parsed) = val.trim().parse::<u32>()
    {
        return Some(parsed);
    }

    #[repr(C)]
    struct RtlOsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(lp_version_information: *mut RtlOsVersionInfoW) -> i32;
    }

    let mut info = RtlOsVersionInfoW {
        dw_os_version_info_size: std::mem::size_of::<RtlOsVersionInfoW>() as u32,
        dw_major_version: 0,
        dw_minor_version: 0,
        dw_build_number: 0,
        dw_platform_id: 0,
        sz_csd_version: [0; 128],
    };
    // SAFETY: `info` is properly sized and valid for writes by `RtlGetVersion`.
    let status = unsafe { RtlGetVersion(&raw mut info) };
    if status == 0 {
        Some(info.dw_build_number)
    } else {
        None
    }
}

#[cfg(windows)]
fn query_high_contrast() -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };
    // SAFETY: `hc` is zero-initialized with `cbSize` set per Win32 docs.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&raw mut hc).cast::<c_void>(),
            0,
        )
    };
    ok != 0 && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
}

#[cfg(windows)]
fn query_reduce_motion() -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };

    let mut enabled: i32 = 1;
    // SAFETY: `enabled` is a valid 4-byte BOOL buffer for `SPI_GETCLIENTAREAANIMATION`.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut enabled).cast::<c_void>(),
            0,
        )
    };
    ok != 0 && enabled == 0
}

#[cfg(windows)]
fn query_system_transparency() -> bool {
    // Debug-only override for testing reduced-transparency fallback without altering host settings.
    if cfg!(debug_assertions)
        && let Ok(val) = std::env::var("MOSAIC_DEBUG_SYSTEM_TRANSPARENCY")
    {
        return !matches!(val.trim(), "0" | "false" | "off");
    }
    // Default true; full WinRT `UISettings.AdvancedEffectsEnabled` integration can narrow this
    // when transparency is turned off at the OS level.
    true
}

#[cfg(test)]
mod tests {
    use super::query_os_capabilities;

    #[test]
    fn os_capabilities_query_does_not_panic() {
        let caps = query_os_capabilities(false);
        #[cfg(windows)]
        assert!(
            caps.windows_build.is_some_and(|b| b >= 10240),
            "expected valid Windows build from RtlGetVersion, got {:?}",
            caps.windows_build
        );
        #[cfg(not(windows))]
        assert_eq!(caps.windows_build, None);
    }
}
