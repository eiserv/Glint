//! Appearance settings of Windows that Glint follows.

use crate::registry::{self, HKEY_CURRENT_USER};
use glint_core::config::Rgb;
use windows::Win32::UI::WindowsAndMessaging::*;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// `GLINT_ACCENT` overrides the color of Windows, for example `6EA0FF`.
pub fn accent() -> Rgb {
    let custom = std::env::var("GLINT_ACCENT").ok().and_then(|c| u32::from_str_radix(&c, 16).ok());
    if let Some(c) = custom {
        return [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    }
    // Stored as 0xAABBGGRR.
    let value = registry::read_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM", "AccentColor");
    value.map_or([0, 120, 212], |v| [v as u8, (v >> 8) as u8, (v >> 16) as u8])
}

/// `GLINT_THEME` overrides the choice, so both themes can be checked without changing Windows.
pub fn apps_use_dark() -> bool {
    if let Ok(theme) = std::env::var("GLINT_THEME") {
        return theme != "light";
    }
    registry::read_u32(HKEY_CURRENT_USER, PERSONALIZE, "AppsUseLightTheme") == Some(0)
}

/// Whether the taskbar is dark, which decides the color of the tray icon.
pub fn system_uses_dark() -> bool {
    registry::read_u32(HKEY_CURRENT_USER, PERSONALIZE, "SystemUsesLightTheme") != Some(1)
}

/// The "Animation effects" switch of the Windows accessibility settings.
pub fn animations_enabled() -> bool {
    let mut enabled = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled.as_bool()
}

pub fn high_contrast() -> bool {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    let mut info = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some(&mut info as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    info.dwFlags.contains(HCF_HIGHCONTRASTON)
}
