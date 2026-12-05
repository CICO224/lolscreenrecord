//! The app's shared state and what the page asks it for: status, options, storage, music, stills.
//! Recording, game detection and exports come in later stages of the rewrite.

use parking_lot::{Mutex, RwLock};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::{OnceLock, Weak};

use crate::ddragon::DataDragon;
use crate::library::{plain_name, Library};
use crate::settings::{data_dir, defaults, Settings, VERSION};
use crate::winutil::NO_WINDOW;

pub const BUILTIN_MUSIC: [(&str, &str); 4] = [
    ("rise", "Rise · upbeat"),
    ("glide", "Glide · chill"),
    ("clutch", "Clutch · heavy"),
    ("knowmyname", "Know My Name"),
];
const MUSIC_TYPES: [&str; 7] = ["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"];
pub const REGIONS: [(&str, &str); 17] = [
    ("na", "North America"),
    ("euw", "Europe West"),
    ("eune", "Europe Nordic & East"),
    ("kr", "Korea"),
    ("jp", "Japan"),
    ("br", "Brazil"),
    ("lan", "Latin America North"),
    ("las", "Latin America South"),
    ("oce", "Oceania"),
    ("tr", "Türkiye"),
    ("ru", "Russia"),
    ("ph", "Philippines"),
    ("sg", "Singapore, Malaysia & Indonesia"),
    ("th", "Thailand"),
    ("tw", "Taiwan, Hong Kong & Macao"),
    ("vn", "Vietnam"),
    ("me", "Middle East"),
];

pub struct App {
    pub settings: Settings,
    library: RwLock<Arc<Library>>,
    pub ddragon: DataDragon,
    pub music_dir: PathBuf,
    pub ffmpeg: Option<PathBuf>,
    // recording (recorder.rs)
    pub rec: Mutex<crate::recorder::Rec>,
    pub feed: Mutex<VecDeque<Value>>,
    pub error: Mutex<Option<String>>,
    pub notice: Mutex<Option<Value>>,
    pub encoders: RwLock<Vec<String>>,
    pub microphones: RwLock<Vec<String>>,
    pub ready: AtomicBool,
    pub hotkey: Mutex<crate::hotkey::Hotkey>,
    pub tasks: Mutex<Vec<(u64, String)>>,
    pub this: OnceLock<Weak<App>>,
    // after the game (exports.rs)
    pub taste: crate::smart::Taste,
    pub exports: Mutex<Option<std::sync::mpsc::Sender<crate::exports::Job>>>,
    pub nav: Mutex<Option<Value>>, // "open this page" for an open window (it polls the state)
    pub close_window_hook: OnceLock<Box<dyn Fn() + Send + Sync>>,
    pub hotkey_pause: Mutex<f64>,
    pub region_cache: OnceLock<String>,
    pub review_tried: Mutex<std::collections::HashMap<String, f64>>,
    pub storage_warned: Mutex<bool>,
    pub quitting: AtomicBool, // closing: no new game is started (it would be cut off)
    pub smart_after: Mutex<std::collections::HashSet<String>>,
    // voice, vision, updates (extras.rs)
    pub voice_setup: Arc<crate::addons::Setup>,
    pub voice: Mutex<Option<crate::voice::Listener>>,
    pub vision_setup: Arc<crate::addons::Setup>,
    pub vision_lock: Mutex<()>,
    pub update: Mutex<Option<Value>>,
    pub update_progress: Mutex<Option<Value>>,
    pub quit_hook: OnceLock<Box<dyn Fn() + Send + Sync>>,
    pub window_open_hook: OnceLock<Box<dyn Fn() -> bool + Send + Sync>>,
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut tries = vec![
        exe_dir.join("ffmpeg").join("ffmpeg.exe"),
        PathBuf::from(&local).join(r"Programs\CLIPCO\ffmpeg\ffmpeg.exe"),
    ];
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
        let app = Arc::new(App {
            settings,
            library: RwLock::new(library),
            ddragon: DataDragon::new(data_dir().join("ddragon")),
            music_dir,
            ffmpeg: find_ffmpeg(),
            rec: Mutex::new(Default::default()),
            feed: Mutex::new(VecDeque::new()),
            error: Mutex::new(None),
            notice: Mutex::new(None),
            encoders: RwLock::new(vec![]),
            microphones: RwLock::new(vec![]),
            ready: AtomicBool::new(false),
            hotkey: Mutex::new(crate::hotkey::Hotkey::new()),
            tasks: Mutex::new(vec![]),
            this: OnceLock::new(),
            taste: crate::smart::Taste::new(data_dir().join("taste.json")),
            exports: Mutex::new(None),
            nav: Mutex::new(None),
            close_window_hook: OnceLock::new(),
            hotkey_pause: Mutex::new(0.0),
            region_cache: OnceLock::new(),
            review_tried: Mutex::new(Default::default()),
            storage_warned: Mutex::new(false),
            quitting: AtomicBool::new(false),
            smart_after: Mutex::new(Default::default()),
            voice_setup: Arc::new(crate::addons::Setup::new(crate::voice::ready())),
            voice: Mutex::new(None),
            vision_setup: Arc::new(crate::addons::Setup::new(crate::vision::ready())),
            vision_lock: Mutex::new(()),
            update: Mutex::new(None),
            update_progress: Mutex::new(None),
            quit_hook: OnceLock::new(),
            window_open_hook: OnceLock::new(),
        });
        let _ = app.this.set(Arc::downgrade(&app));
        app
    }

    #[cfg(test)]
    pub(crate) fn for_test(dir: &Path) -> Arc<Self> {
        Self::for_test_with_ffmpeg(dir, None)
    }

    #[cfg(test)]
    pub(crate) fn for_test_with_ffmpeg(dir: &Path, ffmpeg: Option<PathBuf>) -> Arc<Self> {
        let _ = std::fs::create_dir_all(dir);
        let clips = dir.join("clips");
        let _ = std::fs::create_dir_all(&clips);
        let set_path = dir.join("settings.json");
        if !set_path.exists() {
            let _ = std::fs::write(&set_path, json!({"output_dir": clips.to_string_lossy()}).to_string());
        }
        let settings = Settings::load_from(set_path);
        let library = Arc::new(Library::new(settings.output_dir()));
        let app = Arc::new(App {
            settings,
            library: RwLock::new(library),
            ddragon: DataDragon::new(dir.join("ddragon")),
            music_dir: dir.join("music"),
            ffmpeg,
            rec: Mutex::new(Default::default()),
            feed: Mutex::new(VecDeque::new()),
            error: Mutex::new(None),
            notice: Mutex::new(None),
            encoders: RwLock::new(vec![]),
            microphones: RwLock::new(vec![]),
            ready: AtomicBool::new(false),
            hotkey: Mutex::new(crate::hotkey::Hotkey::new()),
            tasks: Mutex::new(vec![]),
            this: OnceLock::new(),
            taste: crate::smart::Taste::new(dir.join("taste.json")),
            exports: Mutex::new(None),
            nav: Mutex::new(None),
            close_window_hook: OnceLock::new(),
            hotkey_pause: Mutex::new(0.0),
            region_cache: OnceLock::new(),
            review_tried: Mutex::new(Default::default()),
            storage_warned: Mutex::new(false),
            quitting: AtomicBool::new(false),
            smart_after: Mutex::new(Default::default()),
            voice_setup: Arc::new(crate::addons::Setup::new(false)),
            voice: Mutex::new(None),
            vision_setup: Arc::new(crate::addons::Setup::new(false)),
            vision_lock: Mutex::new(()),
            update: Mutex::new(None),
            update_progress: Mutex::new(None),
            quit_hook: OnceLock::new(),
            window_open_hook: OnceLock::new(),
        });
        let _ = app.this.set(Arc::downgrade(&app));
        app
    }

    pub fn library(&self) -> Arc<Library> {
        self.library.read().clone()
    }

    pub fn state(&self) -> Value {
        let ready = self.ready.load(Ordering::SeqCst);
        let mut r = self.rec.lock();
        let recording = r.session.as_mut().is_some_and(|s| s.running());
        let s = r.session.as_ref();
        let (source, scope, mode, buffered) = (
            s.map(|s| {
                if s.cfg.window.is_some() {
                    "League window"
                } else {
                    "Whole screen"
                }
            }),
            s.and_then(|s| s.audio_scope),
            s.map_or_else(|| self.settings.str("mode"), |s| s.mode.to_string()),
            s.map_or(0.0, |s| s.buffered_seconds()),
        );
        let recorder_pid = s.and_then(|s| s.pid());
        let (in_game, player, champion, started, skipped) = (
            r.in_game,
            r.player.clone(),
            r.champion(),
            r.game_started,
            r.skipped.clone(),
        );
        drop(r);
        // all of CLIPCO, as Task Manager counts it: this process, ffmpeg, and the window's WebView2 processes
        let (cpu, parts) = crate::usage::tree(recorder_pid);
        let (app_mb, ffmpeg_mb, window_mb) = parts;
        // each value is read on its own (one lock at a time): a status request must never wait on two
        let feed: Vec<Value> = self.feed.lock().iter().take(25).cloned().collect();
        let (error, notice) = (self.error.lock().clone(), self.notice.lock().clone());
        let busy = self.tasks.lock().last().map(|t| t.1.clone());
        let hotkey_ok = self.hotkey.lock().ok;
        let voice = self.voice_info();
        let (nav, update, update_progress) = (
            self.nav.lock().clone(),
            self.update.lock().clone(),
            self.update_progress.lock().clone(),
        );
        json!({
            "ready": ready, "enabled": self.settings.bool("enabled"), "in_game": in_game, "recording": recording, "skipped": skipped,
            "source": source, "audio_scope": scope, "mode": mode, "buffered": buffered,
            "player": player.as_deref().map(|p| p.split('#').next().unwrap_or(p)), "champion": champion,
            "game_started": if in_game { json!(started) } else { Value::Null },
            "encoder": if ready { json!(crate::capture::encoder_name(&self.encoder())) } else { Value::Null },
            "cpu": (cpu * 10.0).round() / 10.0, "memory": app_mb + ffmpeg_mb + window_mb, "memory_parts": {"app": app_mb, "recorder": ffmpeg_mb, "window": window_mb},
            "vision": if self.settings.bool("vision") { self.vision_setup.info() } else { Value::Null }, "feed": feed,
            "error": error, "notice": notice, "busy": busy,
            "hotkey": self.settings.str("hotkey"), "hotkey_ok": hotkey_ok,
            "voice": voice,
            "storage_over": self.storage_over(), "storage_full": self.settings.str("storage_full"),
            "library_version": self.library().version.load(std::sync::atomic::Ordering::Relaxed),
            "nav": nav, "update": update, "update_progress": update_progress, "version": VERSION,
        })
    }

    /// Ask an open window to switch page.
    pub fn navigate(&self, page: &str) {
        *self.nav.lock() = Some(json!({"id": crate::capture::now(), "page": page}));
    }

    /// While Settings records a new shortcut the current one is let go (pressing it there types the keys
    /// instead of saving a clip); it comes back by itself after 30 s.
    pub fn pause_hotkey(&self, paused: bool) {
        let token = crate::capture::now();
        *self.hotkey_pause.lock() = if paused { token } else { 0.0 };
        if paused {
            self.hotkey.lock().stop();
            let app = self.this.get().and_then(|w| w.upgrade());
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(30));
                if let Some(a) = app {
                    if *a.hotkey_pause.lock() == token {
                        a.pause_hotkey(false);
                    }
                }
            });
        } else if !self.settings.str("hotkey").is_empty() && !self.hotkey.lock().ok {
            self.set_hotkey();
        }
    }

    pub fn options(&self) -> Value {
        let regions: Map<String, Value> = REGIONS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        json!({
            "regions": regions, "detected_region": if self.settings.str("region") == "auto" { json!(self.region()) } else { Value::Null },
            "encoders": self.encoders.read().iter().map(|e| json!({"id": e, "name": crate::capture::encoder_name(e)})).collect::<Vec<_>>(),
            "microphones": *self.microphones.read(),
            "taste": self.taste.summary(), "keep_model": self.taste.model_info(), "monitors": crate::capture::monitor_count(), "hotkey_ok": self.hotkey.lock().ok,
            "ffmpeg": self.ffmpeg.as_ref().map(|p| p.display().to_string()),
            "defaults": defaults(), "beta": VERSION.contains("-beta"),
        })
    }

    /// Apply settings from the page; a new output folder switches the library over.
    pub fn apply_settings(&self, changes: &Map<String, Value>) -> Map<String, Value> {
        let applied = self.settings.update(changes);
        if applied.contains_key("hotkey") {
            self.set_hotkey();
        }
        if applied.contains_key("enabled") {
            self.enabled_changed();
        }
        if applied.get("vision") == Some(&json!(true)) {
            self.vision_changed();
        }
        if ["voice_clip", "voice_mic", "microphone"]
            .iter()
            .any(|k| applied.contains_key(*k))
        {
            self.voice_changed();
        }
        if applied.contains_key("output_dir") {
            *self.library.write() = Arc::new(Library::new(self.settings.output_dir()));
        }
        applied
    }

    fn storage_over(&self) -> u64 {
        let limit = self.settings.int("storage_limit_gb").max(0) as u64 * 1024u64.pow(3);
        if limit == 0 {
            return 0;
        }
        let used: u64 = self.library().items().iter().map(|c| c.size).sum();
        used.saturating_sub(limit)
    }

    pub fn storage(&self) -> Value {
        let lib = self.library();
        let names = ["Clips", "Reels", "Full games", "Exports"];
        let (mut bytes, mut counts) = ([0u64; 4], [0u64; 4]);
        for c in lib.items() {
            let i = match c.kind.as_str() {
                "game" => 2,
                "reel" => 1,
                _ => 0,
            };
            bytes[i] += c.size;
            counts[i] += 1;
        }
        if let Ok(rd) = std::fs::read_dir(lib.folder.join("Exports")) {
            for e in rd
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "mp4"))
            {
                bytes[3] += e.metadata().map(|m| m.len()).unwrap_or(0);
                counts[3] += 1;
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
        let mut games: Vec<crate::library::ClipItem> = lib
            .items()
            .into_iter()
            .filter(|c| c.kind == "game" && c.duration.as_f64().unwrap_or(0.0) >= 300.0 && c.size > 0)
            .collect();
        games.sort_by(|a, b| {
            b.created
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a.created.as_f64().unwrap_or(0.0))
        });
        games.truncate(10);
        let (rate, length, measured) = if games.is_empty() {
            let mbps = match self.settings.str("quality").as_str() {
                "low" => 0.7,
                "high" => 2.0,
                _ => 1.2,
            } * if self.settings.int("fps") >= 60 { 1.6 } else { 1.0 };
            (mbps * 1024.0 * 1024.0, 1800.0, 0)
        } else {
            let secs: f64 = games.iter().map(|c| c.duration.as_f64().unwrap_or(0.0)).sum();
            let size: f64 = games.iter().map(|c| c.size as f64).sum();
            (size / secs, secs / games.len() as f64, games.len())
        };
        json!({"bytes": (rate * length).round() as u64, "seconds": length.round() as u64, "measured": measured})
    }

    /// A game's kills and objectives for the timeline (logged during the game, or from the client).
    pub fn review(&self, key: &str) -> Value {
        let Some(g) = self.library().game(key) else {
            return json!({"events": [], "source": null});
        };
        let me_team = g
            .get("me_team")
            .cloned()
            .filter(|v| !v.is_null())
            .or_else(|| {
                g["board"]["players"]
                    .as_array()
                    .and_then(|ps| ps.iter().find(|p| p["me"] == true))
                    .map(|p| p["team"].clone())
            })
            .unwrap_or(Value::Null);
        let (events, source) = match (g["events"].as_array(), g["events_client"].as_array()) {
            (Some(e), _) if !e.is_empty() => (json!(e), json!("live")),
            (_, Some(e)) if !e.is_empty() => (json!(e), json!("client")),
            _ => (json!([]), Value::Null),
        };
        json!({"events": events, "source": source, "me_team": me_team, "clock0": g["clock0"]})
    }

    pub fn music(&self) -> Vec<Value> {
        let mut out: Vec<Value> = BUILTIN_MUSIC
            .iter()
            .filter(|(k, _)| self.music_dir.join(format!("{k}.m4a")).exists())
            .map(|(k, v)| json!({"id": k, "name": v, "builtin": true}))
            .collect();
        if let Ok(rd) = std::fs::read_dir(data_dir().join("music")) {
            let mut user: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_music(p)).collect();
            user.sort_by_key(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default()
            });
            out.extend(user.iter().filter_map(|p| {
                let file = p.file_name()?.to_string_lossy();
                let stem = p.file_stem()?.to_string_lossy();
                Some(json!({"id": format!("user:{file}"), "name": stem, "builtin": false}))
            }));
        }
        out
    }

    pub fn music_path(&self, id: &str) -> Option<PathBuf> {
        let p = if BUILTIN_MUSIC.iter().any(|(k, _)| *k == id) {
            self.music_dir.join(format!("{id}.m4a"))
        } else {
            data_dir().join("music").join(plain_name(id.strip_prefix("user:")?)?)
        };
        (p.is_file() && is_music(&p)).then_some(p)
    }

    /// A small still from a game's full video at t seconds (cached), for the editor and Review.
    pub fn frame(&self, game_key: &str, t: f64) -> Option<PathBuf> {
        if !t.is_finite() {
            return None;
        }
        let lib = self.library();
        let g = lib.game(game_key)?;
        let video = lib.path(g["video"].as_str()?)?;
        let ffmpeg = self.ffmpeg.as_ref()?;
        let t = t.max(0.0) as u64;
        // the same cache folder name as the Python app: the file name without <>:"/\|?*
        let stem = video
            .file_stem()?
            .to_string_lossy()
            .chars()
            .filter(|c| !r#"<>:"/\|?*"#.contains(*c))
            .collect::<String>()
            .trim()
            .to_string();
        let out = data_dir().join("frames").join(stem).join(format!("{t}-960.jpg"));
        if !out.exists() {
            std::fs::create_dir_all(out.parent()?).ok()?;
            let ok = std::process::Command::new(ffmpeg)
                .creation_flags(NO_WINDOW)
                .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &t.to_string(), "-i"])
                .arg(&video)
                .args(["-frames:v", "1", "-vf", "scale=960:-2", "-q:v", "4"])
                .arg(&out)
                .status()
                .is_ok_and(|s| s.success());
            if !ok || !out.exists() {
                return None;
            }
        }
        Some(out)
    }
}

fn is_music(p: &Path) -> bool {
    p.is_file()
        && p.extension()
            .is_some_and(|x| MUSIC_TYPES.contains(&x.to_string_lossy().to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("clipco-core-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn obj(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }

    #[test]
    fn game_size_estimate_measured_from_recent_full_games() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        let lib = app.library();
        for (name, bytes, kind, dur, created) in [
            ("g1.mp4", 3_600_000usize, "game", 1200.0, 2.0),
            ("g2.mp4", 5_400_000, "game", 1800.0, 1.0),
            ("remake.mp4", 1, "game", 60.0, 3.0),
            ("kill.mp4", 50_000, "kill", 20.0, 4.0),
        ] {
            let p = lib.folder.join(name);
            std::fs::write(&p, vec![0u8; bytes]).unwrap();
            lib.add(&p, obj(json!({"kind": kind, "duration": dur, "created": created})));
        }
        let r = app.game_size_estimate(&lib);
        assert_eq!(r["measured"], json!(2));
        assert_eq!(r["seconds"], json!(1500));
        assert_eq!(r["bytes"], json!(4_500_000));
    }

    #[test]
    fn game_size_estimate_guess_before_any_games() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        app.settings.update(&obj(json!({"quality": "high", "fps": 60})));
        let lib = app.library();
        let r = app.game_size_estimate(&lib);
        assert_eq!(r["measured"], json!(0));
        assert_eq!(r["seconds"], json!(1800));
        let expected = (2.0_f64 * 1.6 * 1024.0 * 1024.0 * 1800.0).round() as u64;
        assert_eq!(r["bytes"], json!(expected));
    }

    #[test]
    fn review_prefers_live_then_client_and_derives_me_team() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        let lib = app.library();
        lib.set_game(
            "g1",
            obj(json!({
                "events": [{"t": 10.0, "type": "kill"}],
                "events_client": [{"t": 11.0, "type": "kill"}],
                "clock0": 100.0,
                "board": {"players": [{"me": true, "team": "ORDER"}]}
            })),
        );
        let r = app.review("g1");
        assert_eq!(r["source"], json!("live"));
        assert_eq!(r["me_team"], json!("ORDER"));
        assert_eq!(r["clock0"], json!(100.0));
        assert_eq!(r["events"].as_array().unwrap().len(), 1);

        lib.set_game(
            "g2",
            obj(json!({
                "events": [],
                "events_client": [{"t": 20.0, "type": "baron"}],
                "me_team": "CHAOS"
            })),
        );
        let r2 = app.review("g2");
        assert_eq!(r2["source"], json!("client"));
        assert_eq!(r2["me_team"], json!("CHAOS"));

        let missing = app.review("nope");
        assert_eq!(missing["source"], Value::Null);
        assert_eq!(missing["events"], json!([]));
    }

    #[test]
    fn music_path_only_allows_known_builtin_or_safe_user_files() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        std::fs::create_dir_all(&app.music_dir).unwrap();
        std::fs::write(app.music_dir.join("rise.m4a"), b"audio").unwrap();
        std::fs::write(app.music_dir.join("other.m4a"), b"audio").unwrap();
        assert!(app.music_path("rise").is_some());
        assert!(app.music_path("other").is_none());
        assert!(app.music_path("../rise").is_none());
    }

    #[test]
    fn apply_settings_switches_library_on_output_dir_change() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        let new_dir = d.join("clips2");
        std::fs::create_dir_all(&new_dir).unwrap();
        app.apply_settings(&obj(json!({"output_dir": new_dir.to_string_lossy()})));
        assert_eq!(app.library().folder, new_dir);
    }
}
