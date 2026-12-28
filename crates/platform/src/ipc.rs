//! Window messages between the engine, the settings window and the installer.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ENGINE_CLASS: PCWSTR = w!("Glint.Engine");
pub const SETTINGS_CLASS: PCWSTR = w!("Glint.Settings");

/// The configuration changed on disk. A `wParam` of 1 also sets unchanged cursors again.
pub const RELOAD: u32 = WM_APP + 1;
/// Toggles the temporary pause.
pub const TOGGLE_PAUSE: u32 = WM_APP + 2;
/// Returns a combination of the `STATUS_*` flags.
pub const QUERY_STATUS: u32 = WM_APP + 3;
/// Ends the engine after restoring the Windows cursors.
pub const QUIT: u32 = WM_APP + 4;

pub const STATUS_RUNNING: isize = 1;
pub const STATUS_PAUSED: isize = 2;

pub fn engine() -> Option<HWND> {
    unsafe { FindWindowW(ENGINE_CLASS, None).ok() }
}

pub fn post(message: u32) -> bool {
    post_with(message, 0)
}

pub fn post_with(message: u32, value: usize) -> bool {
    engine().is_some_and(|window| unsafe {
        PostMessageW(Some(window), message, WPARAM(value), LPARAM(0)).is_ok()
    })
}

/// Status flags of the engine, 0 when it does not run.
pub fn status() -> isize {
    let Some(window) = engine() else { return 0 };
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(
            window,
            QUERY_STATUS,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            200,
            Some(&mut result),
        );
    }
    result as isize
}
