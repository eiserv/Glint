//! Checks that effects stay in games that are played with the pointer and pause in all others.
//!
//! The test starts the real program next to a full screen window that acts like a game:
//! `cargo test -p glint --test games -- --ignored`

use glint_platform::ipc;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(window, message, w, l)
}

/// A full screen window with the class of a game engine or an unknown one.
unsafe fn game(class: PCWSTR) -> HWND {
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
        lpszClassName: class,
        ..Default::default()
    };
    RegisterClassW(&class);
    let (style, title) = (WS_POPUP | WS_VISIBLE, w!("Game"));
    let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let window = CreateWindowExW(
        WS_EX_TOPMOST,
        class.lpszClassName,
        title,
        style,
        0,
        0,
        width,
        height,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let _ = SetForegroundWindow(window);
    SetCursorPos(width / 2, height / 2).unwrap();
    window
}

/// Keeps the pointer on the display, as strategy games do to scroll at the edges.
unsafe fn confine() {
    let area = RECT {
        left: 0,
        top: 0,
        right: GetSystemMetrics(SM_CXSCREEN) - 1,
        bottom: GetSystemMetrics(SM_CYSCREEN),
    };
    let _ = ClipCursor(Some(&area));
}

unsafe fn overlay_is_shown() -> bool {
    let mut message = MSG::default();
    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
        DispatchMessageW(&message);
    }
    FindWindowW(w!("Glint.Overlay"), None).is_ok_and(|o| IsWindowVisible(o).as_bool())
}

/// Runs the game until the overlay is shown or gone. Returns the seconds this took.
unsafe fn overlay_becomes(shown: bool, confined: bool) -> f32 {
    let start = Instant::now();
    loop {
        if confined {
            // Windows drops the limits whenever another window becomes active.
            confine();
        }
        if overlay_is_shown() == shown {
            return start.elapsed().as_secs_f32();
        }
        assert!(start.elapsed() < Duration::from_secs(12), "timed out waiting for shown = {shown}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "covers the screen and replaces the cursors of this desktop"]
fn effects_follow_the_pointer_of_a_game() {
    assert!(ipc::engine().is_none(), "quit Glint before running this test");
    let home = std::env::temp_dir().join(format!("glint-games-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let config = r#"{"general":{"respect_reduced_motion":false,"pause_in_fullscreen":true}}"#;
    std::fs::write(home.join("config.json"), config).unwrap();
    unsafe {
        let window = game(w!("Glint.Game"));
        let mut engine = Command::new(env!("CARGO_BIN_EXE_glint"))
            .arg("--background")
            .env("GLINT_HOME", &home)
            .spawn()
            .expect("the engine starts");
        overlay_becomes(true, true);
        ShowCursor(false);
        // Turning the camera hides the pointer for a moment, which must not switch anything.
        assert!(overlay_becomes(false, true) > 1.0, "a short absence of the pointer already pauses");
        ShowCursor(true);
        overlay_becomes(true, true);

        // Any other window that appears removes the limits, and some games do not set them again.
        let _ = ClipCursor(None);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            assert!(overlay_is_shown(), "a known game pauses without its limits");
            std::thread::sleep(Duration::from_millis(20));
        }
        // An unknown program that covers the screen is a video or a presentation.
        let video = game(w!("Glint.Video"));
        overlay_becomes(false, false);
        let _ = DestroyWindow(video);
        // The class alone gives away a game that never sets any limits.
        let unity = game(w!("UnityWndClass"));
        overlay_becomes(true, false);
        let _ = DestroyWindow(unity);
        assert!(ipc::post(ipc::QUIT));
        assert!(engine.wait().unwrap().success());
        let _ = DestroyWindow(window);
    }
    std::fs::remove_dir_all(home).unwrap();
}
