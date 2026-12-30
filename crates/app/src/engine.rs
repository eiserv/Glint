//! The main thread: a hidden window that owns the tray icon, the shortcut and all decisions about
//! which profile applies and whether effects are paused.

use crate::awake::KeepAwake;
use crate::environment::{is_elevated, should_save_power, Foreground};
use crate::shared::{Shared, State};
use crate::tray::{self, Command, Tray};
use crate::{caret, pointer};
use glint_core::config::{AppAction, Config, Hotkey, PowerSaving, Profile, Rgb};
use glint_platform::cursors::{self, SystemCursors};
use glint_platform::store::Store;
use glint_platform::{ipc, theme};
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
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
/// Time between two searches for an update.
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Leaves the sign-in to more important programs and gives the network time to connect.
const UPDATE_DELAY: Duration = Duration::from_secs(5 * 60);

const HOTKEYS: usize = 2;
const PAUSE_HOTKEY: usize = 0;
const FIND_HOTKEY: usize = 1;
const RECHECK_TIMER: usize = 1;
const RELOAD_TIMER: usize = 2;
const AWAKE_TIMER: usize = 3;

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
    /// The game hid its pointer when it was looked at last.
    pointer_lost: bool,
    elevated: bool,
    paused_by_user: bool,
    hotkeys: [Option<Hotkey>; HOTKEYS],
    tray: Tray,
    awake: KeepAwake,
    /// The lock screen is shown.
    locked: bool,
    taskbar_created: u32,
    started: Instant,
    last_update_check: SystemTime,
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
            game: false,
            cursors: 0,
        };
        let shared = Shared::new(state)?;
        let last_update_check = store.last_update_check();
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
            pointer_lost: false,
            elevated: is_elevated(),
            paused_by_user: false,
            hotkeys: [None; HOTKEYS],
            tray: Tray::new(window),
            awake: KeepAwake::new(window, AWAKE_TIMER),
            locked: false,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            started: Instant::now(),
            last_update_check,
        };
        ENGINE.set(Some(engine));
        with(|e| {
            e.show_tray();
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
            || rule != Some(AppAction::Show) && general.pauses(self.foreground.screen)
            || general.respect_reduced_motion && !theme::animations_enabled();
        let battery_low = should_save_power(PowerSaving::BatterySaver);
        self.awake.update(&general.awake, !self.locked && !battery_low);
        let accent = theme::accent();
        self.apply_cursors(&profile, accent);
        self.register_hotkey(PAUSE_HOTKEY, general.hotkey);
        self.register_hotkey(FIND_HOTKEY, general.find_hotkey);
        self.shared.publish(State {
            profile,
            accent,
            paused: self.paused_by_user || automatic,
            economical: should_save_power(general.power_saving),
            elevated: self.foreground.elevated && !self.elevated,
            game: self.foreground.screen.game,
            cursors: self.generation,
            general,
        });
        if !self.paused_by_user && !automatic {
            self.search_update();
        }
        unsafe {
            // Leaving full screen does not always change the foreground window, and games show and
            // hide their pointer at any time.
            let screen = self.foreground.screen;
            if screen.game || self.config.general.pauses(screen) {
                SetTimer(Some(self.window), RECHECK_TIMER, 2000, None);
            } else {
                let _ = KillTimer(Some(self.window), RECHECK_TIMER);
            }
        }
    }

    /// Looks at the foreground window again. Without a change the other threads stay asleep.
    fn check(&mut self) {
        let now = Foreground::detect();
        // Many games hide the pointer while the camera turns. Only a longer absence pauses the effects.
        let lost = now.only_lost_pointer(&self.foreground);
        let just_lost = lost && !std::mem::replace(&mut self.pointer_lost, lost);
        self.pointer_lost = lost;
        if now != self.foreground && !just_lost {
            self.update();
        }
    }

    /// Starts the updater once a day. This runs along with changes of the foreground window, so it
    /// needs no timer that would wake up an idle computer.
    fn search_update(&mut self) {
        let now = SystemTime::now();
        // A clock that was set back must not block updates, so a date in the future counts as due.
        let due = now.duration_since(self.last_update_check).map_or(true, |age| age > UPDATE_INTERVAL);
        if !self.config.general.auto_update || !due || self.started.elapsed() < UPDATE_DELAY {
            return;
        }
        self.last_update_check = now;
        self.store.set_last_update_check(now);
        // The portable version has no installer next to it and stays as it is.
        let setup = std::env::current_exe().ok().map(|exe| exe.with_file_name("glint-setup.exe"));
        if let Some(setup) = setup.filter(|s| s.is_file()) {
            let _ = std::process::Command::new(setup).arg("--update").spawn();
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

    fn register_hotkey(&mut self, index: usize, hotkey: Option<Hotkey>) {
        if self.hotkeys[index] == hotkey {
            return;
        }
        unsafe {
            if self.hotkeys[index].is_some() {
                let _ = UnregisterHotKey(Some(self.window), index as i32);
            }
            if let Some(h) = hotkey {
                // Another program may already own the combination. The tray menu still works.
                let _ = RegisterHotKey(
                    Some(self.window),
                    index as i32,
                    HOT_KEY_MODIFIERS(h.modifiers) | MOD_NOREPEAT,
                    h.key,
                );
            }
        }
        self.hotkeys[index] = hotkey;
    }

    fn toggle_pause(&mut self) {
        self.paused_by_user = !self.paused_by_user;
        self.show_tray();
        self.update();
    }

    fn toggle_awake(&mut self) {
        self.config.general.awake.enabled ^= true;
        self.save_config();
    }

    fn show_tray(&mut self) {
        self.tray.show(self.paused_by_user, self.config.general.awake.enabled);
    }

    /// Applies and stores a change that was made in the tray menu.
    fn save_config(&mut self) {
        let _ = self.store.save(&self.config);
        self.show_tray();
        self.update();
        unsafe {
            // An open settings window shows the change as well.
            if let Ok(settings) = FindWindowW(ipc::SETTINGS_CLASS, None) {
                let _ = PostMessageW(Some(settings), ipc::RELOAD, WPARAM(0), LPARAM(0));
            }
        }
    }

    /// Reads the configuration again. `force` also replaces cursors that did not change.
    fn reload(&mut self, force: bool) {
        self.config = self.store.load();
        if force {
            self.applied = None;
        }
        self.show_tray();
        self.update();
    }

    fn select_profile(&mut self, index: usize) {
        if let Some(profile) = self.config.profiles.get(index) {
            self.config.active_profile = profile.name.clone();
            self.save_config();
        }
    }

    fn shut_down(&mut self) {
        self.awake.stop();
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
        Some(Command::Awake) => ignore(with(Engine::toggle_awake)),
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
        WM_HOTKEY if w.0 == FIND_HOTKEY => ignore(with(|e| e.shared.find_pointer())),
        WM_HOTKEY => ignore(with(Engine::toggle_pause)),
        CHECK => ignore(with(Engine::check)),
        WM_TIMER if w.0 == RECHECK_TIMER => ignore(with(Engine::check)),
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
        WM_TIMER if w.0 == AWAKE_TIMER => ignore(with(|e| e.awake.tick())),
        WM_TIMER if w.0 == RELOAD_TIMER => {
            let _ = KillTimer(Some(window), RELOAD_TIMER);
            ignore(with(|e| e.reload(true)));
        }
        // Windows loads its own cursors in these situations. It sends several messages in a row,
        // the timer waits for the last one.
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
            SetTimer(Some(window), RELOAD_TIMER, 400, None);
        }
        WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_LOCK => ignore(with(|e| {
            e.locked = true;
            e.update();
        })),
        WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_UNLOCK => {
            with(|e| e.locked = false);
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
                ignore(with(Engine::show_tray));
            }
            return DefWindowProcW(window, message, w, l);
        }
    }
    LRESULT(0)
}
