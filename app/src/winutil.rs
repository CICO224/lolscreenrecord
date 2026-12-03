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

/// The little chime when you save a clip in game (instant feedback while you play).
pub fn play_saved_sound() {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    static WAV: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    let wav = WAV.get_or_init(|| crate::server::ui_bytes("saved.wav"));
    if let Some(w) = wav {
        unsafe { let _ = PlaySoundW(PCWSTR(w.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT); }
    }
}

/// Put a file on the clipboard (paste it into Discord or a chat), as Explorer's copy does.
pub fn copy_file_to_clipboard(path: &Path) -> bool {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use std::os::windows::ffi::OsStrExt;
    let Ok(abs) = std::fs::canonicalize(path) else { return false };
    let s = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let wide: Vec<u16> = std::ffi::OsStr::new(&s).encode_wide().chain([0, 0]).collect();
    // DROPFILES { pFiles: 20, pt: (0,0), fNC: 0, fWide: 1 } then the double-null-terminated list
    let mut buf: Vec<u8> = vec![];
    buf.extend(20u32.to_le_bytes()); buf.extend([0u8; 8]); buf.extend(0u32.to_le_bytes()); buf.extend(1u32.to_le_bytes());
    for w in &wide { buf.extend(w.to_le_bytes()); }
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, buf.len()) else { return false };
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() { return false; }
        std::ptr::copy_nonoverlapping(buf.as_ptr(), p, buf.len());
        let _ = GlobalUnlock(h);
        if OpenClipboard(None).is_err() { return false; }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(15 /* CF_HDROP */, HANDLE(h.0)).is_ok();
        let _ = CloseClipboard();
        let _: HGLOBAL = h;
        ok
    }
}

pub fn copy_text_to_clipboard(text: &str) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else { return false };
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() { return false; }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(h);
        if OpenClipboard(None).is_err() { return false; }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(13 /* CF_UNICODETEXT */, HANDLE(h.0)).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// Open an https link in the default browser (callers build the URL; pages can't pass one in).
pub fn open_url(url: &str) {
    if url.starts_with("https://") {
        let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).creation_flags(NO_WINDOW).spawn();
    }
}
