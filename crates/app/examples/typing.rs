//! Checks how typing behaves while the engine runs.
//!
//!     cargo run --release -p glint --example typing -- [window title] [folder for pictures]
//!
//! Opens a text field, types into it with messages addressed to that field only, and reports how
//! often the pointer changed its visibility, how often the overlay was shown or hidden and which
//! caret events Windows announced.

#[path = "common/mod.rs"]
mod common;

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static LOG: RefCell<Vec<(Instant, u32, i32)>> = const { RefCell::new(Vec::new()) };
    static SHOWN: Cell<u32> = const { Cell::new(0) };
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_CARET.0 {
        LOG.with_borrow_mut(|l| l.push((Instant::now(), event, child)));
        if event == EVENT_OBJECT_LOCATIONCHANGE && SHOWN.get() < 6 {
            SHOWN.set(SHOWN.get() + 1);
            let place = |object: &IAccessible, child: &VARIANT| {
                let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
                object.accLocation(&mut x, &mut y, &mut w, &mut h, child).map(|_| (x, y, w, h))
            };
            let (mut object, mut variant) = (None, VARIANT::default());
            let from_event = AccessibleObjectFromEvent(
                window,
                OBJID_CARET.0 as u32,
                child as u32,
                &mut object,
                &mut variant,
            )
            .and_then(|_| place(object.as_ref().unwrap(), &variant));
            let mut object: Option<IAccessible> = None;
            let itself = AccessibleObjectFromWindow(
                window,
                OBJID_CARET.0 as u32,
                &IAccessible::IID,
                &mut object as *mut _ as *mut _,
            )
            .and_then(|_| place(object.as_ref().unwrap(), &VARIANT::from(0)));
            println!("  child {child}: from event {from_event:?}, object itself {itself:?}");
        }
    }
}

fn pump(time: Duration, mut each: impl FnMut()) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        each();
        std::thread::sleep(Duration::from_micros(500));
    }
}

fn main() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut old = POINT::default();
        let _ = GetCursorPos(&mut old);
        let frame = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("STATIC"),
            w!("Glint typing test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            600,
            400,
            700,
            300,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let style = WINDOW_STYLE(ES_MULTILINE as u32) | WS_CHILD | WS_VISIBLE;
        let edit = CreateWindowExW(
            Default::default(),
            w!("EDIT"),
            None,
            style,
            0,
            0,
            690,
            260,
            Some(frame),
            None,
            None,
            None,
        )
        .unwrap();
        let _ = SetForegroundWindow(frame);
        let _ = SetFocus(Some(edit));
        // Another window with the given title can take the place of the text field.
        let (frame, edit, own) = match std::env::args().nth(1) {
            Some(title) => {
                let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
                let other = FindWindowW(None, PCWSTR(title.as_ptr())).expect("no window with this title");
                let _ = SetForegroundWindow(other);
                (other, other, frame)
            }
            None => (frame, edit, frame),
        };
        println!("test window in foreground: {}", GetForegroundWindow() == frame);
        let mut r = RECT::default();
        let _ = GetWindowRect(edit, &mut r);
        let _ = SetCursorPos(r.left + 300, r.top + 150);
        let hook = SetWinEventHook(0x8000, 0x80FF, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT);
        let overlay = FindWindowW(w!("Glint.Overlay"), None).unwrap_or_default();
        println!("engine running: {}", !overlay.is_invalid());

        let (mut pointer, mut shown) = (Vec::new(), Vec::new());
        let start = Instant::now();
        let mut watch = || {
            let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
            let visible = GetCursorInfo(&mut info).is_ok() && info.flags == CURSOR_SHOWING;
            let overlay = IsWindowVisible(overlay).as_bool();
            let ms = start.elapsed().as_millis();
            if pointer.last().is_none_or(|(_, v)| *v != visible) {
                pointer.push((ms, visible));
            }
            if shown.last().is_none_or(|(_, v)| *v != overlay) {
                shown.push((ms, overlay));
            }
        };
        pump(Duration::from_millis(500), &mut watch);
        for (i, c) in "smooth cursors feel great".encode_utf16().enumerate() {
            let _ = PostMessageW(Some(edit), WM_CHAR, WPARAM(c as usize), LPARAM(1));
            if let (15, Some(folder)) = (i, std::env::args().nth(2)) {
                pump(Duration::from_millis(25), &mut watch);
                let mut area = RECT::default();
                let _ = GetWindowRect(frame, &mut area);
                common::capture(area, &format!("{folder}/typing.bmp"), false);
            }
            pump(Duration::from_millis(110), &mut watch);
        }
        for _ in 0..8 {
            let _ = PostMessageW(Some(edit), WM_KEYDOWN, WPARAM(VK_LEFT.0 as usize), LPARAM(1));
            pump(Duration::from_millis(110), &mut watch);
        }
        // Jumps over the whole line, with a picture shortly after the first and the last ones.
        if let Some(folder) = std::env::args().nth(2) {
            let mut area = RECT::default();
            let _ = GetWindowRect(frame, &mut area);
            for (i, (key, wait)) in
                [(VK_HOME, 25), (VK_END, 25), (VK_HOME, 60), (VK_END, 60)].iter().enumerate()
            {
                let _ = PostMessageW(Some(edit), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(1));
                pump(Duration::from_millis(*wait), &mut watch);
                common::capture(area, &format!("{folder}/caret{i}.bmp"), false);
                pump(Duration::from_millis(400), &mut watch);
            }
        }
        let _ = UnhookWinEvent(hook);
        println!("pointer visibility changes: {} {:?}", pointer.len() - 1, pointer);
        println!("overlay visibility changes: {} {:?}", shown.len() - 1, shown);
        LOG.with_borrow(|l| {
            println!("caret events: {}", l.len());
            for (t, e, c) in l.iter().take(8) {
                println!("  {:>5} ms event {e:#x} child {c}", (*t - start).as_millis());
            }
        });
        let _ = DestroyWindow(own);
        let _ = SetCursorPos(old.x, old.y);
    }
}
