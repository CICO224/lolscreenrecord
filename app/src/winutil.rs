//! Small Windows helpers: start at sign-in, show a file in Explorer, open a link.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

use crate::settings::{APP_NAME, LEGACY_NAME};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const NO_WINDOW: u32 = 0x0800_0000; // CREATE_NO_WINDOW: ffmpeg and friends never flash a console

pub fn get_launch_at_login() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_READ)
        .map(|k| [APP_NAME, LEGACY_NAME].iter().any(|n| k.get_raw_value(n).is_ok()))
        .unwrap_or(false)
}

pub fn set_launch_at_login(on: bool) {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) else { return };
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let _ = key.set_value(APP_NAME, &format!("\"{}\" --background", exe.display()));
        }
        let _ = key.delete_value(LEGACY_NAME);
    } else {
        let _ = key.delete_value(APP_NAME);
        let _ = key.delete_value(LEGACY_NAME);
    }
}

/// Open the folder in Explorer, with the file selected when there is one.
pub fn reveal(folder: &Path, file: Option<&Path>) {
    let mut c = Command::new("explorer.exe");
    match file {
        Some(f) => { c.raw_arg(format!("/select,\"{}\"", f.display())); }
        None => { c.arg(folder); }
    }
    let _ = c.spawn();
}

/// Open an https link in the default browser (callers build the URL; pages can't pass one in).
pub fn open_url(url: &str) {
    if url.starts_with("https://") {
        let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).creation_flags(NO_WINDOW).spawn();
    }
}
