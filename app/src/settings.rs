//! Settings in %APPDATA%\CLIPCO\settings.json: the same file and rules as the Python app,
//! so switching between the two keeps every choice.

use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const APP_NAME: &str = "CLIPCO";
pub const LEGACY_NAME: &str = "Cicora";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(home)
        .join("CLIPCO")
}
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(home)
        .join("CLIPCO")
}
fn home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_output() -> String {
    let main = home().join("Videos").join(APP_NAME);
    let legacy = home().join("Videos").join(LEGACY_NAME);
    let p = if legacy.is_dir() && !main.is_dir() {
        legacy
    } else {
        main
    };
    p.to_string_lossy().into_owned()
}

/// Every setting and its default (the type of the default is the type of the setting).
pub fn defaults() -> &'static Map<String, Value> {
    static D: OnceLock<Map<String, Value>> = OnceLock::new();
    D.get_or_init(|| {
        let v = json!({
            "enabled": true, "keep_games": "auto",
            "rec_full": true, "rec_clips": true, "rec_auto": true, "mode": "editor",
            "rec_q_solo": true, "rec_q_flex": true, "rec_q_normal": true, "rec_q_aram": true, "rec_q_arena": true,
            "rec_q_custom": true, "rec_q_other": true,
            "sensitivity": "balanced",
            "clip_kills": true, "clip_fights": true, "clip_objectives": true, "clip_escapes": true,
            "clip_assists": false, "clip_deaths": false, "highlight_reel": true,
            "smart_sensitivity": "balanced",
            "smart_kills": true, "smart_fights": true, "smart_objectives": true, "smart_escapes": true,
            "smart_assists": false, "smart_deaths": false,
            "smart_length": 120, "smart_tight": true, "smart_beat": true,
            "learn": true, "weekly": true, "vision": false,
            "pre_seconds": 15, "post_seconds": 5, "manual_seconds": 30,
            "quality": "standard", "fps": 30, "encoder": "auto", "monitor": 0, "show_cursor": true,
            "capture_target": "game", "game_audio": true, "game_volume": 100, "audio_source": "game",
            "microphone": "", "hotkey": "Alt+F10", "voice_clip": false, "voice_mic": "",
            "output_dir": "", "storage_limit_gb": 20, "storage_full": "ask",
            "editor_keys": "", "editor_music": "", "editor_music_volume": 60, "editor_game_volume": 70,
            "editor_rank": true, "auto_delete_days": 0, "launch_at_login": false, "close_in_game": false,
            "window_gpu": true, "appearance": "auto", "density": "comfortable", "region": "auto",
            "accent": "blue", "window_controls": "mac", "auto_update": true, "notifications": true,
            "sound_on_save": true, "update_channel": "stable", "onboarded": false
        });
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    })
}

fn choices(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        "mode" => &["editor", "clips"],
        "keep_games" => &["auto", "ask"],
        "storage_full" => &["ask", "oldest", "biggest", "clips"],
        "sensitivity" | "smart_sensitivity" => &["best", "balanced", "everything"],
        "smart_length" => &["0", "30", "60", "120"],
        "capture_target" => &["game", "screen"],
        "audio_source" => &["game", "system"],
        "appearance" => &["auto", "light", "dark"],
        "density" => &["comfortable", "compact"],
        "window_controls" => &["mac", "windows"],
        "region" => &[
            "auto", "na", "euw", "eune", "kr", "jp", "br", "lan", "las", "oce", "tr", "ru", "ph", "sg", "th", "tw",
            "vn", "me",
        ],
        "accent" => &["blue", "purple", "pink", "red", "orange", "yellow", "green", "graphite"],
        "quality" => &["low", "standard", "high"],
        "fps" => &["30", "60"],
        "update_channel" => &["stable", "beta"],
        _ => return None,
    })
}

fn range(key: &str) -> Option<(i64, i64)> {
    Some(match key {
        "pre_seconds" => (3, 60),
        "post_seconds" => (1, 20),
        "manual_seconds" => (10, 120),
        "storage_limit_gb" => (0, 2000),
        "monitor" => (0, 16),
        "auto_delete_days" => (0, 365),
        "game_volume" => (25, 400),
        "editor_music_volume" => (0, 100),
        "editor_game_volume" => (0, 100),
        _ => return None,
    })
}

fn valid_keys(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    match serde_json::from_str::<Value>(value) {
        Ok(Value::Object(m)) => {
            value.len() <= 2000
                && m.len() <= 40
                && m.iter()
                    .all(|(k, v)| k.len() <= 20 && v.as_str().is_some_and(|s| s.len() <= 20))
        }
        _ => false,
    }
}

fn hex_color(s: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    // infallible: valid constant regex literal
    R.get_or_init(|| Regex::new(r"^#[0-9a-fA-F]{6}$").unwrap()).is_match(s)
}

pub struct Settings {
    path: PathBuf,
    data: Mutex<Map<String, Value>>,
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(config_dir().join("settings.json"))
    }

    pub fn load_from(path: PathBuf) -> Self {
        Self::load_from_with_version(path, VERSION)
    }

    fn load_from_with_version(path: PathBuf, version: &str) -> Self {
        let mut data = defaults().clone();
        let stored: Option<Map<String, Value>> = std::fs::read_to_string(&path)
            .ok()
            // (a file saved by Notepad or PowerShell can start with a BOM: read it anyway, never reset to defaults)
            .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
            .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None });
        if let Some(st) = &stored {
            for (k, v) in st {
                if data.contains_key(k) {
                    data.insert(k.clone(), v.clone());
                }
            }
        }
        let has = |k: &str| stored.as_ref().is_some_and(|s| s.contains_key(k));
        let nonempty = stored.as_ref().is_some_and(|s| !s.is_empty());
        if matches!(data["mode"].as_str(), Some("full") | Some("both")) {
            data.insert("mode".into(), json!("editor"));
        }
        if nonempty && !has("rec_full") {
            // the old single choice
            let full = data["mode"].as_str() != Some("clips");
            data.insert("rec_full".into(), json!(full));
            data.insert("rec_clips".into(), json!(!full));
            data.insert("rec_auto".into(), json!(!full));
        }
        let full = data["rec_full"].as_bool().unwrap_or(true);
        data.insert("mode".into(), json!(if full { "editor" } else { "clips" }));
        if nonempty && !has("onboarded") {
            data.insert("onboarded".into(), json!(true));
        }
        if !has("update_channel") && version.contains("-beta") {
            data.insert("update_channel".into(), json!("beta"));
        }
        if nonempty {
            for k in [
                "sensitivity",
                "kills",
                "fights",
                "objectives",
                "escapes",
                "assists",
                "deaths",
            ] {
                let (src, dst) = if k == "sensitivity" {
                    (k.to_string(), format!("smart_{k}"))
                } else {
                    (format!("clip_{k}"), format!("smart_{k}"))
                };
                if !has(&dst) {
                    let v = data[&src].clone();
                    data.insert(dst, v);
                }
            }
        }
        if data["output_dir"].as_str().is_none_or(str::is_empty) {
            data.insert("output_dir".into(), json!(default_output()));
        }
        data.insert("launch_at_login".into(), json!(crate::winutil::get_launch_at_login()));
        Settings {
            path,
            data: Mutex::new(data),
        }
    }

    pub fn get(&self, key: &str) -> Value {
        self.data.lock().get(key).cloned().unwrap_or(Value::Null)
    }
    pub fn str(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or_default().to_string()
    }
    pub fn int(&self, key: &str) -> i64 {
        self.get(key).as_i64().unwrap_or_default()
    }
    pub fn bool(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or_default()
    }
    pub fn all(&self) -> Map<String, Value> {
        self.data.lock().clone()
    }
    pub fn output_dir(&self) -> PathBuf {
        PathBuf::from(self.str("output_dir"))
    }

    /// Validate and apply changes; returns what actually changed (same rules as the Python app).
    pub fn update(&self, changes: &Map<String, Value>) -> Map<String, Value> {
        let mut applied = Map::new();
        {
            let mut data = self.data.lock();
            for (key, value) in changes {
                let Some(default) = defaults().get(key) else { continue };
                let value = match default {
                    Value::Bool(_) => json!(truthy(value)),
                    Value::Number(_) => match as_int(value) {
                        Some(n) => json!(n),
                        None => continue,
                    },
                    _ => json!(match value {
                        Value::String(s) => s.clone(),
                        Value::Null => continue,
                        v => v.to_string(),
                    }),
                };
                let as_text = match &value {
                    Value::String(s) => s.clone(),
                    v => v.to_string(),
                };
                if let Some(ch) = choices(key) {
                    if !ch.contains(&as_text.as_str()) && !(key == "accent" && hex_color(&as_text)) {
                        continue;
                    }
                }
                let mut value = value;
                if let Some((lo, hi)) = range(key) {
                    value = json!(value.as_i64().unwrap_or(lo).clamp(lo, hi));
                }
                if key == "editor_keys" && !valid_keys(&as_text) {
                    continue;
                }
                if (key == "editor_music" || key == "voice_mic") && as_text.len() > 200 {
                    continue;
                }
                if key == "mode" {
                    let full = as_text == "editor";
                    for (k, v) in [("rec_full", full), ("rec_clips", true), ("rec_auto", !full)] {
                        if data[k] != json!(v) {
                            data.insert(k.into(), json!(v));
                            applied.insert(k.into(), json!(v));
                        }
                    }
                }
                if key == "output_dir" {
                    // a folder path as text, and a whole one (C:\... or \\server\...): never a number or "videos"
                    if !value.is_string() || !changes[key].is_string() {
                        continue;
                    }
                    if as_text.trim().is_empty() {
                        value = json!(default_output());
                    } else if !std::path::Path::new(as_text.trim()).is_absolute() {
                        continue;
                    }
                }
                if data[key] != value {
                    data.insert(key.clone(), value.clone());
                    applied.insert(key.clone(), value);
                }
            }
            let on = |d: &Map<String, Value>, k: &str| d[k].as_bool().unwrap_or(false);
            if !(on(&data, "rec_full") || on(&data, "rec_clips") || on(&data, "rec_auto")) {
                for k in ["rec_full", "rec_clips", "rec_auto"] {
                    if applied.contains_key(k) {
                        data.insert(k.into(), json!(true));
                        applied.remove(k);
                    }
                }
            }
            let mode = if on(&data, "rec_full") { "editor" } else { "clips" };
            if data["mode"] != json!(mode) {
                data.insert("mode".into(), json!(mode));
                applied.insert("mode".into(), json!(mode));
            }
            if !applied.is_empty() {
                save(&self.path, &data);
            }
        }
        if let Some(v) = applied.get("launch_at_login") {
            crate::winutil::set_launch_at_login(v.as_bool().unwrap_or(false));
        }
        applied
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Null => false,
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn as_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::Bool(b) => Some(*b as i64),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn save(path: &Path, data: &Map<String, Value>) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_string_pretty(data).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A fresh settings file for each test (they run at the same time: a random suffix could collide).
    fn tmp() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("clipco-set-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("settings.json")
    }

    #[test]
    fn validates_like_the_python_app() {
        let s = Settings::load_from(tmp());
        let ch = |v: Value| s.update(v.as_object().unwrap());
        assert!(ch(json!({"quality": "ultra"})).is_empty());
        assert_eq!(ch(json!({"pre_seconds": 500}))["pre_seconds"], json!(60));
        assert_eq!(ch(json!({"accent": "#12ab34"}))["accent"], json!("#12ab34"));
        assert!(ch(json!({"accent": "#12ab3"})).is_empty());
        assert_eq!(ch(json!({"fps": "60"}))["fps"], json!(60));
        ch(json!({"rec_full": false, "rec_clips": false, "rec_auto": false}));
        assert!(s.bool("rec_full") || s.bool("rec_clips") || s.bool("rec_auto"));
        assert!(ch(json!({"editor_keys": "{\"play\": 5}"})).is_empty());
        // the save folder: only a whole path, given as text
        assert!(ch(json!({"output_dir": 5})).is_empty());
        assert!(ch(json!({"output_dir": "videos"})).is_empty());
        assert!(ch(json!({"output_dir": r"..\x"})).is_empty());
        assert_eq!(ch(json!({"output_dir": r"D:\Clips"}))["output_dir"], json!(r"D:\Clips"));
    }

    #[test]
    fn a_bom_doesnt_reset_settings() {
        let p = tmp();
        std::fs::write(&p, "\u{feff}{\"output_dir\": \"D:\\\\LOL\", \"fps\": 60}").unwrap();
        let s = Settings::load_from(p);
        assert_eq!(s.str("output_dir"), r"D:\LOL");
        assert_eq!(s.int("fps"), 60);
    }

    #[test]
    fn old_files_carry_over() {
        let p = tmp();
        std::fs::write(&p, r#"{"mode": "clips", "sensitivity": "best"}"#).unwrap();
        let s = Settings::load_from(p);
        assert_eq!(
            (s.bool("rec_full"), s.bool("rec_clips"), s.bool("rec_auto")),
            (false, true, true)
        );
        assert!(s.bool("onboarded"));
        assert_eq!(s.str("smart_sensitivity"), "best");
    }

    #[test]
    fn smart_clipper_starts_from_your_clip_choices() {
        let p = tmp();
        std::fs::write(&p, r#"{"rec_full": true, "sensitivity": "best", "clip_kills": true, "clip_fights": false, "clip_deaths": true}"#).unwrap();
        let s = Settings::load_from(p);
        assert_eq!(
            (
                s.str("smart_sensitivity"),
                s.bool("smart_kills"),
                s.bool("smart_fights"),
                s.bool("smart_deaths")
            ),
            ("best".into(), true, false, true)
        );
        s.update(json!({"smart_fights": true}).as_object().unwrap());
        assert!(!s.bool("clip_fights"));
    }

    #[test]
    fn new_install_has_all_three_on_and_expected_defaults() {
        let s = Settings::load_from(tmp());
        assert!(s.bool("rec_full") && s.bool("rec_clips") && s.bool("rec_auto"));
        assert_eq!(s.str("mode"), "editor");
        assert!(!s.bool("onboarded"));
        assert_eq!(s.int("smart_length"), 120);
        assert!(!s.bool("smart_assists"));
        assert_eq!((s.bool("close_in_game"), s.bool("window_gpu")), (false, true));
    }

    #[test]
    fn old_choices_and_both_mode_carry_over() {
        let p1 = tmp();
        std::fs::write(&p1, r#"{"mode": "editor"}"#).unwrap();
        let s1 = Settings::load_from(p1);
        assert_eq!(
            (s1.bool("rec_full"), s1.bool("rec_clips"), s1.bool("rec_auto")),
            (true, false, false)
        );

        let p2 = tmp();
        std::fs::write(&p2, r#"{"mode": "clips"}"#).unwrap();
        let s2 = Settings::load_from(p2);
        assert_eq!(
            (s2.bool("rec_full"), s2.bool("rec_clips"), s2.bool("rec_auto")),
            (false, true, true)
        );
        assert_eq!(s2.str("mode"), "clips");

        let p3 = tmp();
        std::fs::write(&p3, r#"{"mode": "both"}"#).unwrap();
        let s3 = Settings::load_from(p3);
        assert_eq!(s3.str("mode"), "editor");
        s3.update(
            json!({"mode": "nonsense", "region": "../../x", "pre_seconds": 10_000})
                .as_object()
                .unwrap(),
        );
        assert_eq!(s3.str("mode"), "editor");
        assert_eq!(s3.str("region"), "auto");
        assert_eq!(s3.int("pre_seconds"), 60);
    }

    #[test]
    fn at_least_one_recording_mode_stays_on() {
        let s = Settings::load_from(tmp());
        s.update(json!({"rec_full": false, "rec_clips": false}).as_object().unwrap());
        assert_eq!(s.str("mode"), "clips");
        s.update(json!({"rec_auto": false}).as_object().unwrap());
        assert!(s.bool("rec_auto"));
    }

    #[test]
    fn editor_defaults_and_keys_validated() {
        let s = Settings::load_from(tmp());
        s.update(
            json!({"editor_music_volume": 500, "editor_game_volume": -3, "editor_rank": 0})
                .as_object()
                .unwrap(),
        );
        assert_eq!(
            (
                s.int("editor_music_volume"),
                s.int("editor_game_volume"),
                s.bool("editor_rank")
            ),
            (100, 0, false)
        );
        s.update(json!({"editor_music": "x".repeat(300)}).as_object().unwrap());
        assert_eq!(s.str("editor_music"), "");

        let valid = r#"{"play": "k", "del": ""}"#;
        assert_eq!(
            s.update(json!({"editor_keys": valid}).as_object().unwrap())["editor_keys"],
            json!(valid)
        );
        let long_val = format!("{{\"play\": \"{}\"}}", "x".repeat(30));
        for bad in ["nope", "[1]", r#"{"play": 5}"#, &long_val] {
            assert!(
                s.update(json!({"editor_keys": bad}).as_object().unwrap()).is_empty(),
                "{bad}"
            );
        }
        assert_eq!(
            s.update(json!({"storage_full": "biggest"}).as_object().unwrap())["storage_full"],
            json!("biggest")
        );
        assert!(s
            .update(json!({"storage_full": "everything"}).as_object().unwrap())
            .is_empty());
    }

    #[test]
    fn first_run_and_update_channel() {
        assert!(!Settings::load_from(tmp()).bool("onboarded"));
        let p = tmp();
        std::fs::write(&p, r#"{"rec_full": true}"#).unwrap();
        assert!(Settings::load_from(p.clone()).bool("onboarded"));

        assert_eq!(
            Settings::load_from_with_version(p.clone(), "1.20.0-beta.1").str("update_channel"),
            "beta"
        );
        let p_stable = tmp();
        std::fs::write(&p_stable, r#"{"rec_full": true, "update_channel": "stable"}"#).unwrap();
        assert_eq!(
            Settings::load_from_with_version(p_stable, "1.20.0-beta.1").str("update_channel"),
            "stable"
        );
        assert_eq!(
            Settings::load_from_with_version(p, "1.20.0").str("update_channel"),
            "stable"
        );

        // a stable build starts on "stable" (a beta build would already be on "beta")
        let s = Settings::load_from_with_version(tmp(), "1.20.0");
        let before = s.str("update_channel");
        assert!(s
            .update(json!({"update_channel": "nightly"}).as_object().unwrap())
            .is_empty());
        assert_eq!(s.str("update_channel"), before);
        assert_eq!(
            s.update(json!({"update_channel": "beta"}).as_object().unwrap())["update_channel"],
            json!("beta")
        );
    }
}
