// CLIPCO in Rust: the same app and page, with a Tauri window and a Rust backend instead of Python.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "512"]

mod audio;
mod capture;
mod core;
mod ddragon;
mod addons;
mod edit;
mod exports;
mod extras;
mod updater;
mod vision;
mod voice;
mod lcu;
mod smart;
mod highlights;
mod hotkey;
mod library;
mod live;
mod recorder;
mod server;
mod settings;
mod usage;
mod window;
mod winutil;

use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, RunEvent};

pub const UPDATE_REPO: &str = "CICO224/lolscreenrecord";

/// The installer waits for this to go away before updating (AppMutex=ClipcoSingleInstance), as with the
/// Python app.
fn hold_instance_mutex() {
    use windows::core::w;
    unsafe { let _ = windows::Win32::System::Threading::CreateMutexW(None, false, w!("ClipcoSingleInstance")); }
}

/// Messages go to %LOCALAPPDATA%\CLIPCO\app.log (a release build has no console); kept under 1 MB.
fn log_to_file() {
    if cfg!(debug_assertions) { return; }
    let dir = settings::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("app.log");
    if path.metadata().map_or(false, |m| m.len() > 1_000_000) { let _ = std::fs::rename(&path, dir.join("app.log.1")); }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::os::windows::io::IntoRawHandle;
        let h = f.into_raw_handle();
        unsafe { let _ = windows::Win32::System::Console::SetStdHandle(windows::Win32::System::Console::STD_ERROR_HANDLE, windows::Win32::Foundation::HANDLE(h)); }
        eprintln!("--- CLIPCO {} (Rust) starting", settings::VERSION);
    }
}

fn main() {
    log_to_file();
    hold_instance_mutex();
    let port: u16 = std::env::var("LOLREC_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(47321);
    let background = std::env::args().any(|a| a == "--background");

    tauri::Builder::default()
        // a second CLIPCO.exe just opens this one's window
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| window::open(app)))
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            window::win_minimize, window::win_close, window::win_is_zoomed, window::win_zoom,
            window::win_fullscreen, window::win_drag, window::win_bounds, window::win_set_bounds])
        .setup(move |app| {
            // CLIPCO's own songs: next to the installed app, or in the source tree while developing
            let music = app.path().resource_dir().map(|d| d.join("music")).ok().filter(|d| d.is_dir())
                .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lolrec/music"));
            let core = core::App::new(music);
            app.manage(core.clone());
            { // Windows notifications ("Saved: Triple kill", "Your highlight video is ready")
                use tauri_plugin_notification::NotificationExt;
                let h = app.handle().clone();
                let _ = core.notify_hook.set(Box::new(move |title: &str, body: &str| { let _ = h.notification().builder().title(title).body(body).show(); }));
            }
            let h = app.handle().clone();
            let _ = core.quit_hook.set(Box::new(move || h.exit(0))); // (an update: the installer restarts CLIPCO)
            let h = app.handle().clone();
            let _ = core.window_open_hook.set(Box::new(move || h.get_webview_window("main").is_some()));
            core.start(); // watch for games and record them
            app.manage(window::Port(port));

            // the server is listening before the window asks it for the page
            let listener = std::net::TcpListener::bind(("127.0.0.1", port))
                .map_err(|e| format!("port {port} is in use (is CLIPCO already running?): {e}"))?;
            listener.set_nonblocking(true)?;
            let handle = app.handle().clone();
            let quit: server::QuitFn = { let c = core.clone(); Arc::new(move || { c.shutdown(); handle.exit(0) }) }; // finish saving first
            tauri::async_runtime::spawn(async move {
                if let Err(e) = server::serve(core, listener, quit).await { eprintln!("server stopped: {e}"); }
            });

            let open = MenuItem::with_id(app, "open", "Open CLIPCO", true, None::<&str>)?;
            let folder = MenuItem::with_id(app, "folder", "Open clips folder", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit CLIPCO", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &folder, &quit])?;
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().cloned().expect("icon"))
                .tooltip("CLIPCO")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "open" => window::open(app),
                    "folder" => {
                        let lib = app.state::<Arc<core::App>>().library();
                        let _ = std::fs::create_dir_all(&lib.folder);
                        winutil::reveal(&lib.folder, None);
                    }
                    "quit" => { // finish saving first, off the UI thread
                        let (c, h) = (app.state::<Arc<core::App>>().inner().clone(), app.clone());
                        std::thread::spawn(move || { c.shutdown(); h.exit(0) });
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        window::open(tray.app_handle());
                    }
                })
                .build(app)?;

            if !background { window::open(app.handle()); }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("CLIPCO couldn't start")
        .run(|_app, event| {
            // closing the window keeps CLIPCO running in the tray; only Quit ends it
            if let RunEvent::ExitRequested { api, code: None, .. } = event { api.prevent_exit(); }
        });
}
