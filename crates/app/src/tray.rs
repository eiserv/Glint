//! The icon in the notification area and its menu.

use glint_core::config::Config;
use glint_core::designs::app_icon;
use glint_platform::{cursors, wide};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Sent by the icon. The low word of `lParam` holds the mouse or keyboard event.
pub const MESSAGE: u32 = WM_APP + 100;

pub enum Command {
    Settings,
    Pause,
    Awake,
    Profile(usize),
    Exit,
}

pub struct Tray {
    window: HWND,
    icon: HICON,
}

impl Tray {
    pub fn new(window: HWND) -> Self {
        allow_dark_menus();
        Self { window, icon: HICON::default() }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            ..Default::default()
        }
    }

    /// Adds the icon or updates it.
    pub fn show(&mut self, paused: bool, awake: bool) {
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as u32;
            let Some(icon) = cursors::icon_from_image(&app_icon(size, paused)) else { return };
            let mut data = self.data();
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            data.uCallbackMessage = MESSAGE;
            data.hIcon = icon;
            let tip = wide(match (paused, awake) {
                (false, false) => "Glint",
                (true, false) => "Glint (paused)",
                (false, true) => "Glint (keeping awake)",
                (true, true) => "Glint (paused, keeping awake)",
            });
            data.szTip[..tip.len()].copy_from_slice(&tip);
            if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
                let _ = Shell_NotifyIconW(NIM_ADD, &data);
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
            }
            let old = std::mem::replace(&mut self.icon, icon);
            if !old.is_invalid() {
                let _ = DestroyIcon(old);
            }
        }
    }

    pub fn remove(&mut self) {
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
    }

    pub fn menu(&self, config: &Config, paused: bool) -> Option<Command> {
        const FIRST_PROFILE: usize = 100;
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let profiles = CreatePopupMenu().ok()?;
            for (i, profile) in config.profiles.iter().enumerate() {
                let checked = if profile.name == config.active_profile { MF_CHECKED } else { MF_UNCHECKED };
                // An ampersand would become an underlined shortcut.
                let name = wide(&profile.name.replace('&', "&&"));
                let _ = AppendMenuW(profiles, MF_STRING | checked, FIRST_PROFILE + i, PCWSTR(name.as_ptr()));
            }
            let checked = if paused { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Settings"));
            let _ = AppendMenuW(menu, MF_STRING | checked, 2, w!("Pause effects"));
            let checked = if config.general.awake.enabled { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, MF_STRING | checked, 4, w!("Keep awake"));
            let _ = AppendMenuW(menu, MF_POPUP, profiles.0 as usize, w!("Profile"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, 3, w!("Exit"));
            let _ = SetMenuDefaultItem(menu, 1, 0);

            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Without focus the menu would stay open after a click elsewhere.
            let _ = SetForegroundWindow(self.window);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let choice = TrackPopupMenu(menu, flags, at.x, at.y, None, self.window, None);
            let _ = PostMessageW(Some(self.window), WM_NULL, Default::default(), Default::default());
            let _ = DestroyMenu(menu);
            match choice.0 as usize {
                1 => Some(Command::Settings),
                2 => Some(Command::Pause),
                3 => Some(Command::Exit),
                4 => Some(Command::Awake),
                i if i >= FIRST_PROFILE => Some(Command::Profile(i - FIRST_PROFILE)),
                _ => None,
            }
        }
    }
}

/// Lets popup menus follow the dark mode of Windows.
///
/// There is no documented function for this. The export is used by Explorer itself, only looked up
/// at run time, and menus simply stay light should it ever disappear.
fn allow_dark_menus() {
    const ALLOW_DARK: i32 = 1;
    unsafe {
        let Ok(theme) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        // Exported by ordinal only.
        if let Some(set_mode) = GetProcAddress(theme, windows::core::PCSTR(135 as *const u8)) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(ALLOW_DARK);
        }
    }
}
