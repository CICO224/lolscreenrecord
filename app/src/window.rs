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
    backdrop: (style, dark, on) => inv('win_backdrop', { style, dark: !!dark, on: !!on }),
  } };
  // drag the window by anything the page marks .drag (its title bar, the sidebar header)
  document.addEventListener('mousedown', e => {
    if (e.button === 0 && e.detail === 1 && e.target.classList && e.target.classList.contains('drag')) inv('win_drag');
  });
})();
"#;

fn main_window(app: &AppHandle) -> Option<WebviewWindow> { app.get_webview_window("main") }

/// Whether the open window was made see-through, so Windows' material can show behind the page.
static SEE_THROUGH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Windows 11 (build 22000 or later): the only Windows with Mica.
fn material_supported() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok().and_then(|b| b.trim().parse::<u32>().ok()).map_or(false, |b| b >= 22000)
}

/// The window material the page gets (Settings › Appearance › Window material): Mica with the
/// Windows style, Acrylic with macOS, "none" when it's off or the window can't show it.
pub fn backdrop_kind(style: &str, on: bool) -> &'static str {
    if !on || !SEE_THROUGH.load(std::sync::atomic::Ordering::Relaxed) { return "none"; }
    if style == "windows" { "mica" } else { "acrylic" }
}

/// Put the material (or none) behind the page, and match the window's dark mode to the page's.
pub fn apply_backdrop(w: &WebviewWindow, style: &str, dark: bool, on: bool) -> &'static str {
    use tauri::window::{Color, Effect, EffectsBuilder};
    let kind = backdrop_kind(style, on);
    if let Ok(h) = w.hwnd() {
        use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
        use windows::Win32::UI::Controls::MARGINS;
        let hwnd = windows::Win32::Foundation::HWND(h.0 as _);
        let dk = dark as i32;
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dk as *const _ as _, 4);
            // a frameless window with a shadow keeps Windows' frame outside the page: the material only
            // shows inside the page once the frame is stretched over all of it
            if kind != "none" {
                let all = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &all);
            }
        }
    }
    let effects = match kind {
        "mica" => Some(EffectsBuilder::new().effect(if dark { Effect::MicaDark } else { Effect::MicaLight }).build()),
        "acrylic" => Some(EffectsBuilder::new().effect(Effect::Acrylic)
            .color(if dark { Color(28, 28, 30, 140) } else { Color(245, 245, 247, 150) }).build()),
        _ => None,
    };
    if w.set_effects(effects).is_err() { return "none"; }
    kind
}

#[tauri::command]
pub fn win_backdrop(window: WebviewWindow, style: String, dark: bool, on: bool) -> &'static str { apply_backdrop(&window, &style, dark, on) }

fn place_file() -> std::path::PathBuf { crate::settings::data_dir().join("window-place.json") }

/// Where the window was when it closed (the same file the Python app keeps): its visible rect in physical
/// pixels, and whether it was maximized. Only if that spot is still on a screen.
fn load_place() -> Option<([i32; 4], bool)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONULL};
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(place_file()).ok()?).ok()?;
    let r: Vec<i32> = v["rect"].as_array()?.iter().filter_map(|x| x.as_i64().map(|n| n as i32)).collect();
    let [x, y, w, h] = <[i32; 4]>::try_from(r).ok()?;
    if w < 400 || h < 300 { return None; }
    unsafe {
        let mon = MonitorFromRect(&RECT { left: x, top: y, right: x + w, bottom: y + h }, MONITOR_DEFAULTTONULL);
        if mon.0.is_null() { return None; }
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork; // keep the title bar on screen and the window no bigger than the screen
        let (w, h) = (w.min(wa.right - wa.left), h.min(wa.bottom - wa.top));
        Some(([x.clamp(wa.left, wa.right - w), y.clamp(wa.top, wa.bottom - h), w, h], v["zoomed"] == true))
    }
}

/// Remember where the window is (called as it closes).
pub fn save_place(w: &WebviewWindow) {
    if w.is_minimized().unwrap_or(false) { return; }
    let zoomed = w.is_maximized().unwrap_or(false);
    let (pos, size) = match place_normal(w) { Some(r) => r, None => return };
    let body = serde_json::json!({"rect": [pos.0, pos.1, size.0, size.1], "zoomed": zoomed, "dpi": (w.scale_factor().unwrap_or(1.0) * 96.0).round() as i64});
    let _ = std::fs::write(place_file(), body.to_string());
}

/// The window's visible rect when not maximized (Windows keeps it while maximized).
fn place_normal(w: &WebviewWindow) -> Option<((i32, i32), (i32, i32))> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
    let hwnd = windows::Win32::Foundation::HWND(w.hwnd().ok()?.0 as _); // (Tauri uses another version of the windows crate)
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(hwnd, &mut wp).ok()?; }
    let r = wp.rcNormalPosition; // (workspace coordinates; the same as the screen's with the taskbar at the bottom)
    // the frame Windows keeps around a frameless window for resizing is invisible: leave it out
    let (outer, inner) = (w.outer_size().ok()?, w.inner_size().ok()?);
    let (bx, by) = (((outer.width as i32 - inner.width as i32) / 2).max(0), (outer.height as i32 - inner.height as i32).max(0));
    Some(((r.left + bx, r.top), (r.right - r.left - 2 * bx, r.bottom - r.top - by)))
}

/// Open the window (or bring it to the front), on `page` ("" = where it opens anyway).
pub fn open(app: &AppHandle, page: &str) {
    let core = app.state::<std::sync::Arc<crate::core::App>>().inner().clone();
    if let Some(w) = main_window(app) {
        if !page.is_empty() { core.navigate(page); }
        // (not set_focus: Tauri's falls back to simulating an Alt key press; CLIPCO never simulates input)
        let _ = w.unminimize(); let _ = w.show();
        if let Ok(h) = w.hwnd() { crate::winutil::force_foreground(h.0 as isize); }
        return;
    }
    let port = app.state::<Port>().0;
    let url: tauri::Url = format!("http://127.0.0.1:{port}/{}", if page.is_empty() { String::new() } else { format!("#{page}") }).parse().expect("url");
    let look = core.settings.str("appearance");
    let dark = look == "dark" || (look == "auto" && windows_dark());
    let theme = match look.as_str() { "dark" => Some(Theme::Dark), "light" => Some(Theme::Light), _ => None };
    let place = load_place();
    let no_gpu = !core.settings.bool("window_gpu");
    // see-through only when the material is on (and drawn on the GPU), so with it off the window is as before
    let material = core.settings.bool("window_material") && !no_gpu && material_supported();
    SEE_THROUGH.store(material, std::sync::atomic::Ordering::Relaxed);
    match build(app, url.clone(), dark, theme, place.is_none(), no_gpu, material).or_else(|e| {
        // WebView2 can refuse other settings while its last window's processes are still closing: plain window
        eprintln!("couldn't open the window ({e}), trying again");
        SEE_THROUGH.store(false, std::sync::atomic::Ordering::Relaxed);
        build(app, url, dark, theme, place.is_none(), false, false)
    }) {
        Ok(w) => {
            if let Some(([x, y, ww, hh], zoomed)) = place {
                let (outer, inner) = (w.outer_size().unwrap_or_default(), w.inner_size().unwrap_or_default());
                let bx = ((outer.width as i32 - inner.width as i32) / 2).max(0);
                let _ = w.set_size(PhysicalSize::new(ww.max(1) as u32, hh.max(1) as u32));
                let _ = w.set_position(PhysicalPosition::new(x - bx, y));
                if zoomed { let _ = w.maximize(); }
            }
            if let Ok(h) = w.hwnd() { // Windows 11's rounded corners and dark title area, as the Python window had
                use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE};
                let hwnd = windows::Win32::Foundation::HWND(h.0 as _);
                let (round, dk) = (2i32, dark as i32);
                unsafe {
                    let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
                    let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dk as *const _ as _, 4);
                }
            }
            if SEE_THROUGH.load(std::sync::atomic::Ordering::Relaxed) {
                let s = &core.settings;
                let style = match s.str("ui_style").as_str() { "mac" | "windows" => s.str("ui_style"), _ => s.str("window_controls") };
                apply_backdrop(&w, &style, dark, true);
            }
            let _ = w.show();
            if let Ok(h) = w.hwnd() { crate::winutil::force_foreground(h.0 as isize); } // in front, as you asked for it
            let ww = w.clone();
            w.on_window_event(move |e| if let tauri::WindowEvent::CloseRequested { .. } = e { save_place(&ww); });
        }
        Err(e) => eprintln!("couldn't open the window: {e}"),
    }
}

fn build(app: &AppHandle, url: tauri::Url, dark: bool, theme: Option<Theme>, center: bool, no_gpu: bool, see_through: bool) -> tauri::Result<WebviewWindow> {
    let mut b = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        // the same WebView2 profile as the Python app, so the page's remembered choices (folds, views,
        // the last Settings pane...) carry over
        .data_directory(crate::settings::data_dir().join("webview"))
        .title("CLIPCO")
        .inner_size(1120.0, 760.0)
        .min_inner_size(860.0, 560.0)
        .decorations(false)
        .shadow(true)
        .visible(false) // shown once it's in place (no jump)
        .theme(theme)
        .background_color(match (see_through, dark) {
            (true, _) => tauri::window::Color(0, 0, 0, 0),
            (false, true) => tauri::window::Color(0x1e, 0x1e, 0x1e, 255),
            (false, false) => tauri::window::Color(0xf5, 0xf5, 0xf7, 255),
        })
        .transparent(see_through)
        .initialization_script(SHIM);
    if no_gpu { b = b.additional_browser_args("--disable-gpu --disable-gpu-compositing"); } // Graphics acceleration off
    if center { b = b.center(); }
    b.build()
}

fn windows_dark() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme")).map_or(false, |v| v == 0)
}

/// Close the window (keep running in the tray), remembering where it was.
pub fn close(app: &AppHandle) {
    if let Some(w) = main_window(app) { save_place(&w); let _ = w.destroy(); }
}

#[tauri::command]
pub fn win_minimize(window: WebviewWindow) { let _ = window.minimize(); }

#[tauri::command]
pub fn win_close(window: WebviewWindow) { save_place(&window); let _ = window.destroy(); } // the app keeps running in the tray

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
    // bounds() gives the outer size (with Windows' invisible frame); set_size takes the inner one
    let (outer, inner) = (window.outer_size().unwrap_or_default(), window.inner_size().unwrap_or_default());
    let (dw, dh) = (outer.width.saturating_sub(inner.width) as f64, outer.height.saturating_sub(inner.height) as f64);
    let _ = window.set_position(PhysicalPosition::new(x as i32, y as i32));
    let _ = window.set_size(PhysicalSize::new((w - dw).max(860.0) as u32, (h - dh).max(560.0) as u32));
}
