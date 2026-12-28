//! A tiny second process that outlives a crash of the engine.
//!
//! Replaced system cursors stay active after their process is gone. The guard sleeps until the
//! engine ends and brings back the Windows cursors when it did not get to do so itself.

use glint_platform::{cursors, ipc};
use std::os::windows::process::CommandExt;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::*;

pub fn spawn() {
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = std::process::Command::new(exe)
        .args(["--guard", &std::process::id().to_string()])
        .creation_flags(DETACHED_PROCESS.0)
        .spawn();
}

pub fn run(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    let mut code = 1u32;
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        {
            WaitForSingleObject(process, INFINITE);
            let _ = GetExitCodeProcess(process, &mut code);
            let _ = CloseHandle(process);
        }
    }
    if code != 0 {
        cursors::restore();
        // A new engine may have started in the meantime and has to show its cursors again.
        ipc::post_with(ipc::RELOAD, 1);
    }
}
