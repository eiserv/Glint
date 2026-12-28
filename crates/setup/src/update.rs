//! Installs new releases from GitHub.
//!
//! The engine never uses the network. It starts this program at most once a day, which asks for the
//! latest release, downloads its installer, compares the checksum and runs it.

use crate::{ask, install_folder, ENGINE, SETUP, VERSION};
use glint_platform::{ipc, wide};
use std::ffi::c_void;
use std::path::Path;
use std::process::Command;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

/// The downloaded installer, which the next run removes again.
pub const DOWNLOAD: &str = "glint-update.exe";

/// Another server can only be chosen when the installer is built, which the update test does.
const SERVER: Option<&str> = option_env!("GLINT_UPDATE_SERVER");
const MAX_RELEASE: usize = 1024 * 1024;
const MAX_INSTALLER: usize = 32 * 1024 * 1024;

#[derive(Debug, PartialEq)]
struct Release {
    version: (u64, u64, u64),
    url: String,
    sha256: String,
}

/// Looks for a newer release. Without `interactive` nothing is shown, whatever happens.
pub fn run(interactive: bool) -> Result<(), String> {
    let _single = unsafe { CreateMutexW(None, false, w!("Local\\Glint.Update")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    let folder = install_folder()?;
    if std::env::current_exe().map_err(|e| e.to_string())? != folder.join(SETUP) {
        return Err("Only an installed copy of Glint can update itself.".into());
    }
    let download = folder.join(DOWNLOAD);
    let _ = std::fs::remove_file(&download);

    let (api, prefix) = match SERVER {
        Some(server) => (format!("{server}/latest"), format!("{server}/download/")),
        None => (
            "https://api.github.com/repos/eiserv/Glint/releases/latest".into(),
            "https://github.com/eiserv/Glint/releases/download/".into(),
        ),
    };
    // There is no answer while the repository is private or has no release.
    let answer = get(&api, MAX_RELEASE)?;
    let release = answer.map(|json| parse(&json, &prefix)).transpose()?.flatten();
    let Some(release) = release.filter(|r| parse_version(VERSION).is_some_and(|own| r.version > own)) else {
        if interactive {
            ask("Glint is up to date", &format!("Version {VERSION} is installed."), None, None);
        }
        return Ok(());
    };
    if interactive {
        let (a, b, c) = release.version;
        let text = format!("Version {a}.{b}.{c} is available, {VERSION} is installed. Glint restarts after the update and keeps your settings.");
        if ask("Update Glint", &text, Some("Update"), None).is_none() {
            return Ok(());
        }
    }

    let bytes = get(&release.url, MAX_INSTALLER)?.ok_or("The installer of the new version is missing.")?;
    if sha256(&bytes)? != release.sha256 {
        return Err("The download does not match its checksum and was discarded.".into());
    }
    // An open settings window would be closed by the installer. The next check tries again.
    if !interactive && unsafe { FindWindowW(ipc::SETTINGS_CLASS, None) }.is_ok() {
        return Ok(());
    }
    start(&download, &bytes)
}

/// Runs the new installer and ends at once, because it replaces the file of this program.
fn start(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Command::new(path).arg("--silent").spawn().map(drop).map_err(|e| e.to_string())
}

/// Starts the installed engine again after an update that failed half way.
pub fn restart_engine() {
    if let Ok(folder) = install_folder() {
        let _ = Command::new(folder.join(ENGINE)).arg("--background").spawn();
    }
}

/// Reads the answer of the GitHub API. A release without a finished installer counts as none.
fn parse(json: &[u8], prefix: &str) -> Result<Option<Release>, String> {
    let json: serde_json::Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let read = || {
        let version = parse_version(json["tag_name"].as_str()?)?;
        let asset = json["assets"].as_array()?.iter().find(|a| a["name"] == SETUP)?;
        let url = asset["browser_download_url"].as_str()?;
        let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
        let valid = url.starts_with(prefix) && sha256.len() == 64;
        valid.then(|| Release { version, url: url.into(), sha256 })
    };
    Ok(read())
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

fn sha256(bytes: &[u8]) -> Result<String, String> {
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }
        .ok()
        .map_err(|e| e.to_string())?;
    Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            return Err(windows::core::Error::from_thread().to_string());
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Downloads into memory. `None` stands for "not found". Windows validates the certificate and
/// never follows a redirect from https to http.
fn get(url: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
    let (scheme, rest) = url.split_once("://").ok_or("invalid address")?;
    let (host, path) = rest.split_once('/').ok_or("invalid address")?;
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| "invalid address")?),
        None => (host, 0),
    };
    let flags = if scheme == "https" { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    let (host, path) = (wide(host), wide(&format!("/{path}")));
    let failed = |e: windows::core::Error| e.to_string();
    unsafe {
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(w!("Glint"), proxy, None, None, 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000).map_err(failed)?;
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            None,
            None,
            std::ptr::null(),
            flags,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some(&mut status as *mut u32 as *mut _),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(failed)?;
        match status {
            200 => {}
            404 => return Ok(None),
            code => return Err(format!("GitHub answered with status {code}.")),
        }
        let (mut body, mut buffer) = (Vec::new(), vec![0u8; 64 * 1024]);
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, buffer.as_mut_ptr() as *mut _, buffer.len() as u32, &mut read)
                .map_err(failed)?;
            if read == 0 {
                return Ok(Some(body));
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > limit {
                return Err("The download is larger than expected.".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "https://github.com/eiserv/Glint/releases/download/";

    fn release(tag: &str, url: &str, digest: &str) -> Option<Release> {
        let json = serde_json::json!({ "tag_name": tag, "assets": [
            { "name": "SHA256SUMS.txt", "browser_download_url": "x", "digest": "y" },
            { "name": SETUP, "browser_download_url": url, "digest": digest },
        ]});
        parse(json.to_string().as_bytes(), PREFIX).unwrap()
    }

    #[test]
    fn only_complete_releases_of_this_repository_count() {
        let url = format!("{PREFIX}v1.2.3/{SETUP}");
        let digest = format!("sha256:{}", "A1".repeat(32));
        let found = release("v1.2.3", &url, &digest).unwrap();
        assert_eq!((found.version, found.sha256), ((1, 2, 3), "a1".repeat(32)));
        assert_eq!(release("v1.2.3", "https://example.com/glint-setup.exe", &digest), None);
        assert_eq!(release("v1.2.3", &url, "sha256:12"), None);
        assert_eq!(release("v1.2.3", &url, ""), None);
        assert_eq!(release("nightly", &url, &digest), None);
        assert_eq!(parse(br#"{"tag_name":"v2.0.0","assets":[]}"#, PREFIX), Ok(None));
        assert!(parse(b"<html>", PREFIX).is_err());
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(parse_version("v0.10.0") > parse_version("0.9.12"));
        assert!(parse_version("1.0.0-beta").is_none() && parse_version("1.0").is_none());
        assert!(parse_version(VERSION).is_some());
    }

    #[test]
    fn checksums_match_the_standard() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc").unwrap(), expected);
    }

    #[test]
    #[ignore = "uses the network"]
    fn github_answers_over_a_validated_connection() {
        // A redirect to the storage of GitHub is part of every download of a release.
        let url = "https://github.com/BurntSushi/ripgrep/releases/download/14.1.1/ripgrep-14.1.1-x86_64-pc-windows-msvc.zip.sha256";
        assert!(!get(url, 4096).unwrap().unwrap().is_empty());
        assert_eq!(get("https://api.github.com/repos/eiserv/does-not-exist/releases/latest", 4096), Ok(None));
        assert!(get("https://expired.badssl.com/", 1 << 20).is_err());
    }
}
