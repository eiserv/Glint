//! Drives the real pointer along a fixed path and measures the running engine.
//!
//!     cargo run --release -p glint --example drive -- [seconds] [--capture file.bmp | --shake file.bmp]
//!
//! The numbers cover the engine and its guard as Task Manager reports them. The pointer moves by
//! itself during the test, no buttons are pressed.

#[path = "common/mod.rs"]
mod common;

use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Process(HANDLE);

impl Process {
    fn engine() -> Self {
        unsafe {
            let window = FindWindowW(w!("Glint.Engine"), None).expect("start glint.exe first");
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            Self(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid).unwrap())
        }
    }

    /// Processor time in milliseconds and clock cycles.
    fn cpu(&self) -> (f64, u64) {
        let mut t = [FILETIME::default(); 4];
        let [a, b, kernel, user] = &mut t;
        let mut cycles = 0;
        unsafe {
            GetProcessTimes(self.0, a, b, kernel, user).unwrap();
            QueryProcessCycleTime(self.0, &mut cycles).unwrap();
        }
        let ms = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e4;
        (ms(t[2]) + ms(t[3]), cycles)
    }

    /// Private working set and committed memory in megabytes.
    fn memory(&self) -> (f64, f64) {
        let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
        c.cb = size_of_val(&c) as u32;
        unsafe { GetProcessMemoryInfo(self.0, &mut c as *mut _ as *mut _, c.cb).unwrap() };
        (c.PrivateWorkingSetSize as f64 / 1048576.0, c.PrivateUsage as f64 / 1048576.0)
    }
}

fn last_input() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

fn move_to(x: f64, y: f64) {
    unsafe {
        let (sx, sy) =
            (GetSystemMetrics(SM_XVIRTUALSCREEN) as f64, GetSystemMetrics(SM_YVIRTUALSCREEN) as f64);
        let (sw, sh) =
            (GetSystemMetrics(SM_CXVIRTUALSCREEN) as f64, GetSystemMetrics(SM_CYVIRTUALSCREEN) as f64);
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: ((x + 0.5 - sx) * 65536.0 / sw) as i32,
                    dy: ((y + 0.5 - sy) * 65536.0 / sh) as i32,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    ..Default::default()
                },
            },
        };
        SendInput(&[input], size_of::<INPUT>() as i32);
    }
}

/// Follows a path for some time at 1000 reports per second, like a gaming mouse.
fn drive(seconds: f64, mut path: impl FnMut(f64) -> (f64, f64)) {
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < seconds {
        let (x, y) = path(start.elapsed().as_secs_f64());
        move_to(x, y);
        let next = Instant::now() + Duration::from_micros(1000);
        while Instant::now() < next {
            // Keeps the backdrop responsive, otherwise Windows shows the busy cursor over it.
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            std::hint::spin_loop();
        }
    }
}

fn main() {
    // Fails when the manifest already declares it.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds: f64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(8.0);
    let capture = args.iter().position(|a| a == "--capture").and_then(|i| args.get(i + 1));
    let mut origin = POINT::default();
    unsafe { GetCursorPos(&mut origin).unwrap() };
    let (cx, cy) =
        unsafe { (GetSystemMetrics(SM_CXSCREEN) as f64 / 2.0, GetSystemMetrics(SM_CYSCREEN) as f64 / 2.0) };
    let radius = cy * 0.45;
    let circle = |speed: f64| {
        move |t: f64| (cx + radius * (t * speed / radius).cos(), cy + radius * (t * speed / radius).sin())
    };

    if let Some(file) = capture {
        let backdrop = Backdrop::new(cx as i32, cy as i32, radius as i32 + 120);
        // Ends in the dark half with a trail that reaches into the light one.
        drive(12.05 * radius / 4200.0, circle(4200.0));
        common::capture(backdrop.area, file, true);
        let _ = unsafe { DestroyWindow(backdrop.window) };
        move_to(origin.x as f64, origin.y as f64);
        return;
    }

    if let Some(file) = args.iter().position(|a| a == "--shake").and_then(|i| args.get(i + 1)) {
        let backdrop = Backdrop::new(cx as i32, cy as i32, 260);
        let shape = || unsafe {
            let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
            let mut bitmap = BITMAP::default();
            let mut icon = ICONINFO::default();
            GetCursorInfo(&mut info).unwrap();
            GetIconInfo(HICON(info.hCursor.0), &mut icon).unwrap();
            GetObjectW(
                icon.hbmMask.into(),
                size_of::<BITMAP>() as i32,
                Some(&mut bitmap as *mut _ as *mut _),
            );
            bitmap.bmWidth
        };
        drive(0.2, |_| (cx, cy));
        println!("cursor before: {} px", shape());
        drive(1.0, |t| (cx + 110.0 * (t * 5.0 * std::f64::consts::TAU).sin(), cy));
        println!("cursor while shaking: {} px", shape());
        common::capture(backdrop.area, file, true);
        drive(1.6, |_| (cx, cy));
        println!("cursor afterwards: {} px", shape());
        let _ = unsafe { DestroyWindow(backdrop.window) };
        move_to(origin.x as f64, origin.y as f64);
        return;
    }

    let engine = Process::engine();
    let report = |name: &str, seconds: f64, before: (f64, u64)| {
        let after = engine.cpu();
        let (private, commit) = engine.memory();
        println!(
            "{name:<26}{:>9.2}%{:>14.2}{:>16.1}{:>12.1}",
            (after.0 - before.0) / seconds / 10.0,
            (after.1 - before.1) as f64 / seconds / 1e6,
            private,
            commit
        );
    };
    println!(
        "{:<26}{:>10}{:>14}{:>16}{:>12}",
        "phase", "one core", "Mcycles/s", "private WS MB", "commit MB"
    );
    let rest = |name: &str| {
        move_to(origin.x as f64, origin.y as f64);
        std::thread::sleep(Duration::from_secs(4));
        // Someone may be using the computer, so only seconds without any input count.
        let (mut cpu, mut cycles, mut counted) = (0.0, 0, 0.0);
        for _ in 0..25 {
            let (input, before) = (last_input(), engine.cpu());
            std::thread::sleep(Duration::from_secs(1));
            let after = engine.cpu();
            if input == last_input() {
                (cpu, cycles, counted) =
                    (cpu + after.0 - before.0, cycles + after.1 - before.1, counted + 1.0);
            }
            if counted >= seconds {
                break;
            }
        }
        let now = engine.cpu();
        report(name, f64::max(counted, 1.0), (now.0 - cpu, now.1 - cycles));
        if counted < seconds {
            println!("  only {counted} s without input");
        }
    };
    rest("resting pointer");
    for (name, speed) in
        [("moving, 800 px/s", 800.0), ("moving, 3000 px/s", 3000.0), ("moving, 8000 px/s", 8000.0)]
    {
        let before = engine.cpu();
        drive(seconds, circle(speed));
        report(name, seconds, before);
    }
    rest("resting again");
}

/// A two-tone window, so captures show nothing of the desktop.
struct Backdrop {
    window: HWND,
    area: RECT,
}

impl Backdrop {
    fn new(x: i32, y: i32, half: i32) -> Self {
        unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if message == WM_PAINT {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                let mut r = RECT::default();
                let _ = GetClientRect(window, &mut r);
                for (left, color) in [(0, 0x00F3_F3F3), (r.right / 2, 0x0020_2020)] {
                    let brush = CreateSolidBrush(COLORREF(color));
                    FillRect(dc, &RECT { left, right: left + r.right / 2, ..r }, brush);
                    let _ = DeleteObject(brush.into());
                }
                let _ = EndPaint(window, &paint);
                return LRESULT(0);
            }
            DefWindowProcW(window, message, w, l)
        }
        let area = RECT { left: x - half, top: y - half, right: x + half, bottom: y + half };
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                lpszClassName: w!("Glint.Backdrop"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class.lpszClassName,
                PCWSTR::null(),
                WS_POPUP,
                area.left,
                area.top,
                half * 2,
                half * 2,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(window);
            std::thread::sleep(Duration::from_millis(200));
            Self { window, area }
        }
    }
}
