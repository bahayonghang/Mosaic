//! Windows OS capabilities, DirectWrite queries, window icons and DWM synchronization.

use crate::material::{EffectiveBackdrop, OsCapabilities};

/// Absolute QPC timestamps share the DXGI Desktop Duplication LastPresentTime epoch.
/// No Instant/wall-clock synchronization or floating point conversion is involved.
#[cfg(all(windows, feature = "brush-bench"))]
pub mod brush_metrics {
    use std::sync::LazyLock;
    use windows_sys::Win32::System::{
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };

    fn frequency() -> u64 {
        static HZ: LazyLock<u64> = LazyLock::new(|| {
            let mut hz = 0;
            // SAFETY: the OS writes one signed 64-bit frequency into a valid local.
            assert_ne!(unsafe { QueryPerformanceFrequency(&mut hz) }, 0);
            assert!(hz > 0);
            hz as u64
        });
        *HZ
    }

    pub fn now_ns() -> u64 {
        let mut ticks = 0;
        // SAFETY: the counter output points to an initialized i64.
        assert_ne!(unsafe { QueryPerformanceCounter(&mut ticks) }, 0);
        (ticks as u128 * 1_000_000_000 / u128::from(frequency())) as u64
    }

    pub fn clock_error_ns() -> u64 {
        1_000_000_000u64.div_ceil(frequency())
    }

    pub fn peak_memory_bytes() -> Option<usize> {
        let cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut stats = PROCESS_MEMORY_COUNTERS {
            cb,
            ..Default::default()
        };
        // SAFETY: the current-process pseudo handle is valid throughout the call;
        // stats is a writable PROCESS_MEMORY_COUNTERS of exactly cb bytes.
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut stats, cb) };
        (ok != 0).then_some(stats.PeakWorkingSetSize)
    }
}

/// Queries real OS capabilities (Windows build via `RtlGetVersion`, High Contrast, System
/// Transparency via `Personalize\EnableTransparency`, and Reduced Motion via `SPI_GETCLIENTAREAANIMATION`).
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

#[cfg(windows)]
pub mod direct_write {
    use windows::{
        Win32::{
            Globalization::GetUserDefaultLocaleName,
            Graphics::DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_PROPERTY_ID_FAMILY_NAME,
                DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LOCALITY_LOCAL, DWriteCreateFactory,
                IDWriteFactory3, IDWriteFontSet,
            },
        },
        core::HSTRING,
    };

    /// A snapshot shared by all family queries in a single inventory scan.
    pub struct LocalFonts(IDWriteFontSet);

    pub struct FontCoverage {
        pub chinese: bool,
        pub latin: bool,
        pub single_weight: bool,
    }

    pub fn local_fonts() -> Option<LocalFonts> {
        // SAFETY: the factory owns the collection query and the out pointer
        // lives through the call. Exclude downloadable fonts and forced scans.
        unsafe {
            let factory: IDWriteFactory3 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let mut collection = None;
            factory
                .GetSystemFontCollection(false, &mut collection, false)
                .ok()?;
            Some(LocalFonts(collection?.GetFontSet().ok()?))
        }
    }

    /// Keep each localized alias beside its canonical family in the given order.
    pub fn with_localized_names(mut stack: Vec<String>) -> Vec<String> {
        let Some(set) = local_fonts() else {
            return stack;
        };
        let mut locale = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH, including NUL.
        // SAFETY: the binding passes the capacity of this writable slice.
        let len = unsafe { GetUserDefaultLocaleName(&mut locale) };
        if len == 0 {
            return stack;
        }
        let locale = HSTRING::from_wide(&locale[..len as usize - 1]);
        for index in (0..stack.len()).rev() {
            if let Some(alias) = set.localized_name(&stack[index], &locale)
                && !stack.contains(&alias)
            {
                stack.insert(index + 1, alias);
            }
        }
        stack
    }

    impl LocalFonts {
        fn localized_name(&self, family: &str, locale: &HSTRING) -> Option<String> {
            // SAFETY: both names are NUL-terminated through the query. The
            // output slice includes room for the terminator of the first value.
            unsafe {
                let names = self
                    .0
                    .GetMatchingFonts(
                        &HSTRING::from(family),
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )
                    .ok()?
                    .GetPropertyValues2(DWRITE_FONT_PROPERTY_ID_FAMILY_NAME, locale)
                    .ok()?;
                if names.GetCount() == 0 {
                    return None;
                }
                let len = names.GetStringLength(0).ok()? as usize;
                let mut value = vec![0; len + 1];
                names.GetString(0, &mut value).ok()?;
                String::from_utf16(&value[..len]).ok()
            }
        }

        /// Check both samples against the local normal and semibold faces, without fallback.
        pub fn coverage(&self, family: &str, chinese: &str, latin: &str) -> Option<FontCoverage> {
            let name = HSTRING::from(family);
            let face = |weight| {
                // SAFETY: the lookup borrows a live set and NUL-terminated name;
                // only the first match in a nonempty, local set is opened.
                unsafe {
                    let matches = self
                        .0
                        .GetMatchingFonts(
                            &name,
                            weight,
                            DWRITE_FONT_STRETCH_NORMAL,
                            DWRITE_FONT_STYLE_NORMAL,
                        )
                        .ok()?;
                    if matches.GetFontCount() == 0 {
                        return None;
                    }
                    let reference = matches.GetFontFaceReference(0).ok()?;
                    if reference.GetLocality() != DWRITE_LOCALITY_LOCAL {
                        return None;
                    }
                    let face = reference.CreateFontFace().ok()?;
                    if face.IsSymbolFont().as_bool() {
                        return None;
                    }
                    let supports = |sample: &str| {
                        sample
                            .chars()
                            .all(|ch| face.HasCharacter(ch as u32).as_bool())
                    };
                    Some((face.GetWeight(), supports(chinese), supports(latin)))
                }
            };
            let (normal, normal_chinese, normal_latin) = face(DWRITE_FONT_WEIGHT_NORMAL)?;
            let (emphasis, bold_chinese, bold_latin) = face(DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            Some(FontCoverage {
                chinese: normal_chinese && bold_chinese,
                latin: normal_latin && bold_latin,
                single_weight: normal == emphasis,
            })
        }
    }
}

#[cfg(windows)]
struct OwnedIcon(windows_sys::Win32::UI::WindowsAndMessaging::HICON);

#[cfg(windows)]
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: only non-shared handles created by LoadImageW enter this type.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(self.0) };
    }
}

/// Both icons are borrowed by the HWND until replaced or detached.
#[cfg(windows)]
#[must_use = "retain the icon pair for the window's lifetime"]
pub struct WindowIcons {
    hwnd: windows_sys::Win32::Foundation::HWND,
    thread: u32,
    small: OwnedIcon,
    large: OwnedIcon,
}

#[cfg(windows)]
impl Drop for WindowIcons {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, SendMessageW, WM_GETICON, WM_SETICON,
        };

        // SAFETY: destruction runs on the owning thread. Skip a destroyed or
        // recycled HWND, and detach only our own icons before the fields drop.
        unsafe {
            if GetWindowThreadProcessId(self.hwnd, std::ptr::null_mut()) != self.thread {
                return;
            }
            for role in [ICON_SMALL, ICON_BIG] {
                let current = SendMessageW(self.hwnd, WM_GETICON, role as usize, 0);
                if current == self.small.0 as isize || current == self.large.0 as isize {
                    SendMessageW(self.hwnd, WM_SETICON, role as usize, 0);
                }
            }
        }
    }
}

/// Select both shell icons for the current DPI on the thread that owns the live HWND.
/// Group 1 is also the window class icon selected by gpui-fast-windows.
#[cfg(windows)]
pub fn set_window_icons(hwnd: isize) -> std::io::Result<WindowIcons> {
    use windows_sys::Win32::{
        Foundation::HWND,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::{
                GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, IMAGE_ICON, LoadImageW, SM_CXICON,
                SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, WM_SETICON,
            },
        },
    };

    let hwnd = hwnd as HWND;
    // SAFETY: the caller supplies a live HWND. Null selects the current module;
    // MAKEINTRESOURCE(1) names our linked icon group. Do not share: Windows'
    // shared resource cache can return the same image for different sizes.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let dpi = GetDpiForWindow(hwnd);
        if module.is_null() || dpi == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let load = |cx, cy| {
            let width = GetSystemMetricsForDpi(cx, dpi);
            let height = GetSystemMetricsForDpi(cy, dpi);
            let group = std::ptr::without_provenance(1);
            let icon = LoadImageW(module, group, IMAGE_ICON, width, height, 0);
            if icon.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(OwnedIcon(icon))
        };
        // Stage the pair before changing either role. A failed second load
        // drops the first icon without disturbing the previous window icons.
        let icons = WindowIcons {
            hwnd,
            thread: GetWindowThreadProcessId(hwnd, std::ptr::null_mut()),
            small: load(SM_CXSMICON, SM_CYSMICON)?,
            large: load(SM_CXICON, SM_CYICON)?,
        };
        // Returned handles can be borrowed class icons; never destroy them.
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_SMALL as usize,
            icons.small.0 as isize,
        );
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icons.large.0 as isize);
        Ok(icons)
    }
}

/// Synchronizes `DWMWA_USE_IMMERSIVE_DARK_MODE` on the given `HWND` (`gpui-windows.md` §1).
///
/// Must be called unconditionally at four lifecycle moments:
/// 1. Before the first frame
/// 2. On every system appearance callback (including deferred post-GPUI re-sync)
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

/// Verifies that DWM composition is active and that the requested Windows 11 system backdrop
/// (`Mica`, `MicaAlt`, or `Acrylic`) was actually accepted on `hwnd` (`TKR-07`).
///
/// `gpui-fast-windows` logs and discards `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)` errors,
/// so querying `DwmIsCompositionEnabled` and `DwmGetWindowAttribute` lets Mosaic deterministically
/// detect runtime backdrop failures and fall back to opaque `Solid` tokens.
pub fn verify_dwm_backdrop(hwnd: isize, expected: EffectiveBackdrop) -> Result<(), String> {
    if expected == EffectiveBackdrop::Opaque {
        return Ok(());
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows_sys::Win32::Graphics::Dwm::{
            DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
            DWMWA_SYSTEMBACKDROP_TYPE, DwmGetWindowAttribute, DwmIsCompositionEnabled,
        };

        let mut composition_enabled: i32 = 0;
        // SAFETY: `composition_enabled` is a valid 4-byte BOOL output buffer.
        let comp_hr = unsafe { DwmIsCompositionEnabled(&raw mut composition_enabled) };
        if comp_hr != 0 || composition_enabled == 0 {
            return Err(format!(
                "DwmIsCompositionEnabled disabled (HRESULT=0x{comp_hr:08x}, enabled={composition_enabled})"
            ));
        }

        let expected_type = match expected {
            EffectiveBackdrop::Mica => DWMSBT_MAINWINDOW,
            EffectiveBackdrop::MicaAlt => DWMSBT_TABBEDWINDOW,
            EffectiveBackdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
            EffectiveBackdrop::Opaque => return Ok(()),
        };

        let mut actual_type: i32 = 0;
        // SAFETY: `hwnd` is a live window handle; `actual_type` matches `DWM_SYSTEMBACKDROP_TYPE`.
        let attr_hr = unsafe {
            DwmGetWindowAttribute(
                hwnd as *mut c_void,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&raw mut actual_type).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if attr_hr != 0 {
            return Err(format!(
                "DwmGetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE) HRESULT=0x{attr_hr:08x}"
            ));
        }
        if actual_type != expected_type {
            return Err(format!(
                "DWMWA_SYSTEMBACKDROP_TYPE mismatch (expected={expected_type}, actual={actual_type})"
            ));
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Err("non-Windows host cannot apply DWM system backdrop".to_owned())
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

/// Reads Windows Settings -> Personalization -> Colors -> Transparency effects
/// (`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\EnableTransparency`).
#[cfg(windows)]
fn query_system_transparency() -> bool {
    // Key absent on fresh profiles means OS default (transparency enabled).
    user_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    ) != Some(0)
}

/// Windows accessibility text enlargement, independent of per-monitor DPI.
/// Ignore unsupported registry values just like the NSH Windows backend.
pub fn query_text_scale() -> f32 {
    #[cfg(windows)]
    {
        user_dword(r"Software\Microsoft\Accessibility", "TextScaleFactor")
            .filter(|percent| (100..=225).contains(percent))
            .map_or(1.0, |percent| percent as f32 / 100.0)
    }
    #[cfg(not(windows))]
    {
        1.0
    }
}

#[cfg(windows)]
fn user_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let subkey = to_wide(subkey);
    let value_name = to_wide(value_name);
    let mut data: u32 = 1;
    let mut data_len = std::mem::size_of::<u32>() as u32;

    // SAFETY: Null-terminated UTF-16 pointers and 4-byte output buffer remain valid for the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut data).cast::<c_void>(),
            &raw mut data_len,
        )
    };
    (status == 0).then_some(data)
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
