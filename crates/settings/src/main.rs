#![windows_subsystem = "windows"]
//! The settings window. It is a separate program, so none of its memory is in use while it is
//! closed and a problem in it can never affect the pointer.

mod dialogs;
mod gfx;
mod library;
mod pages;
mod preview;
mod theme;
mod ui;

use gfx::Gfx;
use glint_core::designs::app_icon;
use glint_platform::store::Store;
use glint_platform::{autostart, cursors, ipc};
use library::Library;
use pages::{App, Page};
use preview::Preview;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use theme::{Color, Theme};
use ui::Ui;
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

enum Event {
    Move(i32, i32),
    Leave,
    Down,
    Up,
    Wheel(f32),
    Key(VIRTUAL_KEY),
    Char(char),
    Paste,
    Theme,
    Reload,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static HAND: Cell<bool> = const { Cell::new(false) };
    static RECORDING: Cell<bool> = const { Cell::new(false) };
}

fn main() {
    if let Err(error) = run() {
        dialogs::error(HWND::default(), "Glint Settings could not start", &error.to_string());
    }
}

fn run() -> Result<()> {
    unsafe {
        if let Ok(existing) = FindWindowW(ipc::SETTINGS_CLASS, None) {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: cursors::instance(),
            hIcon: cursors::icon_from_image(&app_icon(32, false)).unwrap_or_default(),
            lpszClassName: ipc::SETTINGS_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            class.lpszClassName,
            w!("Glint"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            720,
            None,
            None,
            Some(class.hInstance),
            None,
        )?;
        let dpi = GetDpiForWindow(window);
        let scale = dpi as f32 / 96.0;
        let pixels = |v: f32| (v * scale) as i32;
        let _ = SetWindowPos(window, None, 0, 0, pixels(1040.0), pixels(760.0), SWP_NOMOVE | SWP_NOZORDER);

        let theme = Theme::current();
        let ui = Ui::new(Gfx::new(window, scale)?, theme);
        let preview = Preview::new(&ui.gfx)?;
        let store = Store::default();
        let app = App {
            ui,
            window,
            config: store.load(),
            library: Library::new(&store),
            store,
            preview,
            page: start_page(),
            changed: None,
            status: ipc::status(),
            autostart: autostart::is_enabled(),
            expanded: None,
            name: None,
            apps: dialogs::running_apps(),
            setup: pages::setup_path(),
        };
        APP.set(Some(app));
        style_frame(window, &theme);
        resized(window);
        let _ = ShowWindow(window, SW_SHOW);
        main_loop(window)
    }
}

/// `glint-settings <page>` opens a page directly.
fn start_page() -> Page {
    let wanted = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    Page::ALL.iter().find(|p| format!("{:?}", p.0).to_lowercase() == wanted).map_or(Page::Motion, |p| p.0)
}

fn main_loop(window: HWND) -> Result<()> {
    let mut message = MSG::default();
    let mut polled = 0.0;
    loop {
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let visible = unsafe { !IsIconic(window).as_bool() };
        let foreground = unsafe { GetForegroundWindow() } == window;
        let busy = with(|app| -> Result<bool> {
            let mut drawn = false;
            // Each press and release gets its own frame, otherwise quick clicks would be lost.
            while let Some(event) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
                if handle(app, event) {
                    draw(app)?;
                    drawn = true;
                }
            }
            let now = app.ui.now();
            if app.changed.is_some_and(|t| now - t > 0.12) && !app.ui.input.down {
                app.save();
            }
            if foreground && now - polled > 1.0 {
                polled = now;
                let status = ipc::status();
                app.ui.animate |= status != app.status;
                app.status = status;
            }
            // The preview only runs while someone can be looking at it.
            let animate = visible && (app.ui.animate || app.has_preview() && foreground);
            if animate && !drawn {
                draw(app)?;
            }
            Ok(animate || app.changed.is_some())
        });
        match busy {
            Some(Ok(true)) => {}
            Some(Err(error)) => return Err(error),
            _ => unsafe {
                MsgWaitForMultipleObjectsEx(None, 1000, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            },
        }
    }
}

/// Skipped while a native dialog runs its own message loop inside of a frame.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(f)))
}

/// Applies an event and returns whether a frame has to follow at once.
fn handle(app: &mut App, event: Event) -> bool {
    let input = &mut app.ui.input;
    match event {
        Event::Move(x, y) => {
            input.mouse = (x as f32 / app.ui.gfx.scale, y as f32 / app.ui.gfx.scale);
            app.ui.animate = true;
            return false;
        }
        Event::Leave => {
            if !input.down {
                input.mouse = (-1.0, -1.0);
            }
            app.ui.animate = true;
            return false;
        }
        Event::Down => (input.down, input.pressed) = (true, true),
        Event::Up => (input.down, input.released) = (false, true),
        Event::Wheel(delta) => input.wheel += delta,
        Event::Key(key) => {
            input.keys.push(key);
            input.shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        }
        Event::Char(c) => input.text.push(c),
        Event::Paste => input.text.push_str(&dialogs::clipboard_text(app.window).unwrap_or_default()),
        Event::Theme => {
            app.ui.theme = Theme::current();
            app.library.forget_images();
            style_frame(app.window, &app.ui.theme);
        }
        Event::Reload => {
            // The tray menu switched the profile. Unsaved changes of this window win.
            if app.changed.is_none() {
                app.config = app.store.load();
            }
        }
    }
    true
}

fn draw(app: &mut App) -> Result<()> {
    app.frame()?;
    RECORDING.set(app.ui.is_recording());
    if HAND.replace(app.ui.hand) != app.ui.hand {
        set_cursor();
    }
    Ok(())
}

fn set_cursor() {
    unsafe {
        let shape = if HAND.get() { IDC_HAND } else { IDC_ARROW };
        SetCursor(LoadCursorW(None, shape).ok());
    }
}

/// Gives the title bar the color of the content.
fn style_frame(window: HWND, theme: &Theme) {
    let reference = |c: Color| {
        COLORREF((c.r * 255.0) as u32 | ((c.g * 255.0) as u32) << 8 | ((c.b * 255.0) as u32) << 16)
    };
    let (dark, caption) = (BOOL::from(theme.dark), reference(theme.background));
    unsafe {
        let _ =
            DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
        // Ignored before Windows 11, where the title bar keeps its default color.
        let _ = DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, &caption as *const _ as *const _, 4);
    }
}
use windows::core::BOOL;

fn resized(window: HWND) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };
    if client.right == 0 || client.bottom == 0 {
        return;
    }
    with(|app| {
        let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
        if scale != app.ui.gfx.scale {
            app.library.forget_images();
        }
        app.ui.size = (client.right as f32 / scale, client.bottom as f32 / scale);
        let _ = app.ui.gfx.resize(scale);
        // Sizing runs a message loop inside of Windows, so the frame has to be drawn right here.
        let _ = draw(app);
    });
}

fn push(event: Event) {
    EVENTS.with_borrow_mut(|events| events.push_back(event));
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let point = || ((l.0 & 0xFFFF) as i16 as i32, (l.0 >> 16 & 0xFFFF) as i16 as i32);
    match message {
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            let (x, y) = point();
            push(Event::Move(x, y));
        }
        0x02A3 => push(Event::Leave), // WM_MOUSELEAVE
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(window);
            let (x, y) = point();
            push(Event::Move(x, y));
            push(Event::Down);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            push(Event::Up);
        }
        WM_MOUSEWHEEL => push(Event::Wheel((w.0 >> 16) as i16 as f32 / 120.0)),
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(w.0 as u16);
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            push(if key == VK_V && ctrl && !RECORDING.get() { Event::Paste } else { Event::Key(key) });
        }
        // Shortcuts with Alt arrive here. Everything else, such as Alt+F4, stays with Windows.
        WM_SYSKEYDOWN if RECORDING.get() => push(Event::Key(VIRTUAL_KEY(w.0 as u16))),
        WM_CHAR => {
            if let Some(c) = char::from_u32(w.0 as u32).filter(|c| !c.is_control()) {
                push(Event::Char(c));
            }
        }
        WM_SETCURSOR if l.0 & 0xFFFF == HTCLIENT as isize => {
            set_cursor();
            return LRESULT(1);
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => push(Event::Theme),
        ipc::RELOAD => push(Event::Reload),
        WM_SIZE => resized(window),
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let _ = SetWindowPos(
                window,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            resized(window);
        }
        WM_GETMINMAXINFO => {
            let scale = GetDpiForWindow(window).max(96) as f32 / 96.0;
            let info = &mut *(l.0 as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: (760.0 * scale) as i32, y: (560.0 * scale) as i32 };
        }
        WM_PAINT => {
            let _ = ValidateRect(Some(window), None);
            with(|app| app.ui.animate = true);
        }
        WM_DESTROY => {
            with(App::save);
            // Graphics objects have to go before the window and the runtime do.
            APP.with(|app| drop(app.try_borrow_mut().map(|mut app| app.take())));
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(window, message, w, l),
    }
    LRESULT(0)
}
