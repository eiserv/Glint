//! Checks that the engine costs nothing while nobody moves the mouse.
//!
//! The test starts the real program, which replaces the cursors of the desktop for a moment:
//! `cargo test -p glint --test rest -- --ignored`

use glint_platform::ipc;
use std::collections::BTreeMap;
use std::process::Command;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, LocalFree, HLOCAL};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;

/// Clock cycles of every thread by id and name.
fn cycles(process: u32) -> BTreeMap<(u32, String), u64> {
    let mut result = BTreeMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut found = Thread32First(snapshot, &mut entry);
        while found.is_ok() {
            if entry.th32OwnerProcessID == process {
                if let Ok(thread) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, entry.th32ThreadID) {
                    let mut cycles = 0;
                    let _ = QueryThreadCycleTime(thread, &mut cycles);
                    let name = GetThreadDescription(thread).map_or(String::new(), |text| {
                        let name = text.to_string().unwrap_or_default();
                        LocalFree(Some(HLOCAL(text.0 as *mut _)));
                        name
                    });
                    result.insert((entry.th32ThreadID, name), cycles);
                    let _ = CloseHandle(thread);
                }
            }
            found = Thread32Next(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    result
}

#[test]
#[ignore = "replaces the cursors of this desktop for a moment"]
fn a_resting_pointer_needs_no_processor_time() {
    assert!(ipc::engine().is_none(), "quit Glint before running this test");
    let home = std::env::temp_dir().join(format!("glint-rest-{}", std::process::id()));
    // Windows Server turns animations off, which would pause the effects and make the test pointless.
    std::fs::create_dir_all(&home).unwrap();
    let config = r#"{"general":{"respect_reduced_motion":false,"pause_in_games":false}}"#;
    std::fs::write(home.join("config.json"), config).unwrap();
    let mut engine = Command::new(env!("CARGO_BIN_EXE_glint"))
        .arg("--background")
        .env("GLINT_HOME", &home)
        .spawn()
        .expect("the engine starts");
    // The overlay frees its memory three seconds after the last frame.
    std::thread::sleep(Duration::from_secs(6));
    // Other programs can announce a caret or a new foreground window, so the quietest time counts.
    let quietest = (0..3)
        .map(|_| {
            let mut before = cycles(engine.id());
            std::thread::sleep(Duration::from_secs(3));
            let mut used = cycles(engine.id());
            used.retain(|id, now| {
                *now -= before.remove(id).unwrap_or(0);
                *now > 0
            });
            used
        })
        .min_by_key(|used| used.values().sum::<u64>())
        .unwrap();
    assert!(ipc::post(ipc::QUIT));
    assert!(engine.wait().unwrap().success());
    std::fs::remove_dir_all(home).unwrap();
    assert!(quietest.is_empty(), "threads that woke up and their cycles in three seconds: {quietest:?}");
}
