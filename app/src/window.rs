//! CLIPCO's window: frameless, with the page's own title bar. Tauri (tao) keeps the real Windows
//! frame under the hood, so maximize stays above the taskbar, Snap and the resize edges work, and
//! fullscreen is Windows' own. The page still calls `window.pywebview.api.*` (from the Python
//! version); a small script maps those calls to the commands below.

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub struct Port(pub u16);

const SHIM: &str = r#"
(() => {
  const inv = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args || {});
  window.pywebview = { api: {
    minimize: () => inv('win_minimize'), zoom: () => inv('win_zoom'), close: () => inv('win_close'),
    is_zoomed: () => inv('win_is_zoomed'), fullscreen: on => inv('win_fullscreen', { on: !!on }),
    bounds: () => inv('win_bounds'), set_bounds: (x, y, w, h) => inv('win_set_bounds', { x, y, w, h }),
  } };
  // drag the window by anything the page marks .drag (its title bar, the sidebar header)
  document.addEventListener('mousedown', e => {
    if (e.button === 0 && e.detail === 1 && e.target.classList && e.target.classList.contains('drag')) inv('win_drag');
  });
})();
"#;

fn main_window(app: &AppHandle) -> Option<WebviewWindow> { app.get_webview_window("main") }

/// Open the window (or bring it to the front).
pub fn open(app: &AppHandle) {
    if let Some(w) = main_window(app) {
        let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus();
        return;
    }
    let port = app.state::<Port>().0;
    let url = format!("http://127.0.0.1:{port}/").parse().expect("url");
    let dark = app.state::<std::sync::Arc<crate::core::App>>().settings.str("appearance");
    let theme = match dark.as_str() { "dark" => Some(Theme::Dark), "light" => Some(Theme::Light), _ => None };
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        .title("CLIPCO")
        .inner_size(1120.0, 760.0)
        .min_inner_size(860.0, 560.0)
        .center()
        .decorations(false)
        .shadow(true)
        .theme(theme)
        .initialization_script(SHIM)
        .build();
    if let Err(e) = built { eprintln!("couldn't open the window: {e}"); }
}

#[tauri::command]
pub fn win_minimize(window: WebviewWindow) { let _ = window.minimize(); }

#[tauri::command]
pub fn win_close(window: WebviewWindow) { let _ = window.destroy(); } // the app keeps running in the tray

#[tauri::command]
pub fn win_is_zoomed(window: WebviewWindow) -> bool { window.is_maximized().unwrap_or(false) }

#[tauri::command]
pub fn win_zoom(window: WebviewWindow) -> bool {
    if window.is_maximized().unwrap_or(false) { let _ = window.unmaximize(); false } else { let _ = window.maximize(); true }
}

#[tauri::command]
pub fn win_fullscreen(window: WebviewWindow, on: bool) -> bool { let _ = window.set_fullscreen(on); on }

#[tauri::command]
pub fn win_drag(window: WebviewWindow) { let _ = window.start_dragging(); }

#[tauri::command]
pub fn win_bounds(window: WebviewWindow) -> [i32; 4] {
    let p = window.outer_position().unwrap_or_default();
    let s = window.outer_size().unwrap_or_default();
    [p.x, p.y, s.width as i32, s.height as i32]
}

#[tauri::command]
pub fn win_set_bounds(window: WebviewWindow, x: f64, y: f64, w: f64, h: f64) {
    let _ = window.set_position(PhysicalPosition::new(x as i32, y as i32));
    let _ = window.set_size(PhysicalSize::new(w.max(860.0) as u32, h.max(560.0) as u32));
}
