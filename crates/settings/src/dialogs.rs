//! Native dialogs and other questions to Windows.

use glint_platform::{from_wide, wide};
use std::path::PathBuf;
use windows::core::{w, Result, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe fn show(dialog: &IFileDialog, owner: HWND, filters: &[(&str, &str)]) -> Result<PathBuf> {
    let text: Vec<_> = filters.iter().map(|(name, spec)| (wide(name), wide(spec))).collect();
    let specs: Vec<_> = text
        .iter()
        .map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) })
        .collect();
    if !specs.is_empty() {
        dialog.SetFileTypes(&specs)?;
    }
    dialog.Show(Some(owner))?;
    let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let path = PathBuf::from(name.to_string()?);
    CoTaskMemFree(Some(name.0 as *const _));
    Ok(path)
}

pub fn open_file(owner: HWND, filters: &[(&str, &str)]) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        show(&dialog, owner, filters).ok()
    }
}

pub fn open_folder(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        show(&dialog, owner, &[]).ok()
    }
}

pub fn save_file(owner: HWND, name: &str, extension: &str, filters: &[(&str, &str)]) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let safe: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
        dialog.SetFileName(PCWSTR(wide(&safe).as_ptr())).ok()?;
        dialog.SetDefaultExtension(PCWSTR(wide(extension).as_ptr())).ok()?;
        show(&dialog, owner, filters).ok()
    }
}

/// Asks before something is lost. `action` labels the button that confirms.
pub fn confirm(owner: HWND, title: &str, text: &str, action: &str) -> bool {
    const YES: i32 = 100;
    let (title, text, action) = (wide(title), wide(text), wide(action));
    let button = TASKDIALOG_BUTTON { nButtonID: YES, pszButtonText: PCWSTR(action.as_ptr()) };
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: w!("Glint"),
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: 1,
        pButtons: &button,
        nDefaultButton: IDCANCEL.0,
        ..Default::default()
    };
    let mut pressed = 0;
    unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None).is_ok() && pressed == YES }
}

pub fn error(owner: HWND, title: &str, text: &str) {
    let (title, text) = (wide(title), wide(text));
    let _ = unsafe {
        TaskDialog(
            Some(owner),
            None,
            w!("Glint"),
            PCWSTR(title.as_ptr()),
            PCWSTR(text.as_ptr()),
            TDCBF_OK_BUTTON,
            TD_WARNING_ICON,
            None,
        )
    };
}

/// Executable names of all applications with a visible window.
pub fn running_apps() -> Vec<String> {
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        let names = &mut *(data.0 as *mut Vec<String>);
        let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        if IsWindowVisible(window).as_bool() && !tool && GetWindowTextLengthW(window) > 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buffer = [0u16; 1024];
                let mut length = buffer.len() as u32;
                let path = PWSTR(buffer.as_mut_ptr());
                if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path, &mut length).is_ok() {
                    let path = from_wide(&buffer);
                    names.push(path.rsplit('\\').next().unwrap_or("").to_lowercase());
                }
                let _ = CloseHandle(process);
            }
        }
        true.into()
    }
    let mut names: Vec<String> = Vec::new();
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut names as *mut _ as isize)) };
    names.retain(|n| !n.is_empty() && !n.starts_with("glint"));
    names.sort();
    names.dedup();
    names
}

pub fn clipboard_text(owner: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|handle| {
            let memory = HGLOBAL(handle.0);
            let pointer = GlobalLock(memory) as *const u16;
            let text = (!pointer.is_null()).then(|| PCWSTR(pointer).to_string().unwrap_or_default());
            let _ = GlobalUnlock(memory);
            text
        });
        let _ = CloseClipboard();
        text
    }
}

/// Modifiers that are held down, as `MOD_*` flags.
pub fn held_modifiers() -> u32 {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) < 0 };
    let flag = |on: bool, value: HOT_KEY_MODIFIERS| if on { value.0 } else { 0 };
    flag(down(VK_MENU), MOD_ALT)
        | flag(down(VK_CONTROL), MOD_CONTROL)
        | flag(down(VK_SHIFT), MOD_SHIFT)
        | flag(down(VK_LWIN) || down(VK_RWIN), MOD_WIN)
}

pub fn key_name(key: u32) -> String {
    match key {
        0x30..=0x39 | 0x41..=0x5A => ((key as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", key - 0x6F),
        0x20 => "Space".into(),
        0x13 => "Pause".into(),
        _ => unsafe {
            let code = MapVirtualKeyW(key, MAPVK_VK_TO_VSC);
            // Without this flag, navigation keys are reported as their keypad twins.
            let extended = if (0x21..=0x2E).contains(&key) { 1 << 24 } else { 0 };
            let mut buffer = [0u16; 32];
            let length = GetKeyNameTextW((code << 16 | extended) as i32, &mut buffer);
            if length > 0 {
                from_wide(&buffer)
            } else {
                format!("Key {key}")
            }
        },
    }
}
