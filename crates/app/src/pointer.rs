//! The drawing thread: follows the pointer and renders every effect.
//!
//! Movement is noticed through raw input, which Windows delivers as a copy after the fact. There is
//! no hook, so nothing here can delay, change or swallow input. Without movement the thread sleeps.
//! While frames are drawn the position is read once per frame anyway, so the reports stop: a gaming
//! mouse sends up to 8000 of them per second, which used to cost more than the drawing itself.

use crate::engine;
use crate::environment::Display;
use crate::overlay::{create_window, LayerId, Overlay};
use crate::shared::{log, CaretEvent, Shared, State};
use glint_core::CursorRole;
use glint_platform::cursors::{self, RoleMap, Source};
use glint_platform::store::Store;
use glint_render::effects::{CaretEffect, Frame, PointerEffects};
use glint_render::Sprite;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{s, w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How long the overlay keeps its memory after the last frame.
const SLEEP_AFTER: Duration = Duration::from_secs(3);
/// How long the overlay keeps the GPU open. Opening it costs as much as minutes of its driver at rest.
const CLOSE_AFTER: Duration = Duration::from_secs(5 * 60);
/// How often pointer changes are looked up where Windows does not report them.
const POLL_ELEVATED: u32 = 40;
const POLL_HIDDEN: u32 = 250;
const ECONOMICAL_FPS: f64 = 60.0;

pub fn spawn(shared: Arc<Shared>, engine: isize) -> std::thread::JoinHandle<()> {
    let run = move || {
        let engine = HWND(engine as *mut _);
        let mut failures = 0;
        while !shared.is_quitting() {
            let started = Instant::now();
            let Err(error) = run(&shared, engine) else { return };
            // A driver update or a removed GPU invalidates the device. Everything is rebuilt, and
            // the native cursor keeps working in the meantime.
            log(&format!("drawing restarted: {error}"));
            failures = if started.elapsed() > Duration::from_secs(60) { 1 } else { failures + 1 };
            if failures > 5 {
                log("drawing is disabled after repeated failures");
                return;
            }
            std::thread::sleep(Duration::from_millis(400 * failures));
        }
    };
    std::thread::Builder::new()
        .name("pointer".into())
        .stack_size(512 * 1024)
        .spawn(run)
        .expect("thread starts")
}

fn run(shared: &Arc<Shared>, engine: HWND) -> Result<()> {
    let window = create_window()?;
    let result =
        Overlay::new(window).and_then(|overlay| Pointer::new(shared.clone(), engine, overlay)?.run());
    let _ = unsafe { DestroyWindow(window) };
    result
}

struct Pointer {
    shared: Arc<Shared>,
    engine: HWND,
    overlay: Overlay,
    state: Arc<State>,
    version: u64,
    clock: Clock,
    start: Instant,
    roles: RoleMap,

    listening: bool,
    /// Mouse input arrived since the last wait.
    reported: bool,
    display: Option<Display>,
    displays_changed: bool,
    position: POINT,
    visible: bool,
    cursor: isize,
    role: Option<CursorRole>,
    sprite: Option<Sprite>,
    /// The role and pixel size of a cursor enlarged by the shake effect.
    enlarged: Option<(CursorRole, u32)>,

    effects: PointerEffects,
    caret: CaretEffect,
    /// The caret sits on a dark background.
    on_dark: bool,
    last_frame: f64,
    last_check: f64,
}

impl Pointer {
    fn new(shared: Arc<Shared>, engine: HWND, overlay: Overlay) -> Result<Self> {
        let state = shared.state();
        overlay.exclude_from_capture(state.general.hide_from_capture);
        Ok(Self {
            // Different from the current version, so the first pass applies the state.
            version: 0,
            shared,
            engine,
            overlay,
            state,
            clock: Clock::new(),
            start: Instant::now(),
            roles: RoleMap::default(),
            listening: false,
            reported: false,
            display: None,
            displays_changed: false,
            position: POINT::default(),
            visible: false,
            cursor: 0,
            role: None,
            sprite: None,
            enlarged: None,
            effects: PointerEffects::default(),
            caret: CaretEffect::default(),
            on_dark: false,
            last_frame: 0.0,
            last_check: 0.0,
        })
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn run(&mut self) -> Result<()> {
        let mut idle_since: Option<Instant> = None;
        let mut asleep = true;
        loop {
            self.pump();
            if self.shared.is_quitting() {
                self.listen(false);
                self.overlay.set_shown(false);
                return self.overlay.sleep();
            }
            if std::mem::take(&mut self.displays_changed) && self.overlay.is_misplaced() {
                self.close();
            }
            self.update_state();
            if self.frame()? {
                idle_since = None;
                asleep = false;
                // Only click animations need every report, a short click fits between two frames.
                self.listen(self.state.profile.effects.click && self.visible);
                self.pace();
                continue;
            }
            // Nothing moves, so the thread blocks until something happens.
            let since = *idle_since.get_or_insert_with(Instant::now);
            let hidden = !self.visible;
            let wanted = !self.state.paused && self.wants_pointer();
            // Games hide the pointer and move the mouse all the time. After a report without a
            // visible pointer there is a break, so such input wakes the thread only now and then.
            let pause = hidden && (self.state.elevated || std::mem::take(&mut self.reported));
            if self.listen(wanted && !pause) && wanted && !pause {
                // The pointer may have moved between the last frame and the registration.
                continue;
            }
            if !asleep && (since.elapsed() >= SLEEP_AFTER || self.state.paused) {
                self.overlay.sleep()?;
                asleep = true;
            }
            if asleep && since.elapsed() >= CLOSE_AFTER {
                self.close();
            }
            let rest = if !asleep {
                SLEEP_AFTER.as_millis() as u32
            } else if self.overlay.is_open() {
                CLOSE_AFTER.saturating_sub(since.elapsed()).as_millis() as u32 + 1
            } else {
                INFINITE
            };
            let timeout = if !wanted {
                rest
            } else if pause || hidden && self.state.profile.effects.glow {
                // The glow belongs to a resting pointer as well, which nobody announces.
                POLL_HIDDEN
            } else if self.state.elevated {
                POLL_ELEVATED
            } else {
                rest
            };
            unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&[self.shared.wake_event()]),
                    timeout,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
            }
        }
    }

    /// Lets go of the GPU with everything that was created for it.
    fn close(&mut self) {
        self.sprite = None;
        self.cursor = 0;
        self.overlay.close();
    }

    /// Whether any enabled effect depends on the pointer at all.
    fn wants_pointer(&self) -> bool {
        let (p, e) = (&self.state.profile, &self.state.profile.effects);
        p.motion.enabled || e.click || e.shake || e.glow || e.sparks || self.effects.is_finding()
    }

    /// Registers for copies of mouse input, or stops them. Returns whether that was a change.
    fn listen(&mut self, enable: bool) -> bool {
        if self.listening == enable {
            return false;
        }
        let device = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if enable { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if enable { self.overlay.window } else { HWND::default() },
        };
        if unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok() {
            self.listening = enable;
        }
        self.listening == enable
    }

    fn pump(&mut self) {
        let mut message = MSG::default();
        unsafe {
            if self.listening {
                self.drain();
            }
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                match message.message {
                    WM_DISPLAYCHANGE | WM_DPICHANGED => {
                        self.display = None;
                        self.displays_changed = true;
                        self.overlay.fit_screen();
                    }
                    _ => {}
                }
                DispatchMessageW(&message);
            }
        }
    }

    /// Takes all waiting mouse input at once, which is much cheaper than a message for each report.
    /// Only button presses matter, the position always comes from Windows.
    unsafe fn drain(&mut self) {
        let mut buffer = [RAWINPUT::default(); 32];
        let mut pressed = 0;
        loop {
            let mut size = size_of_val(&buffer) as u32;
            let header = size_of::<RAWINPUTHEADER>() as u32;
            let count = GetRawInputBuffer(Some(buffer.as_mut_ptr()), &mut size, header);
            if count == 0 || count == u32::MAX {
                break;
            }
            self.reported = true;
            // Reports of a mouse all have the size of the structure. The registration covers nothing else.
            for raw in buffer.iter().take(count as usize) {
                if raw.header.dwType == RIM_TYPEMOUSE.0 {
                    let flags = raw.data.mouse.Anonymous.Anonymous.usButtonFlags as u32;
                    pressed += (flags & RI_MOUSE_LEFT_BUTTON_DOWN != 0) as u32
                        + (flags & RI_MOUSE_RIGHT_BUTTON_DOWN != 0) as u32
                        + (flags & RI_MOUSE_MIDDLE_BUTTON_DOWN != 0) as u32;
                }
            }
        }
        let mut at = POINT::default();
        let shown = self.state.profile.effects.click && self.visible;
        if pressed > 0 && shown && GetCursorPos(&mut at).is_ok() {
            for _ in 0..pressed {
                self.effects.click((at.x as f32, at.y as f32), self.now());
            }
        }
    }

    fn update_state(&mut self) {
        let version = self.shared.version();
        if version == self.version {
            return;
        }
        self.version = version;
        let old = std::mem::replace(&mut self.state, self.shared.state());
        if old.cursors != self.state.cursors {
            // The handles stay the same while their images change.
            self.cursor = 0;
        }
        if old.general.hide_from_capture != self.state.general.hide_from_capture {
            self.overlay.exclude_from_capture(self.state.general.hide_from_capture);
        }
        if self.state.paused {
            self.effects.reset();
            self.caret.reset();
        }
        // Without a topmost window in the way, Windows can present games directly.
        self.overlay.set_shown(!self.state.paused);
        self.overlay.raise();
    }

    /// Draws one frame and returns whether another one is needed.
    fn frame(&mut self) -> Result<bool> {
        let now = self.now();
        let dt = (now - self.last_frame).clamp(0.0005, 0.05) as f32;
        self.last_frame = now;
        if self.shared.take_find() && !self.state.paused {
            self.effects.find(now);
        }
        let caret = self.caret_frame(dt)?;
        if self.state.paused || !self.wants_pointer() {
            self.effects.reset();
            self.resize_cursor();
            self.overlay.hide(LayerId::Pointer)?;
            self.overlay.commit()?;
            return Ok(caret);
        }
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        // Fails on the secure desktop, where nothing may be drawn anyway.
        let known = unsafe { GetCursorInfo(&mut info) }.is_ok();
        self.visible = known && info.flags == CURSOR_SHOWING && !info.hCursor.is_invalid();
        // Typing hides the pointer, which is a common reason to look for it.
        if !self.visible && !(known && self.effects.is_finding()) {
            self.effects.reset();
            self.resize_cursor();
            self.overlay.hide(LayerId::Pointer)?;
            self.overlay.commit()?;
            return Ok(caret);
        }
        let moved = info.ptScreenPos != self.position;
        self.position = info.ptScreenPos;
        if !self.overlay.is_open() {
            let announced = self.effects.is_announcing();
            if !moved && !announced {
                return Ok(caret);
            }
            self.overlay.gpu()?;
            if !announced {
                // The way the pointer made in the meantime would look like a single jump.
                self.effects.reset();
            }
            return Ok(true);
        }
        self.follow(info.hCursor, moved);
        let pointer = self.pointer_frame(now, dt)?;
        self.overlay.commit()?;
        if (moved || pointer) && now - self.last_check > 1.0 {
            // Applications can turn into full screen games without a change of the foreground window.
            self.last_check = now;
            self.overlay.raise();
            let _ = unsafe { PostMessageW(Some(self.engine), engine::CHECK, WPARAM(0), LPARAM(0)) };
        }
        Ok(caret || pointer)
    }

    /// Keeps track of the display under the pointer and of the cursor image.
    fn follow(&mut self, cursor: HCURSOR, moved: bool) {
        use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
        let monitor = unsafe { MonitorFromPoint(self.position, MONITOR_DEFAULTTONEAREST) };
        if moved && self.display.is_none_or(|d| d.handle != monitor) || self.display.is_none() {
            let display = Display::at(self.position);
            if self.display.is_none_or(|d| d.dpi != display.dpi) {
                let dpi = WPARAM(display.dpi as usize);
                let _ = unsafe { PostMessageW(Some(self.engine), engine::DISPLAY_DPI, dpi, LPARAM(0)) };
            }
            self.display = Some(display);
        }
        if cursor.0 as isize != self.cursor {
            self.cursor = cursor.0 as isize;
            self.role = self.roles.role(cursor);
            // A cursor that cannot be read keeps the previous image rather than none.
            let image = cursors::capture(cursor, 0);
            let sprite = image.zip(self.overlay.gpu().ok()).and_then(|(c, gpu)| Sprite::new(gpu, &c).ok());
            self.sprite = sprite.or(self.sprite.take());
        }
    }

    fn pointer_frame(&mut self, now: f64, dt: f32) -> Result<bool> {
        let Some(display) = self.display else { return Ok(false) };
        let state = self.state.clone();
        let active = self.effects.update(&Frame {
            now,
            dt,
            interval: self.interval(),
            position: (self.position.x as f32, self.position.y as f32),
            scale: display.scale(),
            profile: &state.profile,
            role: self.role,
            accent: state.accent,
            economical: state.economical,
            sprite: self.sprite.as_ref(),
        });
        self.resize_cursor();
        let scene = self.effects.scene(self.sprite.as_ref(), None);
        self.overlay.draw(LayerId::Pointer, &scene)?;
        Ok(active)
    }

    /// Applies the shake effect to the native cursor itself. There is never a second pointer on
    /// the screen, and the large one moves without any delay.
    fn resize_cursor(&mut self) {
        let growth = self.effects.growth();
        if growth == 0.0 && self.enlarged.is_none() {
            // This runs for every frame, and the size below comes from the registry.
            return;
        }
        let profile = &self.state.profile;
        let scale = self.display.map_or(1.0, |d| d.scale());
        let normal = cursors::base_size() as f32 * profile.size * scale;
        let wanted = self.role.filter(|_| growth > 0.0).map(|role| {
            let size = normal * (1.0 + (profile.effects.shake_scale - 1.0) * growth);
            // Steps of a few pixels are not visible and save most of the work.
            (role, (size / 4.0).round() as u32 * 4)
        });
        if wanted == self.enlarged {
            return;
        }
        let store = Store::default();
        if let Some((old, _)) = self.enlarged.filter(|(old, _)| wanted.is_none_or(|(new, _)| new != *old)) {
            if let Source::Native = cursors::resolve(profile.source_for(old), old, &store) {
                // Only Windows can bring back its own cursor exactly.
                let _ =
                    unsafe { PostMessageW(Some(self.engine), engine::RESET_CURSORS, WPARAM(0), LPARAM(0)) };
            } else {
                cursors::show_sized(
                    profile,
                    &store,
                    old,
                    normal.round().clamp(16.0, 256.0) as u32,
                    self.state.accent,
                );
            }
        }
        if let Some((role, size)) = wanted {
            cursors::show_sized(profile, &store, role, size.clamp(16, 256), self.state.accent);
        }
        self.enlarged = wanted;
        // The handle is the same as before, its image is not.
        self.cursor = 0;
    }

    fn caret_frame(&mut self, dt: f32) -> Result<bool> {
        let state = self.state.clone();
        let caret = &state.profile.caret;
        for event in self.shared.take_carets() {
            match event {
                CaretEvent::Move(rect) => self.caret.move_to(rect, caret),
                CaretEvent::Snap(rect) => self.caret.snap(rect),
                CaretEvent::Background(dark) => self.on_dark = dark,
                CaretEvent::Lost => self.caret.reset(),
            }
        }
        let scale = self.display.map_or(1.0, |d| d.scale());
        if !caret.enabled
            || state.paused
            || !self.caret.update(dt, &state.profile, state.accent, self.on_dark, scale)
        {
            self.overlay.hide(LayerId::Caret)?;
            return Ok(false);
        }
        self.overlay.draw(LayerId::Caret, &self.caret.scene())?;
        Ok(true)
    }

    /// Seconds between frames under the current limits.
    fn interval(&self) -> f64 {
        let refresh = self.display.map_or(60.0, |d| d.refresh);
        let general = &self.state.general;
        let mut fps = refresh;
        if general.max_fps > 0 {
            fps = fps.min(general.max_fps as f64);
        }
        if self.state.economical {
            fps = fps.min(ECONOMICAL_FPS);
        }
        1.0 / fps
    }

    /// Waits for the compositor, so there is never more than one frame per refresh.
    fn pace(&mut self) {
        let mut interval = self.interval();
        let scale = self.display.map_or(1.0, |d| d.scale());
        let calm = self.effects.speed(self.now()) < 100.0 * scale && self.effects.growth() == 0.0;
        if self.state.general.adaptive_fps && calm && !self.caret.is_moving() && interval < 1.0 / 50.0 {
            // Faint and slow blur looks the same at half the rate.
            interval *= 2.0;
        }
        let refresh = 1.0 / self.display.map_or(60.0, |d| d.refresh);
        loop {
            self.clock.wait();
            // Half a refresh of tolerance keeps limits that match the display from skipping frames.
            if self.now() - self.last_frame >= interval - refresh * 0.5 || self.shared.is_quitting() {
                return;
            }
        }
    }
}

/// The heartbeat of the desktop compositor.
struct Clock {
    wait: Option<unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32>,
}

impl Clock {
    fn new() -> Self {
        // Available since Windows 11. It also follows displays with a dynamic refresh rate.
        let wait = unsafe {
            LoadLibraryW(w!("dcomp.dll"))
                .ok()
                .and_then(|dll| GetProcAddress(dll, s!("DCompositionWaitForCompositorClock")))
                .map(|f| {
                    std::mem::transmute::<_, unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32>(f)
                })
        };
        Self { wait }
    }

    fn wait(&self) {
        let start = Instant::now();
        let done = match self.wait {
            Some(wait) => unsafe { wait(0, std::ptr::null(), 100) == WAIT_OBJECT_0.0 },
            None => unsafe { DwmFlush().is_ok() },
        };
        // Both return early while the display is off, which must not turn into a busy loop.
        if !done || start.elapsed() < Duration::from_micros(50) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
