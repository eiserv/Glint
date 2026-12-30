//! State shared between the threads of the engine.

use glint_core::caret::Rect;
use glint_core::config::{General, Profile, Rgb};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use windows::core::Result;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};

/// A snapshot of everything the drawing threads need to know.
#[derive(Clone)]
pub struct State {
    pub profile: Profile,
    pub general: General,
    pub accent: Rgb,
    pub paused: bool,
    /// Save power by drawing less often.
    pub economical: bool,
    /// The foreground window has more rights than Glint, so Windows does not report its mouse input.
    pub elevated: bool,
    /// A full screen game is in the foreground.
    pub game: bool,
    /// Changes whenever the system cursors were replaced.
    pub cursors: u64,
}

#[derive(Clone, Copy, Debug)]
pub enum CaretEvent {
    Move(Rect),
    Snap(Rect),
    /// Whether the text field has a dark background.
    Background(bool),
    Lost,
}

pub struct Shared {
    state: Mutex<Arc<State>>,
    version: AtomicU64,
    carets: Mutex<Vec<CaretEvent>>,
    find: AtomicBool,
    quit: AtomicBool,
    wake: HANDLE,
    changed: HANDLE,
}

// The event handles can be used from every thread.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn new(state: State) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            state: Mutex::new(Arc::new(state)),
            version: AtomicU64::new(1),
            carets: Mutex::default(),
            find: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            wake: unsafe { CreateEventW(None, false, false, None)? },
            changed: unsafe { CreateEventW(None, false, false, None)? },
        }))
    }

    /// Signaled when the drawing thread has something new to look at.
    pub fn wake_event(&self) -> HANDLE {
        self.wake
    }

    /// Signaled for the caret thread when there is a new state.
    pub fn changed_event(&self) -> HANDLE {
        self.changed
    }

    pub fn wake(&self) {
        let _ = unsafe { SetEvent(self.wake) };
    }

    pub fn publish(&self, state: State) {
        *lock(&self.state) = Arc::new(state);
        self.version.fetch_add(1, Ordering::Release);
        let _ = unsafe { SetEvent(self.changed) };
        self.wake();
    }

    pub fn state(&self) -> Arc<State> {
        lock(&self.state).clone()
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn push_caret(&self, event: CaretEvent) {
        let mut events = lock(&self.carets);
        // Nobody drains the queue while drawing is paused.
        if events.len() > 64 {
            events.clear();
        }
        events.push(event);
        drop(events);
        self.wake();
    }

    pub fn take_carets(&self) -> Vec<CaretEvent> {
        std::mem::take(&mut lock(&self.carets))
    }

    /// Asks for the effect that shows where the pointer is.
    pub fn find_pointer(&self) {
        self.find.store(true, Ordering::Release);
        self.wake();
    }

    pub fn take_find(&self) -> bool {
        self.find.swap(false, Ordering::AcqRel)
    }

    pub fn quit(&self) {
        self.quit.store(true, Ordering::Release);
        self.wake();
    }

    pub fn is_quitting(&self) -> bool {
        self.quit.load(Ordering::Acquire)
    }
}

/// Appends a line to a small local log. It only ever contains errors of Glint itself.
pub fn log(message: &str) {
    let path = glint_platform::store::Store::default().root().join("glint.log");
    let full = std::fs::metadata(&path).is_ok_and(|m| m.len() > 64 * 1024);
    let file = std::fs::OpenOptions::new().create(true).append(!full).write(true).truncate(full).open(path);
    if let Ok(mut file) = file {
        let time =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "{time} {message}");
    }
}
