// CLIPCO in Rust: the same app and page, with a Tauri window and a Rust backend instead of Python.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "512"]
#![warn(clippy::undocumented_unsafe_blocks)]
#![warn(unsafe_op_in_unsafe_fn)]

mod addons;
mod audio;
mod capture;
mod core;
mod ddragon;
mod edit;
mod exports;
mod extras;
mod highlights;
mod hotkey;
mod lcu;
mod library;
mod live;
mod recorder;
mod server;
mod settings;
mod smart;
mod supporters;
mod tray;
mod updater;
mod usage;
mod vision;
mod voice;
mod window;
mod winutil;

use std::sync::Arc;
use tauri::{Manager, RunEvent};

pub const UPDATE_REPO: &str = "CICO224/lolscreenrecord";

/// The installer waits for this to go away before updating (AppMutex=ClipcoSingleInstance), as with the
/// Python app.
fn hold_instance_mutex() {
    use windows::core::w;
    // SAFETY: `w!("ClipcoSingleInstance")` is a static NUL-terminated UTF-16 string and
    // `None` passes default security attributes. The returned mutex handle is intentionally
    // kept open for the lifetime of the process so the installer's AppMutex detects it.
    unsafe {
        let _ = windows::Win32::System::Threading::CreateMutexW(None, false, w!("ClipcoSingleInstance"));
    }
}

/// Messages go to %LOCALAPPDATA%\CLIPCO\app.log (a release build has no console); kept under 1 MB.
fn log_to_file() {
    if cfg!(debug_assertions) {
        return;
    }
    let dir = settings::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("app.log");
    if path.metadata().is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::rename(&path, dir.join("app.log.1"));
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::os::windows::io::IntoRawHandle;
        let h = windows::Win32::Foundation::HANDLE(f.into_raw_handle());
        // SAFETY: `h` is a valid owned OS file handle obtained from `into_raw_handle()`.
        // On success, ownership is intentionally retained by the process's `STD_ERROR_HANDLE`
        // for the lifetime of the process; on failure, we close `h` once to avoid leaking it.
        unsafe {
            if windows::Win32::System::Console::SetStdHandle(windows::Win32::System::Console::STD_ERROR_HANDLE, h)
                .is_err()
            {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
        eprintln!("--- CLIPCO {} (Rust) starting", settings::VERSION);
    }
}

fn main() {
    log_to_file();
    hold_instance_mutex();
    let port: u16 = std::env::var("LOLREC_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(47321);
    let background = std::env::args().any(|a| a == "--background");

    let mut builder = tauri::Builder::default();
    if std::env::var("LOLREC_PORT").is_err() {
        // (a test copy on its own port runs alongside)
        // a second CLIPCO.exe just opens this one's window
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            window::open(app, "")
        }));
    }
    builder
        .invoke_handler(tauri::generate_handler![
            window::win_minimize,
            window::win_close,
            window::win_is_zoomed,
            window::win_zoom,
            window::win_fullscreen,
            window::win_drag,
            window::win_bounds,
            window::win_set_bounds
        ])
        .setup(move |app| {
            // CLIPCO's own songs: next to the installed app, or in the source tree while developing
            let music = app
                .path()
                .resource_dir()
                .map(|d| d.join("music"))
                .ok()
                .filter(|d| d.is_dir())
                .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("music"));
            let core = core::App::new(music);
            let core_for_tray = core.clone();
            app.manage(core.clone());
            let h = app.handle().clone();
            let _ = core.close_window_hook.set(Box::new(move || window::close(&h)));
            let h = app.handle().clone();
            let _ = core.quit_hook.set(Box::new(move || h.exit(0))); // (an update: the installer restarts CLIPCO)
            let h = app.handle().clone();
            let _ = core
                .window_open_hook
                .set(Box::new(move || h.get_webview_window("main").is_some()));
            core.start(); // watch for games and record them
            app.manage(window::Port(port));

            // the server is listening before the window asks it for the page
            let listener = std::net::TcpListener::bind(("127.0.0.1", port))
                .map_err(|e| format!("port {port} is in use (is CLIPCO already running?): {e}"))?;
            listener.set_nonblocking(true)?;
            let handle = app.handle().clone();
            let quit: server::QuitFn = {
                let c = core.clone();
                Arc::new(move || {
                    window::close(&handle);
                    c.shutdown();
                    tray::stop();
                    handle.exit(0)
                })
            }; // finish saving first
            tauri::async_runtime::spawn(async move {
                if let Err(e) = server::serve(core, listener, quit).await {
                    eprintln!("server stopped: {e}");
                }
            });

            // the tray, as in the Python app: status icon, menu, notifications
            let (h1, h2) = (app.handle().clone(), app.handle().clone());
            let lib_core = core_for_tray.clone();
            let quit_core = core_for_tray.clone();
            tray::start(
                core_for_tray,
                tray::Actions {
                    open: Box::new(move |page| window::open(&h1, page)),
                    folder: Box::new(move || {
                        let lib = lib_core.library();
                        let _ = std::fs::create_dir_all(&lib.folder);
                        winutil::reveal(&lib.folder, None);
                    }),
                    quit: Box::new(move || {
                        window::close(&h2);
                        quit_core.shutdown();
                        tray::stop();
                        h2.exit(0)
                    }), // finish saving first
                },
            );

            if !background {
                window::open(app.handle(), "");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_or_else(
            |e| eprintln!("CLIPCO couldn't start: {e}"),
            |app| {
                app.run(|_app, event| {
                    // closing the window keeps CLIPCO running in the tray; only Quit ends it
                    if let RunEvent::ExitRequested { api, code: None, .. } = event {
                        api.prevent_exit();
                    }
                });
            },
        );
}
