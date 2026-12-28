//! Start with Windows through the per-user `Run` key, which Task Manager also shows and controls.

use crate::registry::{self, HKEY_CURRENT_USER};
use std::path::Path;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Glint";

pub fn is_enabled() -> bool {
    registry::read_string(HKEY_CURRENT_USER, KEY, NAME).is_some()
}

pub fn set(engine: Option<&Path>) {
    match engine {
        Some(path) => {
            let _ = registry::write_string(KEY, NAME, &format!("\"{}\" --background", path.display()));
        }
        None => registry::delete_value(KEY, NAME),
    }
}
