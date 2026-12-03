//! The app's shared state and what the page asks it for: status, options, storage, music, stills.
//! Recording, game detection and exports come in later stages of the rewrite.

use parking_lot::RwLock;
use serde_json::{json, Map, Value};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ddragon::DataDragon;
use crate::library::{plain_name, Library};
use crate::settings::{data_dir, defaults, Settings, VERSION};
use crate::winutil::NO_WINDOW;

pub const BUILTIN_MUSIC: [(&str, &str); 4] = [("rise", "Rise · upbeat"), ("glide", "Glide · chill"),
    ("clutch", "Clutch · heavy"), ("knowmyname", "Know My Name")];
const MUSIC_TYPES: [&str; 7] = ["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"];
pub const REGIONS: [(&str, &str); 17] = [("na", "North America"), ("euw", "Europe West"), ("eune", "Europe Nordic & East"),
    ("kr", "Korea"), ("jp", "Japan"), ("br", "Brazil"), ("lan", "Latin America North"), ("las", "Latin America South"),
    ("oce", "Oceania"), ("tr", "Türkiye"), ("ru", "Russia"), ("ph", "Philippines"), ("sg", "Singapore, Malaysia & Indonesia"),
    ("th", "Thailand"), ("tw", "Taiwan, Hong Kong & Macao"), ("vn", "Vietnam"), ("me", "Middle East")];

pub struct App {
    pub settings: Settings,
    library: RwLock<Arc<Library>>,
    pub ddragon: DataDragon,
    pub music_dir: PathBuf,
    pub ffmpeg: Option<PathBuf>,
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut tries = vec![exe_dir.join("ffmpeg").join("ffmpeg.exe"), PathBuf::from(&local).join(r"Programs\CLIPCO\ffmpeg\ffmpeg.exe")];
    if let Some(path) = std::env::var_os("PATH") {
        tries.extend(std::env::split_paths(&path).map(|d| d.join("ffmpeg.exe")));
    }
    tries.push(PathBuf::from(&local).join(r"Microsoft\WinGet\Links\ffmpeg.exe"));
    tries.into_iter().find(|p| p.is_file())
}

impl App {
    pub fn new(music_dir: PathBuf) -> Arc<Self> {
        let settings = Settings::load();
        let library = Arc::new(Library::new(settings.output_dir()));
        Arc::new(App { settings, library: RwLock::new(library), ddragon: DataDragon::new(data_dir().join("ddragon")),
                       music_dir, ffmpeg: find_ffmpeg() })
    }

    pub fn library(&self) -> Arc<Library> { self.library.read().clone() }

    pub fn state(&self) -> Value {
        json!({
            "ready": true, "enabled": self.settings.bool("enabled"), "in_game": false, "recording": false,
            "source": null, "audio_scope": null, "mode": self.settings.str("mode"), "buffered": 0,
            "player": null, "champion": null, "game_started": null, "encoder": null,
            "cpu": 0.0, "memory": crate::usage::memory_mb(), "memory_parts": {"app": crate::usage::memory_mb(), "recorder": 0, "window": 0},
            "vision": null, "feed": [], "error": null, "notice": null, "busy": null,
            "hotkey": self.settings.str("hotkey"), "hotkey_ok": true,
            "voice": {"status": "off", "listening": false, "error": "", "mic": ""},
            "storage_over": self.storage_over(), "storage_full": self.settings.str("storage_full"),
            "library_version": self.library().version.load(std::sync::atomic::Ordering::Relaxed),
            "nav": null, "update": null, "update_progress": null, "version": VERSION,
        })
    }

    pub fn options(&self) -> Value {
        let regions: Map<String, Value> = REGIONS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        json!({
            "regions": regions, "detected_region": null, "encoders": [], "microphones": [],
            "taste": {}, "keep_model": null, "monitors": 1, "hotkey_ok": true,
            "ffmpeg": self.ffmpeg.as_ref().map(|p| p.display().to_string()),
            "defaults": defaults(), "beta": VERSION.contains("-beta"),
        })
    }

    /// Apply settings from the page; a new output folder switches the library over.
    pub fn apply_settings(&self, changes: &Map<String, Value>) -> Map<String, Value> {
        let applied = self.settings.update(changes);
        if applied.contains_key("output_dir") {
            *self.library.write() = Arc::new(Library::new(self.settings.output_dir()));
        }
        applied
    }

    fn storage_over(&self) -> u64 {
        let limit = self.settings.int("storage_limit_gb").max(0) as u64 * 1024u64.pow(3);
        if limit == 0 { return 0; }
        let used: u64 = self.library().items().iter().map(|c| c["size"].as_u64().unwrap_or(0)).sum();
        used.saturating_sub(limit)
    }

    pub fn storage(&self) -> Value {
        let lib = self.library();
        let names = ["Clips", "Reels", "Full games", "Exports"];
        let (mut bytes, mut counts) = ([0u64; 4], [0u64; 4]);
        for c in lib.items() {
            let i = match c["kind"].as_str() { Some("game") => 2, Some("reel") => 1, _ => 0 };
            bytes[i] += c["size"].as_u64().unwrap_or(0); counts[i] += 1;
        }
        if let Ok(rd) = std::fs::read_dir(lib.folder.join("Exports")) {
            for e in rd.flatten().filter(|e| e.path().extension().map_or(false, |x| x == "mp4")) {
                bytes[3] += e.metadata().map(|m| m.len()).unwrap_or(0); counts[3] += 1;
            }
        }
        let limit_gb = self.settings.int("storage_limit_gb");
        json!({
            "categories": names.iter().enumerate().map(|(i, n)| json!({"name": n, "bytes": bytes[i], "count": counts[i]})).collect::<Vec<_>>(),
            "game_size": self.game_size_estimate(&lib), "free": crate::usage::free_bytes(&lib.folder),
            "limit": limit_gb.max(0) as u64 * 1024u64.pow(3), "limit_gb": limit_gb, "folder": lib.folder.display().to_string(),
        })
    }

    /// How big one full game is: from your last 10 full games, or guessed from the quality settings.
    pub fn game_size_estimate(&self, lib: &Library) -> Value {
        let mut games: Vec<Value> = lib.items().into_iter()
            .filter(|c| c["kind"] == "game" && c["duration"].as_f64().unwrap_or(0.0) >= 300.0 && c["size"].as_u64().unwrap_or(0) > 0).collect();
        games.sort_by(|a, b| b["created"].as_f64().unwrap_or(0.0).total_cmp(&a["created"].as_f64().unwrap_or(0.0)));
        games.truncate(10);
        let (rate, length, measured) = if games.is_empty() {
            let mbps = match self.settings.str("quality").as_str() { "low" => 0.7, "high" => 2.0, _ => 1.2 }
                * if self.settings.int("fps") >= 60 { 1.6 } else { 1.0 };
            (mbps * 1024.0 * 1024.0, 1800.0, 0)
        } else {
            let secs: f64 = games.iter().map(|c| c["duration"].as_f64().unwrap_or(0.0)).sum();
            let size: f64 = games.iter().map(|c| c["size"].as_f64().unwrap_or(0.0)).sum();
            (size / secs, secs / games.len() as f64, games.len())
        };
        json!({"bytes": (rate * length).round() as u64, "seconds": length.round() as u64, "measured": measured})
    }

    /// A game's kills and objectives for the timeline (logged during the game, or from the client).
    pub fn review(&self, key: &str) -> Value {
        let Some(g) = self.library().game(key) else { return json!({"events": [], "source": null}) };
        let me_team = g.get("me_team").cloned().filter(|v| !v.is_null()).or_else(|| g["board"]["players"].as_array()
            .and_then(|ps| ps.iter().find(|p| p["me"] == true)).map(|p| p["team"].clone())).unwrap_or(Value::Null);
        let (events, source) = match (g["events"].as_array(), g["events_client"].as_array()) {
            (Some(e), _) if !e.is_empty() => (json!(e), json!("live")),
            (_, Some(e)) if !e.is_empty() => (json!(e), json!("client")),
            _ => (json!([]), Value::Null),
        };
        json!({"events": events, "source": source, "me_team": me_team, "clock0": g["clock0"]})
    }

    pub fn music(&self) -> Vec<Value> {
        let mut out: Vec<Value> = BUILTIN_MUSIC.iter().filter(|(k, _)| self.music_dir.join(format!("{k}.m4a")).exists())
            .map(|(k, v)| json!({"id": k, "name": v, "builtin": true})).collect();
        if let Ok(rd) = std::fs::read_dir(data_dir().join("music")) {
            let mut user: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_music(p)).collect();
            user.sort_by_key(|p| p.file_name().unwrap().to_string_lossy().to_lowercase());
            out.extend(user.iter().map(|p| json!({"id": format!("user:{}", p.file_name().unwrap().to_string_lossy()),
                                                  "name": p.file_stem().unwrap().to_string_lossy(), "builtin": false})));
        }
        out
    }

    pub fn music_path(&self, id: &str) -> Option<PathBuf> {
        let p = if BUILTIN_MUSIC.iter().any(|(k, _)| *k == id) { self.music_dir.join(format!("{id}.m4a")) }
                else { data_dir().join("music").join(plain_name(id.strip_prefix("user:")?)?) };
        (p.is_file() && is_music(&p)).then_some(p)
    }

    /// A small still from a game's full video at t seconds (cached), for the editor and Review.
    pub fn frame(&self, game_key: &str, t: f64) -> Option<PathBuf> {
        if !t.is_finite() { return None; }
        let lib = self.library();
        let g = lib.game(game_key)?;
        let video = lib.path(g["video"].as_str()?)?;
        let ffmpeg = self.ffmpeg.as_ref()?;
        let t = t.max(0.0) as u64;
        // the same cache folder name as the Python app: the file name without <>:"/\|?*
        let stem = video.file_stem()?.to_string_lossy().chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c)).collect::<String>().trim().to_string();
        let out = data_dir().join("frames").join(stem).join(format!("{t}-960.jpg"));
        if !out.exists() {
            std::fs::create_dir_all(out.parent()?).ok()?;
            let ok = std::process::Command::new(ffmpeg).creation_flags(NO_WINDOW)
                .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &t.to_string(), "-i"]).arg(&video)
                .args(["-frames:v", "1", "-vf", "scale=960:-2", "-q:v", "4"]).arg(&out)
                .status().map_or(false, |s| s.success());
            if !ok || !out.exists() { return None; }
        }
        Some(out)
    }
}

fn is_music(p: &Path) -> bool {
    p.is_file() && p.extension().map_or(false, |x| MUSIC_TYPES.contains(&x.to_string_lossy().to_lowercase().as_str()))
}
