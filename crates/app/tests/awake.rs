//! Checks that the clicks of the keep awake mode never reach another window.
//!
//! The test starts the real program, which moves the pointer and replaces the cursors of the
//! desktop: `cargo test -p glint --test awake -- --ignored`

use glint_platform::ipc;
use std::cell::Cell;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ORIGIN: POINT = POINT { x: 400, y: 400 };

thread_local! {
    static HIT: Cell<u32> = const { Cell::new(0) };
    static SENT: Cell<u32> = const { Cell::new(0) };
}

/// Another program: a window that counts clicks on itself and, through raw input, clicks anywhere.
unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => HIT.set(HIT.get() + 1),
        WM_INPUT => {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            let header = size_of::<RAWINPUTHEADER>() as u32;
            let target = Some(&mut raw as *mut _ as *mut _);
            GetRawInputData(HRAWINPUT(l.0 as *mut _), RID_INPUT, target, &mut size, header);
            let flags = raw.data.mouse.Anonymous.Anonymous.usButtonFlags as u32;
            if flags & (RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN) != 0 {
                SENT.set(SENT.get() + 1);
            }
        }
        _ => {}
    }
    DefWindowProcW(window, message, w, l)
}

unsafe fn bystander() -> HWND {
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        lpszClassName: w!("Glint.Bystander"),
        ..Default::default()
    };
    RegisterClassW(&class);
    let (style, title) = (WS_POPUP | WS_VISIBLE, w!("Bystander"));
    let (x, y) = (ORIGIN.x - 200, ORIGIN.y - 200);
    let window = CreateWindowExW(
        WS_EX_TOPMOST,
        class.lpszClassName,
        title,
        style,
        x,
        y,
        400,
        400,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let mouse = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: window };
    RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32).unwrap();
    let _ = SetForegroundWindow(window);
    window
}

/// Watches the desktop for a while. Returns how often the pointer left its place.
unsafe fn watch(window: HWND, cover: bool) -> u32 {
    let (start, mut trips, mut away) = (Instant::now(), 0, false);
    // Long enough for two rounds, the shortest interval is ten seconds.
    while start.elapsed() < Duration::from_secs(13) || away && start.elapsed() < Duration::from_secs(15) {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        if cover {
            SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
                .unwrap();
        }
        let mut at = POINT::default();
        GetCursorPos(&mut at).unwrap();
        trips += (at != ORIGIN && !away) as u32;
        away = at != ORIGIN;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!away, "the pointer returns to its place");
    trips
}

#[test]
#[ignore = "moves the pointer and replaces the cursors of this desktop"]
fn clicks_only_ever_reach_glint_itself() {
    assert!(ipc::engine().is_none(), "quit Glint before running this test");
    let home = std::env::temp_dir().join(format!("glint-awake-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let config = r#"{"general":{"awake":{"enabled":true,"after_s":30,"interval_s":10,"click":true}}}"#;
    std::fs::write(home.join("config.json"), config).unwrap();
    unsafe {
        let window = bystander();
        SetCursorPos(ORIGIN.x, ORIGIN.y).unwrap();
        let mut engine = Command::new(env!("CARGO_BIN_EXE_glint"))
            .arg("--background")
            .env("GLINT_HOME", &home)
            .spawn()
            .expect("the engine starts");

        // The first round starts after thirty seconds without input, on a CI machine at once.
        let first = Instant::now();
        while SENT.get() == 0 && first.elapsed() < Duration::from_secs(40) {
            watch(window, false);
        }
        let clicks = SENT.replace(0);
        assert!(clicks > 0, "Glint clicks while nothing is in the way");
        assert_eq!(HIT.get(), 0, "a click reached another window");

        let trips = watch(window, true);
        assert!(trips > 0, "the pointer still moves");
        assert_eq!((SENT.get(), HIT.get()), (0, 0), "no click while a window covers the pad");

        assert!(ipc::post(ipc::QUIT));
        assert!(engine.wait().unwrap().success());
        let _ = DestroyWindow(window);
    }
    let log = std::fs::read_to_string(home.join("glint.log")).unwrap_or_default();
    assert!(!log.contains("keep awake"), "{log}");
    std::fs::remove_dir_all(home).unwrap();
}
