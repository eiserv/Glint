//! Observations about the foreground application, displays and power.

use glint_core::config::{PowerSaving, Screen};
use glint_core::games;
use glint_platform::from_wide;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The last window that behaved like only a game does.
static PROVEN_GAME: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foreground {
    /// Lower case executable name.
    pub exe: String,
    pub elevated: bool,
    pub screen: Screen,
}

impl Foreground {
    pub fn detect() -> Self {
        unsafe {
            let window = GetForegroundWindow();
            let mut result = Self::default();
            if window.is_invalid() {
                return result;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            let (path, elevated) = process_info(pid);
            result.exe = path.rsplit('\\').next().unwrap_or("").to_lowercase();
            result.elevated = elevated;
            let class = class_name(window);
            let fullscreen = is_fullscreen(window, &class);
            let exclusive = SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
            let hidden = !pointer_visible();
            // Videos hide the pointer, but they never confine it. Windows drops the limits of a game
            // with every other window that appears, so having seen them once is enough.
            if exclusive || fullscreen && pointer_confined() {
                PROVEN_GAME.store(window.0 as isize, Ordering::Relaxed);
            }
            let known = || {
                PROVEN_GAME.load(Ordering::Relaxed) == window.0 as isize || games::is_likely(&path, &class)
            };
            let game = exclusive || fullscreen && (hidden || known());
            result.screen = Screen { fullscreen, game, pointer_hidden: game && hidden };
            result
        }
    }

    /// Whether the only news is that a game hides its pointer.
    pub fn only_lost_pointer(&self, before: &Self) -> bool {
        let visible = Screen { pointer_hidden: false, ..self.screen };
        self.screen.pointer_hidden && *before == Self { screen: visible, ..self.clone() }
    }
}

/// Whether Glint runs elevated, so Windows reports the input of every window.
pub fn is_elevated() -> bool {
    unsafe { process_info(GetCurrentProcessId()).1 }
}

/// The path of the program and whether it runs elevated.
unsafe fn process_info(pid: u32) -> (String, bool) {
    let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        // Processes that refuse even this are protected or belong to the system.
        return (String::new(), true);
    };
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let path =
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length)
            .map(|_| from_wide(&buffer))
            .unwrap_or_default();
    let mut token = HANDLE::default();
    let mut elevated = true;
    if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok() {
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = size_of::<TOKEN_ELEVATION>() as u32;
        let info = Some(&mut elevation as *mut _ as *mut _);
        if GetTokenInformation(token, TokenElevation, info, size, &mut size).is_ok() {
            elevated = elevation.TokenIsElevated != 0;
        }
        let _ = CloseHandle(token);
    }
    let _ = CloseHandle(process);
    (path, elevated)
}

unsafe fn class_name(window: HWND) -> String {
    let mut class = [0u16; 64];
    GetClassNameW(window, &mut class);
    from_wide(&class)
}

unsafe fn is_fullscreen(window: HWND, class: &str) -> bool {
    if matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd") {
        return false;
    }
    let mut rect = RECT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
    if GetWindowRect(window, &mut rect).is_err() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return false;
    }
    let m = info.rcMonitor;
    rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}

unsafe fn pointer_visible() -> bool {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    GetCursorInfo(&mut info).is_ok() && info.flags == CURSOR_SHOWING && !info.hCursor.is_invalid()
}

pub unsafe fn pointer_confined() -> bool {
    let mut clip = RECT::default();
    let screen = virtual_screen();
    GetClipCursor(&mut clip).is_ok()
        && (clip.left > screen.left
            || clip.top > screen.top
            || clip.right < screen.right
            || clip.bottom < screen.bottom)
}

/// The rectangle around all displays in physical pixels.
pub fn virtual_screen() -> RECT {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

pub fn should_save_power(setting: PowerSaving) -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    if setting == PowerSaving::Off || unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return false;
    }
    status.SystemStatusFlag == 1 || setting == PowerSaving::OnBattery && status.ACLineStatus == 0
}

#[derive(Clone, Copy, Debug)]
pub struct Display {
    pub handle: HMONITOR,
    pub dpi: u32,
    pub refresh: f64,
}

impl Display {
    pub fn at(point: POINT) -> Self {
        unsafe {
            let handle = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let (mut dpi, mut unused) = (96, 96);
            let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            let known = GetMonitorInfoW(handle, &mut info as *mut _ as *mut MONITORINFO).as_bool()
                && EnumDisplaySettingsW(
                    windows::core::PCWSTR(info.szDevice.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                )
                .as_bool();
            // 0 and 1 stand for an unspecified hardware default.
            let refresh =
                if known && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency as f64 } else { 60.0 };
            Self { handle, dpi, refresh }
        }
    }

    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
}
