//! Checks that the engine costs nothing while nobody moves the mouse.
//!
//! The test starts the real program, which replaces the cursors of the desktop for a moment:
//! `cargo test -p glint --test rest -- --ignored`

use glint_platform::ipc;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

fn cycles(process: &Child) -> u64 {
    let mut cycles = 0;
    unsafe { QueryProcessCycleTime(HANDLE(process.as_raw_handle()), &mut cycles).unwrap() };
    cycles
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
            let before = cycles(&engine);
            std::thread::sleep(Duration::from_secs(3));
            cycles(&engine) - before
        })
        .min()
        .unwrap();
    println!("{quietest} cycles in three seconds at rest");
    assert!(ipc::post(ipc::QUIT));
    assert!(engine.wait().unwrap().success());
    std::fs::remove_dir_all(home).unwrap();
    assert_eq!(quietest, 0, "something wakes the engine");
}
