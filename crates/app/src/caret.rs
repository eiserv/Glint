//! Finds the text caret of the active application.
//!
//! Windows announces caret movement through accessibility events that arrive in this process. That
//! needs no code inside of other programs. Applications that draw their own caret without telling
//! Windows can be asked through UI Automation, which is optional because it costs them time.

use crate::shared::{CaretEvent, Shared};
use glint_core::caret::Rect;
use glint_platform::from_wide;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Lookups per second while the user is active, for applications without events.
const POLL_ACTIVE: u32 = 33;
const POLL_REST: u32 = 250;

pub struct CaretThread {
    id: u32,
    handle: std::thread::JoinHandle<()>,
}

impl CaretThread {
    pub fn stop(self) {
        let _ = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        // A hanging application can block a lookup. The process ends anyway, so waiting is bounded.
        for _ in 0..50 {
            if self.handle.is_finished() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

struct Watcher {
    shared: Arc<Shared>,
    window: HWND,
    process: u32,
    hooks: Vec<HWINEVENTHOOK>,
    /// The next position belongs to another text field and must not be animated.
    jump: bool,
    frame: RECT,
    /// The last position. Applications announce it again whenever the caret blinks.
    last: Option<Rect>,
    /// The application announced its caret, so asking it is unnecessary.
    announced: bool,
    automation: Option<IUIAutomation>,
    /// When the background behind the caret was last looked at.
    looked: Option<Instant>,
}

thread_local! {
    static WATCHER: RefCell<Option<Watcher>> = const { RefCell::new(None) };
}

pub fn spawn(shared: Arc<Shared>) -> CaretThread {
    let (send, receive) = std::sync::mpsc::channel();
    let handle = std::thread::Builder::new()
        .name("caret".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            let _ = send.send(unsafe { GetCurrentThreadId() });
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                run(shared);
                CoUninitialize();
            }
        })
        .expect("thread starts");
    CaretThread { id: receive.recv().unwrap_or(0), handle }
}

unsafe fn run(shared: Arc<Shared>) {
    WATCHER.set(Some(Watcher {
        shared: shared.clone(),
        window: HWND::default(),
        process: 0,
        hooks: Vec::new(),
        jump: true,
        frame: RECT::default(),
        last: None,
        announced: false,
        automation: None,
        looked: None,
    }));
    let foreground = hook(EVENT_SYSTEM_FOREGROUND, 0);
    let mut version = 0;
    let mut last_input = Instant::now();
    let mut last_tick = 0;
    let mut pointer = POINT::default();
    let mut moving = false;
    let mut message = MSG::default();
    loop {
        let state = shared.state();
        // Games draw their carets themselves. Listening to them only costs time, theirs as well.
        let enabled = state.profile.caret.enabled && !state.paused && !state.game;
        if version != shared.version() {
            version = shared.version();
            with(|w| w.attach(enabled));
        }
        let polls =
            enabled && state.profile.caret.extended_support && with(|w| !w.announced).unwrap_or(false);
        let mut timeout = INFINITE;
        if polls {
            let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            let _ = GetLastInputInfo(&mut info);
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // A moving mouse does not move the caret. Once it rests, a click may have done so.
            let was_moving = std::mem::replace(&mut moving, at != pointer);
            pointer = at;
            if !moving && (was_moving || info.dwTime != last_tick) {
                last_input = Instant::now();
            }
            last_tick = info.dwTime;
            let active =
                last_input.elapsed().as_millis() < 700 && GetTickCount().wrapping_sub(info.dwTime) < 1500;
            if active {
                with(Watcher::ask);
            }
            timeout = if active { POLL_ACTIVE } else { POLL_REST };
        }
        let changed = [shared.changed_event()];
        MsgWaitForMultipleObjectsEx(Some(&changed), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                with(|w| w.attach(false));
                let _ = UnhookWinEvent(foreground);
                WATCHER.set(None);
                return;
            }
            DispatchMessageW(&message);
        }
    }
}

fn with<R>(f: impl FnOnce(&mut Watcher) -> R) -> Option<R> {
    // COM calls can deliver further events, which are dropped while one is being handled.
    WATCHER.with(|cell| cell.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f)))
}

unsafe fn hook(event: u32, process: u32) -> HWINEVENTHOOK {
    SetWinEventHook(
        event,
        event,
        None,
        Some(on_event),
        process,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    )
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    with(|w| match event {
        EVENT_SYSTEM_FOREGROUND => {
            let enabled = !w.hooks.is_empty();
            w.window = HWND::default();
            w.attach(enabled);
        }
        EVENT_OBJECT_FOCUS => w.jump = true,
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_SHOW if object == OBJID_CARET.0 => {
            if let Some(rect) = accessible_caret(window).or_else(classic_caret) {
                w.announced = true;
                w.report(rect);
            }
        }
        _ => {}
    });
}

impl Watcher {
    /// Listens to the process of the foreground window only, which filters out nearly all events.
    fn attach(&mut self, enabled: bool) {
        unsafe {
            let window = if enabled { GetForegroundWindow() } else { HWND::default() };
            if window == self.window && enabled != self.hooks.is_empty() {
                return;
            }
            let process = if enabled { content_process(window) } else { 0 };
            if process != self.process || !enabled {
                for hook in self.hooks.drain(..) {
                    let _ = UnhookWinEvent(hook);
                }
                if process != 0 {
                    let events = [EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_FOCUS];
                    self.hooks = events.map(|e| hook(e, process)).into();
                }
            }
            self.process = process;
            self.window = window;
            self.jump = true;
            self.announced = false;
            self.shared.push_caret(CaretEvent::Lost);
        }
    }

    fn report(&mut self, rect: Rect) {
        // A moving window carries its caret along, which is not a movement within the text.
        let mut frame = RECT::default();
        let _ = unsafe { GetWindowRect(self.window, &mut frame) };
        let moved = std::mem::replace(&mut self.frame, frame) != frame;
        let jump = std::mem::take(&mut self.jump);
        if self.last.replace(rect) == Some(rect) && !jump && !moved {
            return;
        }
        if jump || self.looked.is_none_or(|t| t.elapsed().as_millis() > 1500) {
            self.looked = Some(Instant::now());
            if let Some(dark) = is_dark_around(rect) {
                self.shared.push_caret(CaretEvent::Background(dark));
            }
        }
        self.shared.push_caret(if jump || moved { CaretEvent::Snap(rect) } else { CaretEvent::Move(rect) });
    }

    /// Looks up the caret through UI Automation.
    fn ask(&mut self) {
        unsafe {
            if self.automation.is_none() {
                self.automation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok();
                if let Some(a) = self.automation.as_ref().and_then(|a| a.cast::<IUIAutomation2>().ok()) {
                    // An application that does not answer quickly is not worth waiting for.
                    let _ = a.SetConnectionTimeout(200);
                    let _ = a.SetTransactionTimeout(200);
                }
            }
            let rect = self.automation.as_ref().and_then(|a| automation_caret(a).ok().flatten());
            if let Some(rect) = rect.or_else(classic_caret) {
                self.report(rect);
            }
        }
    }
}

/// Looks at a few pixels next to the caret to find out whether the text field is dark. The pixels
/// are reduced to this one answer right away and never stored.
fn is_dark_around(rect: Rect) -> Option<bool> {
    const SIZE: i32 = 12;
    let mut pixels = [0u32; (SIZE * SIZE) as usize];
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, SIZE, SIZE);
        let old = SelectObject(dc, bitmap.into());
        let (x, y) = (rect.x as i32 - SIZE / 2, (rect.y + rect.h / 2.0) as i32 - SIZE / 2);
        let copied = BitBlt(dc, 0, 0, SIZE, SIZE, Some(screen), x, y, SRCCOPY);
        SelectObject(dc, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: SIZE,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let target = Some(pixels.as_mut_ptr() as *mut _);
        let lines = GetDIBits(dc, bitmap, 0, SIZE as u32, target, &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        if copied.is_err() || lines == 0 {
            return None;
        }
    }
    let mut light = pixels.map(|p| (p >> 16 & 0xFF) * 54 + (p >> 8 & 0xFF) * 183 + (p & 0xFF) * 19);
    // Letters cover less than half of the area, so the median is the background.
    light.sort_unstable();
    Some(light[light.len() / 2] / 256 < 120)
}

/// The process that owns the content. Store applications live inside of a frame of another process.
unsafe fn content_process(window: HWND) -> u32 {
    let mut class = [0u16; 64];
    GetClassNameW(window, &mut class);
    let mut content = window;
    if from_wide(&class) == "ApplicationFrameWindow" {
        content = FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None).unwrap_or(window);
    }
    let mut process = 0;
    GetWindowThreadProcessId(content, Some(&mut process));
    process
}

fn plausible(rect: Rect) -> Option<Rect> {
    let sane =
        (4.0..400.0).contains(&rect.h) && (0.0..200.0).contains(&rect.w) && (rect.x, rect.y) != (0.0, 0.0);
    // Block carets keep their width, hairlines get enough substance to leave a visible smear.
    sane.then(|| Rect { w: rect.w.max(2.0), ..rect })
}

unsafe fn accessible_caret(window: HWND) -> Option<Rect> {
    let mut object = None;
    AccessibleObjectFromWindow(
        window,
        OBJID_CARET.0 as u32,
        &IAccessible::IID,
        &mut object as *mut _ as *mut _,
    )
    .ok()?;
    let object: IAccessible = object?;
    // Chromium announces its caret with a child id, yet the object it returns is the caret itself.
    let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
    object.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(CHILDID_SELF as i32)).ok()?;
    plausible(Rect { x: x as f32, y: y as f32, w: w as f32, h: h as f32 })
}

fn classic_caret() -> Option<Rect> {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        GetGUIThreadInfo(0, &mut info).ok()?;
        if info.hwndCaret.is_invalid() {
            return None;
        }
        let r = info.rcCaret;
        let mut at = POINT { x: r.left, y: r.top };
        let _ = ClientToScreen(info.hwndCaret, &mut at);
        plausible(Rect {
            x: at.x as f32,
            y: at.y as f32,
            w: (r.right - r.left) as f32,
            h: (r.bottom - r.top) as f32,
        })
    }
}

unsafe fn automation_caret(automation: &IUIAutomation) -> Result<Option<Rect>> {
    let element = automation.GetFocusedElement()?;
    let pattern: IUIAutomationTextPattern2 = element.GetCurrentPatternAs(UIA_TextPattern2Id)?;
    let mut active = Default::default();
    let range = pattern.GetCaretRange(&mut active)?;
    if !active.as_bool() {
        return Ok(None);
    }
    if let Some(rect) = first_rectangle(&range)? {
        return Ok(plausible(Rect { w: rect.w.min(2.0), ..rect }));
    }
    // An empty range often has no rectangle, the character next to it does.
    range.ExpandToEnclosingUnit(TextUnit_Character)?;
    Ok(first_rectangle(&range)?.and_then(|r| plausible(Rect { w: 1.5, ..r })))
}

unsafe fn first_rectangle(range: &IUIAutomationTextRange) -> Result<Option<Rect>> {
    let array = range.GetBoundingRectangles()?;
    if array.is_null() {
        return Ok(None);
    }
    let mut rect = None;
    if SafeArrayGetUBound(array, 1).is_ok_and(|last| last >= 3) {
        let mut data = std::ptr::null_mut();
        if SafeArrayAccessData(array, &mut data).is_ok() {
            let v = std::slice::from_raw_parts(data as *const f64, 4);
            rect = Some(Rect { x: v[0] as f32, y: v[1] as f32, w: v[2] as f32, h: v[3] as f32 });
            let _ = SafeArrayUnaccessData(array);
        }
    }
    let _ = SafeArrayDestroy(array);
    Ok(rect)
}
