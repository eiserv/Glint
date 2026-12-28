//! Everything the Glint executables share that talks to Windows.

pub mod autostart;
pub mod cursors;
pub mod ipc;
pub mod registry;
pub mod store;
pub mod theme;

/// Converts to the null terminated UTF-16 form used by the Windows API.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Reads a fixed size, null terminated buffer.
pub fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}
