//! The save-clip shortcut, system-wide (works while the game has focus), via RegisterHotKey.

use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT};

/// "Alt+F10" -> (modifiers, virtual key)
pub fn parse(combo: &str) -> Option<(u32, u32)> {
    let (mut mods, mut vk) = (0u32, None);
    for part in combo.replace(' ', "").split('+') {
        let p = part.to_lowercase();
        match p.as_str() {
            "alt" => mods |= 0x1,
            "ctrl" => mods |= 0x2,
            "shift" => mods |= 0x4,
            "win" => mods |= 0x8,
            "home" => vk = Some(0x24),
            "end" => vk = Some(0x23),
            "insert" => vk = Some(0x2D),
            "pageup" => vk = Some(0x21),
            "pagedown" => vk = Some(0x22),
            "pause" => vk = Some(0x13),
            s => {
                if let Some(n) = s
                    .strip_prefix('f')
                    .and_then(|d| d.parse::<u32>().ok())
                    .filter(|n| (1..=24).contains(n))
                {
                    vk = Some(0x6F + n);
                } else if s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    vk = Some(s.as_bytes()[0].to_ascii_uppercase() as u32);
                } else {
                    return None;
                }
            }
        }
    }
    vk.map(|v| (mods, v))
}

pub struct Hotkey {
    thread_id: Option<u32>,
    pub ok: bool,
}

impl Hotkey {
    pub fn new() -> Self {
        Hotkey {
            thread_id: None,
            ok: false,
        }
    }

    /// (Re)register the shortcut; `callback` runs on its own thread each time it's pressed.
    pub fn set(&mut self, combo: &str, callback: Arc<dyn Fn() + Send + Sync>) -> bool {
        self.stop();
        let Some((mods, vk)) = parse(combo) else {
            self.ok = false;
            return false;
        };
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("hotkey".into())
            .spawn(move || {
                // SAFETY: `GetCurrentThreadId` has no preconditions and returns this thread's Win32 ID.
                let tid = unsafe { GetCurrentThreadId() };
                // SAFETY: Registering thread-associated hotkey id 1 (`None` HWND) on this thread
                // with valid modifier flags and virtual key code; unregistered below before exit.
                let ok = unsafe { RegisterHotKey(None, 1, HOT_KEY_MODIFIERS(mods | 0x4000), vk) }.is_ok(); // MOD_NOREPEAT
                let _ = tx.send((tid, ok));
                if !ok {
                    return;
                }
                let mut msg = MSG::default();
                // SAFETY: `&mut msg` is a valid writable `MSG` struct and `None` retrieves messages
                // for the current thread's message queue until `WM_QUIT` or error.
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                    if msg.message == WM_HOTKEY {
                        let cb = callback.clone();
                        std::thread::spawn(move || cb());
                    }
                }
                // SAFETY: Unregisters hotkey id 1 previously registered on this thread.
                unsafe {
                    let _ = UnregisterHotKey(None, 1);
                }
            })
            .ok();
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok((tid, ok)) => {
                self.thread_id = Some(tid);
                self.ok = ok;
                ok
            }
            Err(_) => {
                self.ok = false;
                false
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(tid) = self.thread_id.take() {
            // SAFETY: `tid` is the Win32 thread ID of our hotkey thread; `PostThreadMessageW`
            // safely fails with an error if the thread has already exited.
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        self.ok = false;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_like_the_python_app() {
        assert_eq!(super::parse("Alt+F10"), Some((0x1, 0x79)));
        assert_eq!(super::parse("Ctrl+Shift+K"), Some((0x6, 'K' as u32)));
        assert_eq!(super::parse("Alt+Banana"), None);
        assert_eq!(super::parse("Alt"), None);
    }
}
