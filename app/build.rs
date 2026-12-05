// The page is served by CLIPCO's own server (127.0.0.1), so its window commands are declared here
// and allowed for that origin in capabilities/default.json.
const COMMANDS: &[&str] = &[
    "win_minimize",
    "win_close",
    "win_is_zoomed",
    "win_zoom",
    "win_fullscreen",
    "win_drag",
    "win_bounds",
    "win_set_bounds",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
