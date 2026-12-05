//! The tray icon, ported from the Python app so it looks and works the same: the idle / recording /
//! paused icon with its tooltip, left-click opens CLIPCO, right-click shows the same menu, and
//! notifications are the tray's own balloons (clicking one opens the page it's about).

use parking_lot::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_NOSOUND, NIIF_USER, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::core::App;

const WM_TRAY: u32 = WM_USER + 1;
const WM_NOTIFY_PENDING: u32 = WM_USER + 2;
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;
const CMD_OPEN: u32 = 1;
const CMD_LIBRARY: u32 = 2;
const CMD_SAVE: u32 = 3;
const CMD_PAUSE: u32 = 4;
const CMD_FOLDER: u32 = 5;
const CMD_QUIT: u32 = 6;

/// What the tray does (opening a page, quitting) is given by main.rs.
pub struct Actions {
    pub open: Box<dyn Fn(&str) + Send + Sync>,
    pub folder: Box<dyn Fn() + Send + Sync>,
    pub quit: Box<dyn Fn() + Send + Sync>,
}

struct Tray {
    app: Arc<App>,
    actions: Actions,
    icons: [HICON; 3], // idle, rec, paused
    big: HICON,
    state: Mutex<(usize, String)>,
    pending: Mutex<Vec<(String, String)>>,
    click_page: Mutex<String>,
}
unsafe impl Send for Tray {}
unsafe impl Sync for Tray {}

static TRAY: OnceLock<Tray> = OnceLock::new();
static HWND_: AtomicIsize = AtomicIsize::new(0);

fn hwnd() -> HWND {
    HWND(HWND_.load(Ordering::SeqCst) as *mut _)
}

/// Show a notification as the tray's balloon; clicking it opens `page`.
pub fn notify(title: &str, text: &str, page: &str) {
    let Some(t) = TRAY.get() else { return };
    t.pending.lock().push((title.into(), text.into()));
    *t.click_page.lock() = page.into();
    if !hwnd().0.is_null() {
        unsafe {
            let _ = PostMessageW(hwnd(), WM_NOTIFY_PENDING, WPARAM(0), LPARAM(0));
        }
    }
}

fn load_icon(name: &str, size: i32) -> HICON {
    // the icons ship with the page (app/ui); Windows loads them from a file
    let dir = crate::settings::data_dir().join("tray");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name);
    if let Some(bytes) =
        crate::server::ui_bytes(name).or_else(|| std::fs::read(std::env::current_exe().ok()?.with_file_name(name)).ok())
    {
        let _ = std::fs::write(&path, bytes);
    }
    let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        LoadImageW(None, PCWSTR(wide.as_ptr()), IMAGE_ICON, size, size, LR_LOADFROMFILE)
            .map(|h| HICON(h.0))
            .unwrap_or_default()
    }
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn nid(flags: windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd(),
        uID: 1,
        uFlags: flags,
        ..Default::default()
    }
}

impl Tray {
    fn status(&self) -> (usize, String) {
        let a = &self.app;
        if !a.settings.bool("enabled") {
            return (2, "CLIPCO — auto-record paused".into());
        }
        let mut r = a.rec.lock();
        let recording = r.session.as_mut().map_or(false, |s| s.running());
        if recording {
            return (
                1,
                format!(
                    "CLIPCO — recording{}",
                    r.champion().map(|c| format!(" ({c})")).unwrap_or_default()
                ),
            );
        }
        if let Some(n) = &r.skipped {
            return (0, format!("CLIPCO — not recording ({n})"));
        }
        if r.in_game {
            return (0, "CLIPCO — in game".into());
        }
        (0, "CLIPCO — waiting for a match".into())
    }
    fn add_icon(&self) {
        let (st, tip) = self.status();
        *self.state.lock() = (st, tip.clone());
        let mut n = nid(NIF_MESSAGE | NIF_ICON | NIF_TIP);
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = self.icons[st];
        copy_wide(&mut n.szTip, &tip);
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &n) }.as_bool();
        eprintln!("tray icon added: {ok}");
    }
    fn refresh(&self) {
        let (st, tip) = self.status();
        if *self.state.lock() == (st, tip.clone()) {
            return;
        }
        *self.state.lock() = (st, tip.clone());
        let mut n = nid(NIF_ICON | NIF_TIP);
        n.hIcon = self.icons[st];
        copy_wide(&mut n.szTip, &tip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &n);
        }
    }
    fn show_pending(&self) {
        let items = std::mem::take(&mut *self.pending.lock());
        if let Some((title, text)) = items.last() {
            // only the newest; Windows queues them anyway
            let mut n = nid(NIF_INFO);
            copy_wide(&mut n.szInfoTitle, &title.chars().take(63).collect::<String>());
            copy_wide(&mut n.szInfo, &text.chars().take(255).collect::<String>());
            n.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
            n.hBalloonIcon = self.big;
            let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) }.as_bool();
            eprintln!("notification {text:?} shown: {ok}");
        }
    }
    fn menu(&self) {
        let a = &self.app;
        let hotkey = a.settings.str("hotkey");
        let recording = a.rec.lock().session.as_mut().map_or(false, |s| s.running());
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let add = |flags: MENU_ITEM_FLAGS, id: u32, text: &str| {
                let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
                let _ = AppendMenuW(m, flags, id as usize, PCWSTR(w.as_ptr()));
            };
            add(MF_STRING, CMD_OPEN, "Open CLIPCO");
            add(MF_STRING, CMD_LIBRARY, "Library");
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            add(
                MF_STRING | if recording { MENU_ITEM_FLAGS(0) } else { MF_GRAYED },
                CMD_SAVE,
                &format!(
                    "Save clip now{}",
                    if hotkey.is_empty() {
                        String::new()
                    } else {
                        format!("\t{hotkey}")
                    }
                ),
            );
            add(
                MF_STRING
                    | if a.settings.bool("enabled") {
                        MENU_ITEM_FLAGS(0)
                    } else {
                        MF_CHECKED
                    },
                CMD_PAUSE,
                "Pause auto-record",
            );
            add(MF_STRING, CMD_FOLDER, "Open clips folder");
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            add(MF_STRING, CMD_QUIT, "Quit");
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd()); // so the menu closes when clicking elsewhere
            let cmd = TrackPopupMenu(
                m,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd(),
                None,
            );
            let _ = PostMessageW(hwnd(), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(m);
            if cmd.0 != 0 {
                self.command(cmd.0 as u32);
            }
        }
    }
    fn command(&self, cmd: u32) {
        let t = TRAY.get().unwrap();
        std::thread::spawn(move || match cmd {
            CMD_OPEN => (t.actions.open)(""),
            CMD_LIBRARY => (t.actions.open)("library"),
            CMD_SAVE => {
                t.app.save_manual();
            }
            CMD_PAUSE => {
                let mut m = serde_json::Map::new();
                m.insert("enabled".into(), serde_json::json!(!t.app.settings.bool("enabled")));
                t.app.apply_settings(&m);
            }
            CMD_FOLDER => (t.actions.folder)(),
            CMD_QUIT => (t.actions.quit)(),
            _ => {}
        });
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
    let created = *TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
    let Some(t) = TRAY.get() else {
        return DefWindowProcW(h, msg, wp, lp);
    };
    match msg {
        WM_TRAY => {
            match (lp.0 & 0xFFFF) as u32 {
                WM_LBUTTONUP => t.command(CMD_OPEN),
                WM_RBUTTONUP => t.menu(),
                NIN_BALLOONUSERCLICK => {
                    let page = t.click_page.lock().clone();
                    std::thread::spawn(move || (TRAY.get().unwrap().actions.open)(&page));
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            t.refresh();
            LRESULT(0)
        }
        WM_NOTIFY_PENDING => {
            t.show_pending();
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid(Default::default()));
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m == created => {
            t.add_icon();
            LRESULT(0)
        } // Explorer restarted: put the icon back
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// Start the tray on its own thread (its own message loop).
pub fn start(app: Arc<App>, actions: Actions) {
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || unsafe {
            let icons = [
                load_icon("tray_idle.ico", 16),
                load_icon("tray_rec.ico", 16),
                load_icon("tray_paused.ico", 16),
            ];
            let big = load_icon("icon.ico", 32);
            let _ = TRAY.set(Tray {
                app,
                actions,
                icons,
                big,
                state: Mutex::new((9, String::new())),
                pending: Mutex::new(vec![]),
                click_page: Mutex::new("library".into()),
            });
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: hinst.into(),
                lpszClassName: w!("ClipcoTray"),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                eprintln!("tray: RegisterClassW failed: {:?}", windows::core::Error::from_win32());
            }
            let h = match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("ClipcoTray"),
                w!("CLIPCO"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                hinst,
                None,
            ) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("tray: CreateWindowExW failed: {e}");
                    return;
                }
            };
            HWND_.store(h.0 as isize, Ordering::SeqCst);
            TRAY.get().unwrap().add_icon();
            SetTimer(h, 1, 1000, None);
            if !TRAY.get().unwrap().pending.lock().is_empty() {
                let _ = PostMessageW(h, WM_NOTIFY_PENDING, WPARAM(0), LPARAM(0));
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok();
}

/// Take the icon away (quitting).
pub fn stop() {
    if !hwnd().0.is_null() {
        unsafe {
            let _ = PostMessageW(hwnd(), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
