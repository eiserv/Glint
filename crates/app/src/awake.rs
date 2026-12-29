//! Keeps the computer awake and the user present while nobody is there.
//!
//! This is the only part of Glint that creates input, and the only one that may. It is off by
//! default, waits until nobody has used the computer for a while and stops at the first sign of the
//! user. A click never reaches another program: Glint puts a tiny window of its own below the
//! pointer, asks Windows whether a click would land there, and clicks nowhere else.

use crate::environment::{pointer_confined, Foreground};
use crate::shared::log;
use glint_core::awake::Schedule;
use glint_core::config::Awake;
use glint_platform::cursors;
use std::cell::Cell;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Distance of the movement in pixels.
const STEP: i32 = 12;
/// Edge length of the window that catches the click.
const PAD: i32 = 24;
/// Time between going, clicking and cleaning up, so every program sees each position.
const PAUSE: u32 = 120;
/// Nothing depends on the exact second, so Windows may combine the timer with others.
const TOLERANCE: u32 = 1000;

thread_local! {
    static CAUGHT: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Waiting,
    /// The pointer is at `at` and has to go back to `from`.
    Away {
        from: POINT,
        at: POINT,
    },
    /// The click is on its way to the pad.
    Clicked,
}

pub struct KeepAwake {
    window: HWND,
    timer: usize,
    settings: Awake,
    active: bool,
    schedule: Schedule,
    phase: Phase,
    pad: Option<HWND>,
    /// A click did not arrive at the pad, so there are no more until the settings change.
    distrusted: bool,
}

impl KeepAwake {
    pub fn new(window: HWND, timer: usize) -> Self {
        Self {
            window,
            timer,
            settings: Awake::default(),
            active: false,
            schedule: Schedule::default(),
            phase: Phase::Waiting,
            pad: None,
            distrusted: false,
        }
    }

    /// Applies the settings. `allowed` is false while the computer is locked or saves its battery.
    pub fn update(&mut self, settings: &Awake, allowed: bool) {
        let active = settings.enabled && allowed;
        if self.active == active && self.settings == *settings {
            return;
        }
        self.settings = settings.clone();
        self.distrusted = false;
        if self.active != active {
            self.active = active;
            let needed = if active { ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { Default::default() };
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | needed) };
        }
        if active && self.acts() {
            self.wait();
        } else {
            self.stop();
        }
    }

    /// Ends everything and leaves the pointer where it is.
    pub fn stop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), self.timer);
            if let Some(pad) = self.pad.take() {
                let _ = DestroyWindow(pad);
            }
        }
        self.phase = Phase::Waiting;
    }

    /// Without input the computer stays awake, but programs still notice that nobody is there.
    fn acts(&self) -> bool {
        self.settings.move_pointer || self.settings.click
    }

    fn wait(&mut self) {
        let due = self.schedule.due_in(unsafe { GetTickCount() }, last_input(), &self.settings);
        self.phase = Phase::Waiting;
        self.hide_pad();
        unsafe { SetCoalescableTimer(Some(self.window), self.timer, due.max(10), None, TOLERANCE) };
    }

    fn pause(&self) {
        unsafe { SetTimer(Some(self.window), self.timer, PAUSE, None) };
    }

    /// The timer fired.
    pub fn tick(&mut self) {
        if !self.active {
            return self.stop();
        }
        match self.phase {
            Phase::Waiting => {
                let due = self.schedule.due_in(unsafe { GetTickCount() }, last_input(), &self.settings);
                if due == 0 {
                    self.leave();
                } else {
                    self.wait();
                }
            }
            Phase::Away { from, at } => self.come_back(from, at),
            Phase::Clicked => {
                if !CAUGHT.replace(false) {
                    self.distrusted = true;
                    log("keep awake: a click was not seen again, so there are no more until the settings change");
                }
                self.wait();
            }
        }
    }

    fn leave(&mut self) {
        let mut from = POINT::default();
        // Fails on the secure desktop. Everything else tells that something is going on.
        let ready = unsafe { GetCursorPos(&mut from) }.is_ok() && is_calm();
        if ready {
            let at = beside(from);
            if self.settings.click && !self.distrusted {
                self.show_pad(at);
            }
            send(&[move_to(at)]);
        }
        self.schedule.acted(unsafe { GetTickCount() });
        if ready {
            self.phase = Phase::Away { from, at: beside(from) };
            self.pause();
        } else {
            self.wait();
        }
    }

    fn come_back(&mut self, from: POINT, at: POINT) {
        let mut now = POINT::default();
        let known = unsafe { GetCursorPos(&mut now) }.is_ok();
        if !known || now != at || self.schedule.is_foreign(last_input()) {
            // The user took over. The pointer belongs to them again.
            return self.wait();
        }
        let safe = self.pad.is_some_and(|pad| unsafe {
            IsWindowVisible(pad).as_bool() && WindowFromPoint(at) == pad && is_calm()
        });
        if safe {
            CAUGHT.set(false);
            // Windows never puts input of the user between the events of one call, so the click
            // cannot end up anywhere but at this position.
            let press = |flags| mouse(0, 0, flags);
            send(&[move_to(at), press(MOUSEEVENTF_LEFTDOWN), press(MOUSEEVENTF_LEFTUP), move_to(from)]);
        } else {
            send(&[move_to(from)]);
        }
        unsafe {
            // Absolute coordinates are rounded on large desktops.
            if GetCursorPos(&mut now).is_ok() && now != from {
                let _ = SetCursorPos(from.x, from.y);
            }
        }
        self.schedule.acted(unsafe { GetTickCount() });
        if safe {
            self.phase = Phase::Clicked;
            self.pause();
        } else {
            self.wait();
        }
    }

    fn show_pad(&mut self, at: POINT) {
        if self.pad.is_none() {
            self.pad = create_pad();
        }
        if let Some(pad) = self.pad {
            let (x, y) = (at.x - PAD / 2, at.y - PAD / 2);
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = unsafe { SetWindowPos(pad, Some(HWND_TOPMOST), x, y, PAD, PAD, flags) };
        }
    }

    fn hide_pad(&self) {
        if let Some(pad) = self.pad {
            let _ = unsafe { ShowWindow(pad, SW_HIDE) };
        }
    }
}

/// Whether nothing is going on that input could disturb: no game, video or presentation, no open
/// menu, no window or file being dragged and no key or button held down.
fn is_calm() -> bool {
    let foreground = Foreground::detect();
    if foreground.game || foreground.fullscreen {
        return false;
    }
    unsafe {
        if pointer_confined() {
            return false;
        }
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let busy = GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE | GUI_INMOVESIZE;
        // A window that captured the mouse receives clicks from everywhere.
        if GetGUIThreadInfo(0, &mut info).is_err()
            || info.flags.0 & busy.0 != 0
            || !info.hwndCapture.is_invalid()
        {
            return false;
        }
        // Other keys repeat while they are held, which already counts as a present user.
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2, VK_SHIFT, VK_CONTROL, VK_MENU]
            .into_iter()
            .chain([VK_LWIN, VK_RWIN])
            .all(|key| GetAsyncKeyState(key.0 as i32) >= 0)
    }
}

fn last_input() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

/// A position close by on the same display.
fn beside(from: POINT) -> POINT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(from, MONITOR_DEFAULTTONEAREST), &mut info) };
    let area = info.rcMonitor;
    let step = |v: i32, end: i32| if v + STEP + PAD < end { v + STEP } else { v - STEP };
    POINT { x: step(from.x, area.right), y: step(from.y, area.bottom) }
}

fn mouse(dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    let mi = MOUSEINPUT { dx, dy, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
}

fn move_to(at: POINT) -> INPUT {
    let screen = crate::environment::virtual_screen();
    // The middle of the pixel, in 65536 steps across all displays.
    let scaled = |v: i32, start: i32, end: i32| {
        (((v - start) as i64 * 65536 + 32768) / (end - start).max(1) as i64) as i32
    };
    mouse(
        scaled(at.x, screen.left, screen.right),
        scaled(at.y, screen.top, screen.bottom),
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )
}

fn send(input: &[INPUT]) {
    unsafe { SendInput(input, size_of::<INPUT>() as i32) };
}

/// The window that catches the click. It is practically invisible, but unlike a fully transparent
/// one it still receives the mouse, and it never becomes active.
fn create_pad() -> Option<HWND> {
    unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match message {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            // Swapped buttons turn the left one into the right one.
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => CAUGHT.set(true),
            WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU => {}
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: cursors::instance(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("Glint.Pad"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Glint pad"),
            WS_POPUP,
            0,
            0,
            PAD,
            PAD,
            None,
            None,
            Some(class.hInstance),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), 1, LWA_ALPHA);
        Some(window)
    }
}
