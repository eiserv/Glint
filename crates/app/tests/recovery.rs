//! Starts the real program and checks that the Windows cursors always come back.
//!
//! The tests replace the cursors of the current desktop for a moment, so they only run on request:
//! `cargo test -p glint --test recovery -- --ignored --test-threads 1`

use glint_core::raster::CursorImage;
use glint_platform::{cursors, ipc};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{LoadCursorW, IDC_ARROW};

fn arrow() -> CursorImage {
    cursors::capture(unsafe { LoadCursorW(None, IDC_ARROW).unwrap() }, 0).expect("the arrow is readable")
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Starts the engine and returns the arrow it replaced.
fn start(name: &str) -> (Child, CursorImage, std::path::PathBuf) {
    assert!(ipc::engine().is_none(), "quit Glint before running this test");
    cursors::restore();
    let native = arrow();
    let home = std::env::temp_dir().join(format!("glint-{name}-{}", std::process::id()));
    let child = Command::new(env!("CARGO_BIN_EXE_glint"))
        .arg("--background")
        .env("GLINT_HOME", &home)
        .spawn()
        .expect("the engine starts");
    wait_until("the cursor is replaced", || arrow() != native);
    wait_until("the engine answers", || ipc::status() & ipc::STATUS_RUNNING != 0);
    (child, native, home)
}

#[test]
#[ignore = "replaces the cursors of this desktop for a moment"]
fn quitting_restores_the_windows_cursors() {
    let (mut child, native, home) = start("quit");
    assert!(ipc::post(ipc::QUIT));
    assert!(child.wait().unwrap().success());
    assert!(arrow() == native, "the native arrow is back when the process has ended");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
#[ignore = "replaces the cursors of this desktop for a moment"]
fn a_killed_engine_leaves_no_cursors_behind() {
    let (mut child, native, home) = start("kill");
    child.kill().unwrap();
    child.wait().unwrap();
    wait_until("the guard restores the native arrow", || arrow() == native);
    std::fs::remove_dir_all(home).unwrap();
}
