#![windows_subsystem = "windows"]
//! Installs Glint for the current user, without administrator rights. A copy of this program stays
//! in the installation folder and removes everything again.
//!
//!     glint-setup [--silent] [--autostart] [--no-launch]
//!     glint-setup --update [--interactive]
//!     glint-setup --uninstall [--silent] [--remove-data]

mod update;

use glint_platform::store::Store;
use glint_platform::{autostart, cursors, ipc, registry, wide};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;

const ENGINE: &str = "glint.exe";
const SETTINGS: &str = "glint-settings.exe";
const SETUP: &str = "glint-setup.exe";
const LICENSES: &str = "licenses.txt";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Glint";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const WEBSITE: &str = env!("CARGO_PKG_REPOSITORY");

static PAYLOAD: [(&str, &[u8]); 2] = [
    (ENGINE, include_bytes!(concat!(env!("OUT_DIR"), "/glint.exe"))),
    (SETTINGS, include_bytes!(concat!(env!("OUT_DIR"), "/glint-settings.exe"))),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let updating = has("--update");
    let silent = has("--silent") || updating && !has("--interactive");
    let result = if has("--uninstall") {
        uninstall(silent, has("--remove-data"), has("--detached"))
    } else if updating {
        update::run(!silent)
    } else {
        let result = install(silent, has("--autostart"), !has("--no-launch"));
        if result.is_err() && silent {
            // Nobody sees the error of an automatic update, so at least the old version continues.
            update::restart_engine();
        }
        result
    };
    if let Err(error) = result {
        if !silent {
            ask("Setup could not finish", &error, None, None);
        }
        std::process::exit(1);
    }
}

fn local_folder(variable: &str) -> std::result::Result<PathBuf, String> {
    std::env::var_os(variable).map(PathBuf::from).ok_or(format!("{variable} is not set"))
}

fn install_folder() -> std::result::Result<PathBuf, String> {
    Ok(local_folder("LOCALAPPDATA")?.join(r"Programs\Glint"))
}

fn shortcut() -> std::result::Result<PathBuf, String> {
    Ok(local_folder("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\Glint.lnk"))
}

fn install(silent: bool, autostart: bool, launch: bool) -> std::result::Result<(), String> {
    if PAYLOAD.iter().any(|(_, data)| data.is_empty()) {
        return Err("This build of the installer contains no programs. Use build.ps1 to create it.".into());
    }
    let folder = install_folder()?;
    let update = folder.join(ENGINE).exists();
    let mut start_with_windows = autostart || autostart::is_enabled();
    if !silent {
        let (title, action) = if update { ("Update Glint", "Update") } else { ("Install Glint", "Install") };
        let text = format!(
            "Version {VERSION} will be installed for your user account.\n\n{}\n\nNo administrator rights are needed and no system files are changed.",
            folder.display()
        );
        let answer = ask(
            title,
            &text,
            Some(action),
            Some(("Start Glint with Windows", start_with_windows || !update)),
        );
        let Some(checked) = answer else { return Ok(()) };
        start_with_windows = checked;
    }

    stop_programs();
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut size = 0;
    for (name, data) in PAYLOAD {
        let bytes = unpack(data).ok_or("The installer is damaged. Please download it again.")?;
        size += bytes.len();
        replace(&folder.join(name), &bytes)?;
    }
    let licenses =
        concat!(include_str!("../../../LICENSE"), "\n\n", include_str!("../../../THIRD-PARTY-LICENSES.md"));
    replace(&folder.join(LICENSES), licenses.as_bytes())?;
    // Copied last: its version decides whether an update is still needed.
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    if own != folder.join(SETUP) {
        let bytes = std::fs::read(own).map_err(|e| e.to_string())?;
        size += bytes.len();
        replace(&folder.join(SETUP), &bytes)?;
    }

    let engine = folder.join(ENGINE);
    create_shortcut(&engine, &shortcut()?).map_err(|e| format!("The shortcut could not be created: {e}"))?;
    register(&folder, size).map_err(|e| format!("The installation could not be registered: {e}"))?;
    autostart::set(start_with_windows.then_some(engine.as_path()));
    if launch {
        // The first start opens the settings by itself, an update stays in the background.
        let mut command = Command::new(&engine);
        if update {
            command.arg("--background");
        }
        command.spawn().map_err(|e| format!("Glint could not be started: {e}"))?;
    }
    Ok(())
}

fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    let size = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let bytes = miniz_oxide::inflate::decompress_to_vec_with_limit(&data[4..], size).ok()?;
    (bytes.len() == size).then_some(bytes)
}

/// Writes a file next to its destination first, so an interruption cannot leave a broken program.
fn replace(path: &Path, bytes: &[u8]) -> std::result::Result<(), String> {
    let temporary = path.with_extension("new");
    std::fs::write(&temporary, bytes).map_err(|e| format!("{}: {e}", temporary.display()))?;
    retry(|| std::fs::rename(&temporary, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// A program that just ended can keep its file locked for a moment.
fn retry(mut action: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..40 {
        if action().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(125));
    }
    action()
}

/// Asks running programs to end. The engine restores the Windows cursors on its way out.
fn stop_programs() {
    unsafe {
        if let Ok(window) = FindWindowW(ipc::SETTINGS_CLASS, None) {
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    ipc::post(ipc::QUIT);
    for _ in 0..50 {
        let settings = unsafe { FindWindowW(ipc::SETTINGS_CLASS, None) };
        if ipc::engine().is_none() && settings.is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn create_shortcut(target: &Path, link: &Path) -> Result<()> {
    let text = |path: &Path| wide(&path.to_string_lossy());
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(PCWSTR(text(target).as_ptr()))?;
        shell.SetDescription(w!("Smooth, configurable cursors"))?;
        shell.cast::<IPersistFile>()?.Save(PCWSTR(text(link).as_ptr()), true)
    }
}

/// Adds the entry in the list of installed apps.
fn register(folder: &Path, size: usize) -> Result<()> {
    let setup = folder.join(SETUP);
    let text = |name: &str, value: &str| registry::write_string(UNINSTALL_KEY, name, value);
    text("DisplayName", "Glint")?;
    text("DisplayVersion", VERSION)?;
    text("Publisher", "Glint contributors")?;
    text("DisplayIcon", &folder.join(ENGINE).to_string_lossy())?;
    text("InstallLocation", &folder.to_string_lossy())?;
    text("UninstallString", &format!("\"{}\" --uninstall", setup.display()))?;
    text("QuietUninstallString", &format!("\"{}\" --uninstall --silent", setup.display()))?;
    text("URLInfoAbout", WEBSITE)?;
    registry::write_u32(UNINSTALL_KEY, "EstimatedSize", (size / 1024) as u32)?;
    registry::write_u32(UNINSTALL_KEY, "NoModify", 1)?;
    registry::write_u32(UNINSTALL_KEY, "NoRepair", 1)
}

fn uninstall(silent: bool, mut remove_data: bool, detached: bool) -> std::result::Result<(), String> {
    if !silent {
        let text = "Your Windows cursors are restored and all program files are removed.";
        let option = Some(("Also remove my settings and imported cursors", false));
        let Some(checked) = ask("Uninstall Glint", text, Some("Uninstall"), option) else { return Ok(()) };
        remove_data = checked;
    }
    let folder = install_folder()?;
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    if !detached && own.starts_with(&folder) {
        // A running program cannot delete its own file, so a temporary copy does the work.
        let copy = std::env::temp_dir().join(format!("glint-uninstall-{}.exe", std::process::id()));
        std::fs::copy(&own, &copy).map_err(|e| e.to_string())?;
        let mut command = Command::new(copy);
        command.args(["--uninstall", "--silent", "--detached"]);
        if remove_data {
            command.arg("--remove-data");
        }
        return command.spawn().map(drop).map_err(|e| e.to_string());
    }

    stop_programs();
    cursors::restore();
    autostart::set(None);
    if let Ok(link) = shortcut() {
        let _ = std::fs::remove_file(link);
    }
    // Only files that belong to Glint are removed, and the folder only when nothing else is left.
    let mut failed = None;
    for name in [ENGINE, SETTINGS, SETUP, LICENSES, update::DOWNLOAD] {
        let path = folder.join(name);
        if path.exists() {
            if let Err(e) = retry(|| std::fs::remove_file(&path)) {
                failed = Some(format!("{}: {e}", path.display()));
            }
        }
    }
    let _ = std::fs::remove_dir(&folder);
    if remove_data {
        Store::default().remove_all();
    }
    if let Some(error) = failed {
        return Err(error);
    }
    registry::delete_tree(UNINSTALL_KEY);
    if detached {
        // The shell waits until this process has ended and then deletes the temporary copy.
        let _ = Command::new("cmd.exe")
            .raw_arg(format!("/d /c ping -n 3 127.0.0.1 >nul & del /q \"{}\"", own.display()))
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn();
    }
    Ok(())
}

/// Shows a native dialog. Returns the state of the checkbox, or `None` when it was cancelled.
fn ask(title: &str, text: &str, action: Option<&str>, option: Option<(&str, bool)>) -> Option<bool> {
    const YES: i32 = 100;
    let (title, text) = (wide(title), wide(text));
    let action = action.map(wide);
    let label = option.map(|(label, _)| wide(label));
    let pointer = |text: &Option<Vec<u16>>| PCWSTR(text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()));
    let button = TASKDIALOG_BUTTON { nButtonID: YES, pszButtonText: pointer(&action) };
    let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_HICON_MAIN;
    if option.is_some_and(|(_, checked)| checked) {
        flags |= TDF_VERIFICATION_FLAG_CHECKED;
    }
    let icon = unsafe { LoadIconW(Some(cursors::instance()), PCWSTR(std::ptr::without_provenance(1))) };
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: HWND::default(),
        dwFlags: flags,
        dwCommonButtons: if action.is_some() { TDCBF_CANCEL_BUTTON } else { TDCBF_CLOSE_BUTTON },
        pszWindowTitle: w!("Glint Setup"),
        Anonymous1: TASKDIALOGCONFIG_0 { hMainIcon: icon.unwrap_or_default() },
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: action.is_some() as u32,
        pButtons: &button,
        nDefaultButton: YES,
        pszVerificationText: pointer(&label),
        ..Default::default()
    };
    let (mut pressed, mut checked) = (0, Default::default());
    unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut checked)).ok()? };
    (pressed == YES).then(|| checked.as_bool())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_is_verified() {
        let mut packed = 5u32.to_le_bytes().to_vec();
        packed.extend(miniz_oxide::deflate::compress_to_vec(b"hello", 6));
        assert_eq!(unpack(&packed).unwrap(), b"hello");
        packed[0] = 9;
        assert!(unpack(&packed).is_none(), "a wrong size is rejected");
        assert!(unpack(&packed[..3]).is_none());
    }
}
