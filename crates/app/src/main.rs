#![windows_subsystem = "windows"]
//! The background process. It shows the cursors of the active profile, draws the blur behind the
//! native pointer and lives in the notification area.

mod awake;
mod caret;
mod engine;
mod environment;
mod guard;
mod overlay;
mod pointer;
mod shared;
mod tray;

use glint_platform::{cursors, ipc};
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--guard") => return guard::run(args.get(1).and_then(|pid| pid.parse().ok())),
        Some("--restore") => {
            cursors::restore();
            return;
        }
        Some("--quit") => {
            ipc::post(ipc::QUIT);
            return;
        }
        _ => {}
    }
    let background = args.iter().any(|a| a == "--background");

    // Held until the process ends.
    let _instance = unsafe { CreateMutexW(None, false, w!("Local\\Glint.Engine")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // Starting Glint again is the natural way to look for its window.
        if !background {
            engine::open_settings();
        }
        return;
    }

    std::panic::set_hook(Box::new(|info| {
        cursors::restore();
        shared::log(&format!("panic: {info}"));
    }));
    guard::spawn();
    if let Err(error) = engine::run(background) {
        shared::log(&format!("the engine stopped: {error}"));
        std::process::exit(1);
    }
}
