//! The main thread: a hidden window that owns the tray icon, the shortcut and all decisions about
//! which profile applies and whether effects are paused.

use crate::environment::{should_save_power, Foreground};
use crate::shared::{Shared, State};
use crate::tray::{self, Command, Tray};
use crate::{caret, pointer};
use glint_core::config::{AppAction, Config, Hotkey, Profile, Rgb};
use glint_platform::cursors::{self, SystemCursors};
use glint_platform::store::Store;
use glint_platform::{ipc, theme};
use std::cell::RefCell;
use std::sync::Arc;
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemServices::GUID_POWER_SAVING_STATUS;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{NINF_KEY, NIN_SELECT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Asks for a new look at the foreground window.
pub const CHECK: u32 = WM_APP + 101;
/// The pointer entered a display with the DPI in `wParam`.
pub const DISPLAY_DPI: u32 = WM_APP + 102;

/// The shake effect is over and a Windows cursor has to be loaded again.
pub const RESET_CURSORS: u32 = WM_APP + 103;

const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const HOTKEY_ID: i32 = 1;
const RECHECK_TIMER: usize = 1;
const RELOAD_TIMER: usize = 2;

/// Everything that decides how the replaced cursors look.
#[derive(Clone, PartialEq)]
struct Applied {
    sources: Vec<String>,
    size: u32,
    accent: Rgb,
}

struct Engine {
    window: HWND,
    store: Store,
    config: Config,
    shared: Arc<Shared>,
    cursors: SystemCursors,
    applied: Option<Applied>,
    generation: u64,
    dpi: u32,
    foreground: Foreground,
    paused_by_user: bool,
    hotkey: Option<Hotkey>,
    tray: Tray,
    taskbar_created: u32,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

pub fn run(background: bool) -> Result<()> {
    let store = Store::default();
    let first_run = !store.root().join("config.json").exists();
    let config = store.load();
    if first_run {
        let _ = store.save(&config);
    }
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: cursors::instance(),
            lpszClassName: ipc::ENGINE_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        // A regular hidden window, because message-only windows miss broadcasts such as theme changes.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Glint"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(class.hInstance),
            None,
        )?;
        let state = State {
            profile: config.active().clone(),
            general: config.general.clone(),
            accent: theme::accent(),
            paused: true,
            economical: false,
            elevated: false,
            cursors: 0,
        };
        let shared = Shared::new(state)?;
        let engine = Engine {
            window,
            store,
            config,
            shared: shared.clone(),
            cursors: SystemCursors::default(),
            applied: None,
            generation: 0,
            dpi: windows::Win32::UI::HiDpi::GetDpiForSystem(),
            foreground: Foreground::detect(),
            paused_by_user: false,
            hotkey: None,
            tray: Tray::new(window),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        ENGINE.set(Some(engine));
        with(|e| {
            e.tray.show(false);
            e.update();
        });

        let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
        let power = RegisterPowerSettingNotification(
            HANDLE(window.0),
            &GUID_POWER_SAVING_STATUS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        let pointer = pointer::spawn(shared.clone(), window.0 as isize);
        let caret = caret::spawn(shared.clone());
        if first_run && !background {
            open_settings();
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        shared.quit();
        caret.stop();
        let _ = pointer.join();
        // The drawing thread may have changed a cursor after the first restoration.
        cursors::restore();
        let _ = UnhookWinEvent(hook);
        if let Ok(power) = power {
            let _ = UnregisterPowerSettingNotification(power);
        }
    }
    Ok(())
}

/// Runs code with the engine. Calls that arrive while it is already in use, which only happens
/// inside of nested message loops, are skipped.
fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|cell| cell.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}

/// Turns the result of a match arm into nothing.
fn ignore<T>(_: T) {}

impl Engine {
    /// Recomputes everything that depends on settings and surroundings.
    fn update(&mut self) {
        self.foreground = Foreground::detect();
        let rule = self.config.rule_for(&self.foreground.exe).cloned();
        let profile = match &rule {
            Some(AppAction::Profile(name)) => self.config.profile(name),
            _ => None,
        }
        .unwrap_or_else(|| self.config.active())
        .clone();
        let general = self.config.general.clone();
        let automatic = rule == Some(AppAction::Pause)
            || self.foreground.should_pause(&general)
            || general.respect_reduced_motion && !theme::animations_enabled();
        let accent = theme::accent();
        self.apply_cursors(&profile, accent);
        self.register_hotkey(general.hotkey);
        self.shared.publish(State {
            profile,
            accent,
            paused: self.paused_by_user || automatic,
            economical: should_save_power(general.power_saving),
            elevated: self.foreground.elevated,
            cursors: self.generation,
            general,
        });
        unsafe {
            // Leaving full screen does not always change the foreground window.
            if self.foreground.should_pause(&self.config.general) {
                SetTimer(Some(self.window), RECHECK_TIMER, 2000, None);
            } else {
                let _ = KillTimer(Some(self.window), RECHECK_TIMER);
            }
        }
    }

    fn apply_cursors(&mut self, profile: &Profile, accent: Rgb) {
        let size = (cursors::base_size() as f32 * profile.size * self.dpi as f32 / 96.0).round() as u32;
        let sources = glint_core::CursorRole::ALL.iter().map(|r| profile.source_for(*r).to_owned()).collect();
        let wanted = Applied { sources, size: size.clamp(16, 256), accent };
        if self.applied.as_ref() != Some(&wanted) {
            self.cursors.apply(profile, &self.store, wanted.size, accent);
            self.applied = Some(wanted);
            self.generation += 1;
        }
    }

    fn register_hotkey(&mut self, hotkey: Option<Hotkey>) {
        if self.hotkey == hotkey {
            return;
        }
        unsafe {
            if self.hotkey.is_some() {
                let _ = UnregisterHotKey(Some(self.window), HOTKEY_ID);
            }
            if let Some(h) = hotkey {
                // Another program may already own the combination. The tray menu still works.
                let _ = RegisterHotKey(
                    Some(self.window),
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(h.modifiers) | MOD_NOREPEAT,
                    h.key,
                );
            }
        }
        self.hotkey = hotkey;
    }

    fn toggle_pause(&mut self) {
        self.paused_by_user = !self.paused_by_user;
        self.tray.show(self.paused_by_user);
        self.update();
    }

    /// Reads the configuration again. `force` also replaces cursors that did not change.
    fn reload(&mut self, force: bool) {
        self.config = self.store.load();
        if force {
            self.applied = None;
        }
        self.update();
    }

    fn select_profile(&mut self, index: usize) {
        if let Some(profile) = self.config.profiles.get(index) {
            self.config.active_profile = profile.name.clone();
            let _ = self.store.save(&self.config);
            self.update();
            unsafe {
                // An open settings window shows the active profile as well.
                if let Ok(settings) = FindWindowW(ipc::SETTINGS_CLASS, None) {
                    let _ = PostMessageW(Some(settings), ipc::RELOAD, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    fn shut_down(&mut self) {
        self.cursors.restore();
        self.tray.remove();
    }
}

pub fn open_settings() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe.with_file_name("glint-settings.exe")).spawn();
    }
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    with(Engine::update);
}

fn show_menu() {
    // The menu runs its own message loop, so the engine must not be borrowed meanwhile.
    let Some((config, paused, window)) = with(|e| (e.config.clone(), e.paused_by_user, e.window)) else {
        return;
    };
    let menu = std::mem::ManuallyDrop::new(Tray::new(window));
    match menu.menu(&config, paused) {
        Some(Command::Settings) => open_settings(),
        Some(Command::Pause) => ignore(with(Engine::toggle_pause)),
        Some(Command::Profile(i)) => ignore(with(|e| e.select_profile(i))),
        Some(Command::Exit) => ignore(unsafe { DestroyWindow(window) }),
        None => {}
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        tray::MESSAGE => match (l.0 & 0xFFFF) as u32 {
            // With version 4, NIN_SELECT covers the mouse and NIN_KEYSELECT the keyboard.
            NIN_SELECT | NIN_KEYSELECT => open_settings(),
            WM_CONTEXTMENU => show_menu(),
            _ => {}
        },
        ipc::RELOAD => ignore(with(|e| e.reload(w.0 == 1))),
        ipc::TOGGLE_PAUSE => ignore(with(Engine::toggle_pause)),
        ipc::QUERY_STATUS => {
            let paused = with(|e| e.paused_by_user).unwrap_or(false);
            return LRESULT(ipc::STATUS_RUNNING | if paused { ipc::STATUS_PAUSED } else { 0 });
        }
        ipc::QUIT | WM_CLOSE => ignore(DestroyWindow(window)),
        WM_HOTKEY => ignore(with(Engine::toggle_pause)),
        CHECK => ignore(with(|e| {
            if Foreground::detect() != e.foreground {
                e.update();
            }
        })),
        DISPLAY_DPI => ignore(with(|e| {
            if e.dpi != w.0 as u32 {
                e.dpi = w.0 as u32;
                e.update();
            }
        })),
        RESET_CURSORS => ignore(with(|e| {
            cursors::restore();
            e.applied = None;
            e.update();
        })),
        WM_TIMER if w.0 == RECHECK_TIMER => ignore(with(Engine::update)),
        WM_TIMER if w.0 == RELOAD_TIMER => {
            let _ = KillTimer(Some(window), RELOAD_TIMER);
            ignore(with(|e| e.reload(true)));
        }
        // Windows loads its own cursors in these situations. It sends several messages in a row,
        // the timer waits for the last one.
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
            SetTimer(Some(window), RELOAD_TIMER, 400, None);
        }
        WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_UNLOCK => {
            SetTimer(Some(window), RELOAD_TIMER, 400, None);
        }
        WM_POWERBROADCAST => {
            ignore(with(Engine::update));
            return LRESULT(1);
        }
        WM_ENDSESSION if w.0 != 0 => {
            ignore(with(Engine::shut_down));
            std::process::exit(0);
        }
        WM_DESTROY => {
            ignore(with(Engine::shut_down));
            PostQuitMessage(0);
        }
        _ => {
            if with(|e| message == e.taskbar_created).unwrap_or(false) {
                // Explorer restarted and lost all icons.
                ignore(with(|e| e.tray.show(e.paused_by_user)));
            }
            return DefWindowProcW(window, message, w, l);
        }
    }
    LRESULT(0)
}
