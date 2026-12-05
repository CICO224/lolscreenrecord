//! Recording, ported from the Python engine: notices a game starting, records it (Full game keeps
//! every segment; clip-only keeps a 3-minute ring), logs kills and objectives, marks highlights for
//! the editor, saves clips (highlights and the shortcut) and joins the full game when it ends.

use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crate::capture::{self, find_game, make_thumbnail, now, probe_duration, CaptureConfig, CaptureSession};
use crate::core::App;
use crate::highlights::{threshold, Collector, Detector, HighlightMeta, Moment};
use crate::library::{de_opt_opt_string, de_opt_string, num_f64, PlayerItem, SavedMoment, TimelinePoint};
use crate::live::{self, name_key, same_player, Feed};
use crate::settings::data_dir;

fn is_false(b: &bool) -> bool {
    !*b
}

/// One logged kill or objective event for the editor and Review timelines.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameEvent {
    pub t: f64,
    #[serde(rename = "type")]
    pub kind: String,
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub victim: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_string"
    )]
    pub vteam: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assists: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stolen: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_string"
    )]
    pub me: Option<Option<String>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Metadata for a highlight clip kept aside for the Smart clipper (without Full game).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PartMeta {
    pub key: f64,
    pub score: f64,
    pub kind: String,
    pub kinds: Vec<String>,
    pub manual: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One highlight or marker recorded during a game, for the post-game summary notification.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameClipSummary {
    #[serde(default, skip_serializing_if = "is_false")]
    pub marker: bool,
    pub title: String,
    pub kind: String,
    pub score: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Crash-recovery marker (`full.json`) written inside a full-game buffer folder.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct FullGameMarker {
    #[serde(default, deserialize_with = "de_opt_string")]
    pub champion: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub game: Option<String>,
    #[serde(default)]
    pub started: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One player row on the saved match scoreboard.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BoardPlayer {
    pub name: String,
    pub tag: String,
    pub champion: Option<String>,
    pub champion_id: Option<String>,
    pub team: Option<String>,
    pub position: String,
    pub level: Option<i64>,
    pub bot: bool,
    pub k: i64,
    pub d: i64,
    pub a: i64,
    pub cs: i64,
    pub wards: i64,
    pub items: Vec<Option<i64>>,
    pub spells: [Option<String>; 2],
    pub keystone: Option<i64>,
    pub secondary: Option<i64>,
    pub me: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Saved match scoreboard (`board` field in `_games[key]`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scoreboard {
    pub players: Vec<BoardPlayer>,
    pub teams: HashMap<String, HashMap<String, i64>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub const RING_SECONDS: u32 = 180; // the replay buffer; bounds the longest automatic clip
const CLIP_KINDS: [&str; 6] = [
    "clip_kills",
    "clip_fights",
    "clip_objectives",
    "clip_escapes",
    "clip_assists",
    "clip_deaths",
];
const OBJ_KEYS: [&str; 8] = [
    "kills",
    "dragons",
    "barons",
    "heralds",
    "grubs",
    "atakhan",
    "towers",
    "inhibitors",
];

/// What's going on in the current game (behind App::rec).
#[derive(Default)]
pub struct Rec {
    pub in_game: bool,
    pub player: Option<String>,
    champions: HashMap<String, String>, // player name -> champion
    teams: HashMap<String, String>,     // player name -> ORDER / CHAOS
    pub game_key: Option<String>,
    pub game_started: Option<f64>,
    pub session: Option<CaptureSession>,
    detector: Option<Detector>,
    collector: Option<Arc<Collector>>,
    moments: Vec<SavedMoment>,
    events: Option<Vec<GameEvent>>,
    objectives: HashMap<String, HashMap<String, i64>>,
    clock: Option<(f64, f64)>, // (wall time, game seconds)
    game_id: u64,
    dead_times: Vec<(f64, f64)>,
    dead_since: Option<f64>,
    smart_parts: Vec<(f64, PathBuf, PartMeta)>, // highlights kept aside for the Smart clipper (no Full game)
    game_clips: Vec<GameClipSummary>,           // this game's highlights, for the post-game notification
    force_screen: bool,
    restarts: u32,
    pub skipped: Option<String>, // this game's mode is off in Settings › Recording: its name, and nothing is recorded
}

impl Rec {
    pub fn champion(&self) -> Option<String> {
        self.champ(self.player.as_deref())
    }
    fn champ(&self, name: Option<&str>) -> Option<String> {
        self.champions.get(&name_key(name?)).cloned()
    }
    fn who(&self, name: Option<&str>) -> String {
        match name {
            None | Some("") => "?".into(),
            Some(n) if n.starts_with("Minion_") || n.starts_with("SRU_") || n.contains("Turret") => {
                if n.starts_with("Minion") {
                    "Minion".into()
                } else if n.contains("Turret") {
                    "Turret".into()
                } else {
                    "Monster".into()
                }
            }
            Some(n) => self
                .champ(Some(n))
                .unwrap_or_else(|| n.split('#').next().unwrap_or(n).to_string()),
        }
    }
    fn team_of(&self, name: Option<&str>) -> Option<String> {
        self.teams.get(&name_key(name?)).cloned()
    }
    pub fn game_clock(&self, wall: f64) -> Option<f64> {
        self.clock.map(|(w, g)| (g + wall - w).max(0.0))
    }

    /// What an event scores ("kills", "dragons", "towers"...) and for which team.
    fn credit(&self, ev: &Value) -> (Option<&'static str>, Option<String>) {
        let name = ev["EventName"].as_str().unwrap_or("");
        let key = match name {
            "ChampionKill" => "kills",
            "DragonKill" => "dragons",
            "BaronKill" => "barons",
            "HeraldKill" => "heralds",
            "HordeKill" => "grubs",
            "AtakhanKill" => "atakhan",
            "TurretKilled" => "towers",
            "InhibKilled" => "inhibitors",
            _ => return (None, None),
        };
        let other = |t: &str| {
            if t == "ORDER" {
                "CHAOS".to_string()
            } else {
                "ORDER".to_string()
            }
        };
        let killer = ev["KillerName"].as_str();
        let team = if name == "TurretKilled" || name == "InhibKilled" {
            // "Turret_T1_L_03_A" / "Barracks_T1_L1": a T1 (blue) structure fell, so red scored
            let tag = ev["TurretKilled"].as_str().or(ev["InhibKilled"].as_str()).unwrap_or("");
            let owner = if tag.contains("_T1_") {
                Some("ORDER")
            } else if tag.contains("_T2_") {
                Some("CHAOS")
            } else {
                None
            };
            owner.map(other).or_else(|| self.team_of(killer)).or_else(|| {
                killer.and_then(|k| {
                    if k.contains("T100") {
                        Some("ORDER".into())
                    } else if k.contains("T200") {
                        Some("CHAOS".into())
                    } else {
                        None
                    }
                })
            })
        } else if name == "ChampionKill" {
            self.team_of(killer)
                .or_else(|| self.team_of(ev["VictimName"].as_str()).map(|t| other(&t)))
        } else {
            self.team_of(killer)
        };
        (Some(key), team)
    }

    fn count_objective(&mut self, ev: &Value) {
        if let (Some(key), Some(team)) = self.credit(ev) {
            if let Some(t) = self.objectives.get_mut(&team) {
                *t.entry(key.into()).or_insert(0) += 1;
            }
        }
    }

    /// Keep the game's kills and objectives (with who did them) for the editor's and Review's timeline.
    fn log_event(&mut self, ev: &Value) {
        let (Some(key), team) = self.credit(ev) else { return };
        let Some(t) = ev["EventTime"].as_f64() else { return };
        let typ = match key {
            "kills" => "kill",
            "dragons" => "dragon",
            "barons" => "baron",
            "heralds" => "herald",
            "grubs" => "grubs",
            "atakhan" => "atakhan",
            "towers" => "tower",
            _ => "inhib",
        };
        let killer = ev["KillerName"].as_str();
        let me = self.player.clone();
        let mut e = GameEvent {
            t: (t * 10.0).round() / 10.0,
            kind: typ.into(),
            team,
            killer: killer.map(|_| self.who(killer)),
            victim: None,
            vteam: None,
            assists: None,
            stolen: None,
            sub: None,
            me: None,
            extra: Map::new(),
        };
        if key == "kills" {
            let victim = ev["VictimName"].as_str();
            let assists: Vec<&str> = ev["Assisters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            e.victim = Some(self.who(victim));
            e.vteam = Some(self.team_of(victim));
            if !assists.is_empty() {
                e.assists = Some(assists.iter().map(|a| self.who(Some(a))).collect());
            }
            e.me = Some(if same_player(killer, me.as_deref()) {
                Some("kill".into())
            } else if same_player(victim, me.as_deref()) {
                Some("death".into())
            } else if assists.iter().any(|a| same_player(Some(a), me.as_deref())) {
                Some("assist".into())
            } else {
                None
            });
        } else {
            if ev["Stolen"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")) {
                e.stolen = Some(true);
            }
            if let Some(d) = ev["DragonType"].as_str() {
                e.sub = Some(d.into());
            }
            if same_player(killer, me.as_deref()) {
                e.me = Some(Some("kill".into()));
            }
        }
        if let Some(evs) = self.events.as_mut() {
            evs.push(e);
        }
    }

    fn reset_for_game(
        &mut self,
        player: Option<String>,
        players: &[Value],
        opts: HashMap<String, bool>,
        backlog: &[Value],
        key: String,
        client: &live::LiveClient,
    ) -> Option<String> {
        self.in_game = true;
        self.player = player.clone();
        self.champions.clear();
        self.teams.clear();
        for p in players {
            for k in ["riotId", "riotIdGameName", "summonerName"] {
                if let Some(n) = p[k].as_str().filter(|n| !n.is_empty()) {
                    if let Some(c) = p["championName"].as_str() {
                        self.champions.insert(name_key(n), c.into());
                    }
                    if let Some(t) = p["team"].as_str() {
                        self.teams.insert(name_key(n), t.into());
                    }
                }
            }
        }
        let mut det = Detector::new(player, players, opts);
        det.prime(backlog);
        self.detector = Some(det);
        self.objectives = ["ORDER", "CHAOS"]
            .iter()
            .map(|t| (t.to_string(), OBJ_KEYS.iter().map(|k| (k.to_string(), 0)).collect()))
            .collect();
        self.events = Some(vec![]);
        for ev in backlog {
            self.count_objective(ev);
            self.log_event(ev);
        }
        self.game_started = Some(now());
        self.moments.clear();
        self.smart_parts.clear();
        self.game_clips.clear();
        self.dead_times.clear();
        self.dead_since = None;
        self.force_screen = false;
        self.game_key = Some(key);
        self.clock = client.game_time().map(|g| (now(), g));
        self.game_id += 1;
        self.champion()
    }
}

fn safe(name: &str) -> String {
    name.chars()
        .filter(|c| !r#"<>:"/\|?*"#.contains(*c))
        .collect::<String>()
        .trim()
        .to_string()
}
fn local_stamp(t: Option<f64>, fmt: &str) -> String {
    match t.and_then(|t| Local.timestamp_opt(t as i64, 0).single()) {
        Some(d) => d.format(fmt).to_string(),
        None => Local::now().format(fmt).to_string(),
    }
}
fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

impl App {
    fn me(&self) -> Arc<App> {
        // infallible: App::this is set in App::new before returning Arc<App>, and &self keeps the Arc alive
        self.this.get().and_then(|w| w.upgrade()).expect("app")
    }

    /// Get ready (encoders, microphones, the shortcut), then watch for games forever.
    pub fn start(self: &Arc<Self>) {
        let app = self.clone();
        if let Err(e) = std::thread::Builder::new().name("engine".into()).spawn(move || {
            app.recover_buffers();
            app.library().import_sidecars(); // matches whose index entry is gone come back from their JSON files
            match &app.ffmpeg {
                Some(f) => {
                    *app.encoders.write() = capture::detect_encoders(f);
                    *app.microphones.write() = capture::list_microphones(f);
                }
                None => {
                    *app.error.lock() = Some("FFmpeg not found. Install it with: winget install Gyan.FFmpeg".into())
                }
            }
            app.set_hotkey();
            app.ready.store(true, Ordering::SeqCst);
            let a = app.clone();
            std::thread::spawn(move || {
                a.cleanup();
                a.backfill_queues(None);
                std::thread::sleep(Duration::from_secs(60));
                a.weekly_check();
            });
            let w = app.clone();
            std::thread::spawn(move || w.watchdog());
            if app.settings.bool("vision") && !crate::vision::ready() {
                app.vision_changed();
            } // turned on, but the files are gone
            if app.settings.bool("voice_clip") && !crate::voice::ready() {
                app.voice_changed();
            }
            let u = app.clone();
            std::thread::spawn(move || u.update_loop());
            let client = live::LiveClient::new();
            live::watch(&client, |f| app.handle(&client, f));
        }) {
            eprintln!("engine thread failed to start: {e}");
        }
    }

    pub fn set_hotkey(&self) {
        let combo = self.settings.str("hotkey");
        let app = self.me();
        let ok = self.hotkey.lock().set(
            &combo,
            Arc::new(move || {
                app.save_manual();
            }),
        );
        if !ok && !combo.is_empty() {
            eprintln!("hotkey {combo} unavailable");
        }
    }

    pub fn encoder(&self) -> String {
        let want = self.settings.str("encoder");
        let encs = self.encoders.read();
        if encs.contains(&want) {
            want
        } else {
            encs.first().cloned().unwrap_or_else(|| "libx264".into())
        }
    }

    pub fn feed(&self, text: &str, kind: &str, game_time: Option<f64>) {
        let mut f = self.feed.lock();
        f.push_front(json!({"text": text, "kind": kind, "time": game_time, "at": now()}));
        f.truncate(40);
    }

    pub fn notify(&self, text: &str, error: bool) {
        *self.notice.lock() = Some(json!({"id": now(), "text": text, "error": error}));
    }

    fn task<T>(&self, label: &str, f: impl FnOnce() -> T) -> T {
        let id = now().to_bits();
        self.tasks.lock().push((id, label.to_string()));
        let out = f();
        self.tasks.lock().retain(|(i, _)| *i != id);
        out
    }

    fn handle(&self, client: &live::LiveClient, feed: Feed) {
        let skipped = self.rec.lock().skipped.is_some();
        if skipped {
            // a game mode you don't record: wait for it to end, touching nothing
            if matches!(feed, Feed::Disconnected) {
                {
                    let mut r = self.rec.lock();
                    r.skipped = None;
                    r.in_game = false;
                    r.game_started = None;
                }
                self.feed("Game ended", "info", None);
            }
            return;
        }
        match feed {
            Feed::Connected { player, backlog } => self.game_started(client, player, &backlog),
            Feed::Event(ev) => self.game_event(&ev),
            Feed::Disconnected => self.game_ended(),
        }
    }

    fn skip_disabled_mode(&self, client: &live::LiveClient, player: &Option<String>) -> bool {
        // Settings › Recording › Game modes: is this one recorded?
        let queue = crate::lcu::current_queue();
        let mode = client.game_mode();
        let Some(g) = crate::lcu::record_group(queue.as_ref().and_then(|q| q["queue"].as_i64()), mode.as_deref())
        else {
            return false;
        };
        if self.settings.bool(&format!("rec_q_{g}")) {
            return false;
        }
        let name = queue
            .as_ref()
            .and_then(|q| q["queue_name"].as_str().map(String::from))
            .or_else(|| {
                crate::lcu::RECORD_GROUPS
                    .iter()
                    .find(|(k, _)| *k == g)
                    .map(|(_, n)| n.to_string())
            })
            .unwrap_or_default();
        {
            let mut r = self.rec.lock();
            r.in_game = true;
            r.player = player.clone();
            r.game_started = Some(now());
            r.game_key = None;
            r.detector = None;
            r.events = None;
            r.skipped = Some(name.clone());
        }
        self.feed.lock().clear();
        self.feed(
            &format!("Not recording this game: {name} is off in Settings › Recording"),
            "info",
            None,
        );
        eprintln!("game mode {g} ({name}) is off: not recording");
        true
    }

    fn detector_options(&self) -> HashMap<String, bool> {
        let s = &self.settings;
        // the editor marks every kind of moment (you filter there); otherwise what Clips or the Smart clipper wants
        CLIP_KINDS
            .iter()
            .map(|c| {
                let on = s.bool("rec_full") || s.bool(c) || s.bool(&format!("smart_{}", c.trim_start_matches("clip_")));
                (c.to_string(), on)
            })
            .collect()
    }

    fn spawn_game_watchers(&self, gid: u64, key: String) {
        let app = self.me();
        std::thread::spawn(move || app.poll_health(gid));
        let (app, k) = (self.me(), key.clone());
        std::thread::spawn(move || app.label_game(&k)); // queue and rank, from the League client
        let app = self.me();
        std::thread::spawn(move || {
            // the mode can take a moment to show up
            let c = live::LiveClient::new();
            for _ in 0..30 {
                if let Some(m) = c.game_mode() {
                    let mut i = Map::new();
                    i.insert("mode".into(), json!(m));
                    app.library().set_game(&key, i);
                    return;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    fn game_started(&self, client: &live::LiveClient, player: Option<String>, backlog: &[Value]) {
        if self.quitting.load(Ordering::SeqCst) {
            return;
        } // closing (an update): the next CLIPCO records it from the start
        if self.skip_disabled_mode(client, &player) {
            return;
        }
        let players = client.players();
        let opts = self.detector_options();
        let key = Local::now().format("%Y%m%d-%H%M%S").to_string();
        let champion = {
            let mut r = self.rec.lock();
            r.reset_for_game(player.clone(), &players, opts, backlog, key.clone(), client)
        };
        let mut info = Map::new();
        info.insert("started".into(), json!(now()));
        info.insert("champion".into(), json!(champion));
        info.insert(
            "player".into(),
            json!(player.as_deref().map(|p| p.split('#').next().unwrap_or(p))),
        );
        info.insert("mode".into(), json!(client.game_mode()));
        self.library().set_game(&key, info);
        self.feed.lock().clear();
        self.feed("Game started", "info", None);
        if self.settings.bool("close_in_game") {
            // frees the window's memory while you play; recording goes on
            if let Some(f) = self.close_window_hook.get() {
                f();
            }
        }
        self.snapshot_scores(client);
        {
            let mut r = self.rec.lock();
            self.start_capture(&mut r);
        }
        let gid = self.rec.lock().game_id;
        self.spawn_game_watchers(gid, key);
    }

    fn game_event(&self, ev: &Value) {
        let name = ev["EventName"].as_str().unwrap_or("");
        let at = now();
        if name == "GameEnd" {
            // (the key is read first: a lock taken inside `if let` would be held for the whole block)
            let key = self.rec.lock().game_key.clone();
            if let Some(key) = key {
                let mut i = Map::new();
                i.insert(
                    "result".into(),
                    json!(ev["Result"].as_str().unwrap_or("").to_lowercase()),
                );
                i.insert("game_seconds".into(), ev["EventTime"].clone());
                self.library().set_game(&key, i);
                self.snapshot_scores(&live::LiveClient::new());
                self.save_events();
            }
        }
        let (moment, collector) = {
            let mut r = self.rec.lock();
            r.count_objective(ev);
            r.log_event(ev);
            let m = r.detector.as_mut().and_then(|d| d.on_event(ev, at));
            (m, r.collector.clone())
        };
        if let (Some(m), Some(c)) = (moment.clone(), collector) {
            c.add(m);
        }
        self.feed_event(ev, moment.as_ref());
    }

    fn feed_event(&self, ev: &Value, moment: Option<&Moment>) {
        let r = self.rec.lock();
        let name = ev["EventName"].as_str().unwrap_or("");
        let t = ev["EventTime"].as_f64();
        let me = r.player.clone();
        let note = moment
            .and_then(|m| {
                let mut tags = m.tags.clone();
                tags.sort_by_key(|b| std::cmp::Reverse(b.0));
                tags.into_iter()
                    .find(|t| t.0 >= 40)
                    .map(|t| format!(" — {}", t.1.split(" on ").next().unwrap_or("")))
            })
            .unwrap_or_default();
        let (killer, victim) = (ev["KillerName"].as_str(), ev["VictimName"].as_str());
        let line = match name {
            "ChampionKill" => {
                let assists: Vec<&str> = ev["Assisters"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                let kind = if same_player(killer, me.as_deref()) {
                    "kill"
                } else if same_player(victim, me.as_deref()) {
                    "death"
                } else if assists.iter().any(|a| same_player(Some(a), me.as_deref())) {
                    "assist"
                } else {
                    "other"
                };
                Some((format!("{} killed {}{note}", r.who(killer), r.who(victim)), kind))
            }
            "Multikill" => {
                let n = match ev["KillStreak"].as_i64().unwrap_or(2) {
                    2 => "Double",
                    3 => "Triple",
                    4 => "Quadra",
                    _ => "Penta",
                };
                Some((
                    format!("{} — {n} Kill", r.who(killer)),
                    if same_player(killer, me.as_deref()) {
                        "kill"
                    } else {
                        "other"
                    },
                ))
            }
            "DragonKill" | "BaronKill" | "HeraldKill" | "HordeKill" | "AtakhanKill" => {
                let label = match name {
                    "HordeKill" => "Void Grubs",
                    "HeraldKill" => "Rift Herald",
                    n => n.trim_end_matches("Kill"),
                };
                let verb = if ev["Stolen"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")) {
                    "STOLE"
                } else {
                    "took"
                };
                Some((format!("{} {verb} {label}", r.who(killer)), "objective"))
            }
            "FirstBlood" => Some((format!("First blood: {}", r.who(ev["Recipient"].as_str())), "info")),
            "Ace" => Some((format!("Ace by {}", r.who(ev["Acer"].as_str())), "info")),
            "InhibKilled" => Some(("Inhibitor destroyed".into(), "info")),
            "GameEnd" => Some((
                if ev["Result"].as_str().unwrap_or("").eq_ignore_ascii_case("win") {
                    "Victory"
                } else {
                    "Defeat"
                }
                .into(),
                "info",
            )),
            _ => None,
        };
        drop(r);
        if let Some((text, kind)) = line {
            self.feed(&text, kind, t);
        }
    }

    fn game_ended(&self) {
        let collector = self.rec.lock().collector.clone();
        if let Some(c) = collector {
            c.flush();
        }
        self.save_events();
        let (key, full, clips, kept) = {
            let mut r = self.rec.lock();
            let full = r.session.as_ref().is_some_and(|s| s.mode == "editor");
            let key = r.game_key.clone();
            if self.settings.bool("rec_auto") && full {
                if let Some(k) = &key {
                    self.smart_after.lock().insert(k.clone());
                }
            } // made once the full game is saved
            self.stop_capture(&mut r, true);
            r.in_game = false;
            (
                key,
                full,
                std::mem::take(&mut r.game_clips),
                std::mem::take(&mut r.smart_parts),
            )
        };
        self.feed("Game ended", "info", None);
        if self.settings.bool("rec_auto") && !full && !kept.is_empty() {
            let (app, k) = (self.me(), key.clone());
            let temp = data_dir().join("smart").join(safe(key.as_deref().unwrap_or("game")));
            std::thread::spawn(move || app.smart_from_clips(k, kept, temp));
        }
        let app = self.me();
        std::thread::spawn(move || app.cleanup());
        let app = self.me();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(120));
            app.weekly_check();
        });
        if let Some(k) = key.clone() {
            let app = self.me();
            std::thread::spawn(move || app.backfill_queues(Some(&k)));
        }
        if self.settings.str("keep_games") == "ask" {
            if let Some(k) = &key {
                self.library().set_game(k, obj(json!({"pending": true})));
            }
        }
        self.session_summary(key.as_deref(), &clips);
    }

    fn save_events(&self) {
        let r = self.rec.lock();
        let (Some(key), Some(evs)) = (r.game_key.clone(), r.events.clone()) else {
            return;
        };
        let mut i = Map::new();
        i.insert("events".into(), json!(evs));
        if let Some((w, g)) = r.clock {
            i.insert("clock0".into(), json!(((w - g) * 100.0).round() / 100.0));
        }
        drop(r);
        self.library().set_game(&key, i);
    }

    /// Remember your KDA/CS and the whole scoreboard (the game's API vanishes after the game).
    fn snapshot_scores(&self, client: &live::LiveClient) {
        let players = client.players();
        let (key, me, teams) = {
            let mut r = self.rec.lock();
            if let Some(g) = client.game_time() {
                r.clock = Some((now(), g));
            }
            (r.game_key.clone(), r.player.clone(), r.objectives.clone())
        };
        let Some(key) = key else { return };
        if players.is_empty() {
            return;
        }
        let spell = |s: &Value| {
            s["rawDisplayName"]
                .as_str()
                .and_then(|r| r.split('_').find(|p| p.starts_with("Summoner")).map(String::from))
        };
        let raw_id = |p: &Value| {
            p["rawChampionName"]
                .as_str()
                .filter(|r| r.starts_with("game_character"))
                .and_then(|r| r.rsplit('_').next().map(String::from))
        };
        let rows: Vec<BoardPlayer> = players
            .iter()
            .map(|p| {
                let sc = &p["scores"];
                let items: Vec<Option<i64>> = (0..7)
                    .map(|slot| {
                        p["items"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|it| it["slot"].as_i64() == Some(slot))
                            .and_then(|it| it["itemID"].as_i64())
                    })
                    .collect();
                BoardPlayer {
                    name: p["riotIdGameName"]
                        .as_str()
                        .or(p["summonerName"].as_str())
                        .unwrap_or("")
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .into(),
                    tag: p["riotIdTagLine"].as_str().unwrap_or("").into(),
                    champion: p["championName"].as_str().map(String::from),
                    champion_id: raw_id(p),
                    team: p["team"].as_str().map(String::from),
                    position: p["position"].as_str().unwrap_or("").into(),
                    level: p["level"].as_i64(),
                    bot: p["isBot"].as_bool().unwrap_or(false),
                    k: sc["kills"].as_i64().unwrap_or(0),
                    d: sc["deaths"].as_i64().unwrap_or(0),
                    a: sc["assists"].as_i64().unwrap_or(0),
                    cs: sc["creepScore"].as_i64().unwrap_or(0),
                    wards: sc["wardScore"].as_f64().unwrap_or(0.0).round() as i64,
                    items,
                    spells: [
                        spell(&p["summonerSpells"]["summonerSpellOne"]),
                        spell(&p["summonerSpells"]["summonerSpellTwo"]),
                    ],
                    keystone: p["runes"]["keystone"]["id"].as_i64(),
                    secondary: p["runes"]["secondaryRuneTree"]["id"].as_i64(),
                    me: same_player(p["riotId"].as_str().or(p["summonerName"].as_str()), me.as_deref()),
                    extra: Map::new(),
                }
            })
            .collect();
        let mut i = Map::new();
        i.insert(
            "board".into(),
            json!(Scoreboard {
                players: rows,
                teams,
                extra: Map::new()
            }),
        );
        let lib = self.library();
        lib.set_game(&key, i);
        if let Some(p) = players
            .iter()
            .find(|p| same_player(p["riotId"].as_str().or(p["summonerName"].as_str()), me.as_deref()))
        {
            let sc = &p["scores"];
            let mut items: Vec<&Value> = p["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|it| it["itemID"].as_i64().is_some())
                .collect();
            items.sort_by_key(|it| it["slot"].as_i64().unwrap_or(0));
            let typed_items: Vec<PlayerItem> = items
                .iter()
                .map(|it| PlayerItem {
                    id: it["itemID"].as_i64(),
                    name: it["displayName"].as_str().map(String::from),
                    slot: it["slot"].as_i64(),
                    extra: Map::new(),
                })
                .collect();
            let mut i = obj(json!({
                "kills": sc["kills"].as_i64().unwrap_or(0), "deaths": sc["deaths"].as_i64().unwrap_or(0),
                "assists": sc["assists"].as_i64().unwrap_or(0), "cs": sc["creepScore"].as_i64().unwrap_or(0),
                "wards": sc["wardScore"].as_f64().unwrap_or(0.0).round() as i64, "level": p["level"], "champion": p["championName"],
                "items": typed_items,
                "skin_id": p["skinID"], "champion_id": raw_id(p),
            }));
            i.retain(|_, v| !v.is_null() || true);
            lib.set_game(&key, i);
            let gt = self.rec.lock().game_clock(now());
            if let Some(gt) = gt {
                lib.add_game_point(
                    &key,
                    TimelinePoint {
                        t: num_f64(gt.round()),
                        k: Some(sc["kills"].as_i64()),
                        d: Some(sc["deaths"].as_i64()),
                        a: Some(sc["assists"].as_i64()),
                        cs: Some(sc["creepScore"].as_i64()),
                        extra: Map::new(),
                    },
                );
            }
        }
    }

    /// Your HP, twice a second (close escapes, outplays, the seconds you were dead), plus a scoreboard
    /// snapshot every 30 s.
    fn poll_health(&self, game_id: u64) {
        let client = live::LiveClient::new();
        let mut last = now();
        loop {
            {
                let r = self.rec.lock();
                if !r.in_game || r.game_id != game_id {
                    return;
                }
            }
            if now() - last > 30.0 {
                last = now();
                self.snapshot_scores(&client);
                self.save_events();
            }
            let ratio = client.health_ratio();
            let (moment, collector) = {
                let mut r = self.rec.lock();
                let t = now();
                let dead = ratio.is_some_and(|x| x <= 0.0);
                if dead && r.dead_since.is_none() {
                    r.dead_since = Some(t);
                } else if !dead {
                    if let Some(since) = r.dead_since.take() {
                        r.dead_times.push((since, t));
                        if let Some(k) = r.game_key.clone() {
                            let mut i = Map::new();
                            let list: Vec<Value> = r
                                .dead_times
                                .iter()
                                .rev()
                                .take(200)
                                .rev()
                                .map(|(a, b)| json!([a, b]))
                                .collect();
                            i.insert("dead".into(), json!(list));
                            self.library().set_game(&k, i);
                        }
                    }
                }
                let escapes = self.settings.bool("clip_escapes") || self.settings.bool("clip_kills");
                let m = if r.collector.is_some() && escapes {
                    r.detector.as_mut().and_then(|d| d.on_health(ratio, t))
                } else {
                    None
                };
                (m, r.collector.clone())
            };
            if let (Some(m), Some(c)) = (moment, collector) {
                c.add(m);
                self.feed("Close escape", "escape", None);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    // -- capture ----------------------------------------------------------------------------------
    fn start_capture(&self, r: &mut Rec) {
        let s = &self.settings;
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        if !s.bool("enabled") || r.session.is_some() {
            return;
        }
        let (mut hwnd, mut pid) = (None, None);
        if s.str("capture_target") == "game" || s.str("audio_source") == "game" {
            for _ in 0..6 {
                // the window can appear a moment after the API
                (hwnd, pid) = find_game();
                if hwnd.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let window = if s.str("capture_target") == "game" && !r.force_screen {
            hwnd
        } else {
            None
        };
        let cfg = CaptureConfig {
            ffmpeg,
            encoder: self.encoder(),
            fps: s.int("fps") as u32,
            quality: s.str("quality"),
            monitor: s.int("monitor") as u32,
            keyframe_seconds: 2,
            cursor: s.bool("show_cursor"),
            window,
        };
        let work = data_dir()
            .join("buffer")
            .join(Local::now().format("%Y%m%d_%H%M%S").to_string());
        let full = s.bool("rec_full");
        let mut session = CaptureSession::new(cfg, work.clone(), if full { None } else { Some(RING_SECONDS) });
        session.game_audio = s.bool("game_audio");
        session.microphone = Some(s.str("microphone")).filter(|m| !m.is_empty());
        session.audio_pid = if s.str("audio_source") == "game" { pid } else { None };
        session.game_volume = s.int("game_volume") as u32;
        session.mode = if full { "editor" } else { "clips" };
        if let Err(e) = session.start() {
            *self.error.lock() = Some(format!("Couldn't start recording: {e}"));
            return;
        }
        if full {
            // a note so the game can be recovered after a crash
            let marker = FullGameMarker {
                champion: r.champion(),
                game: r.game_key.clone(),
                started: Some(now()),
                extra: Map::new(),
            };
            let _ = std::fs::write(
                work.join("full.json"),
                serde_json::to_string(&marker).unwrap_or_default(),
            );
        }
        let level = if full {
            0.5
        } else {
            threshold(&s.str("sensitivity")).min(threshold(&s.str("smart_sensitivity")))
        };
        let app = self.me();
        r.collector = Some(Collector::new(
            Box::new(move |a, b, meta| app.on_window(a, b, meta)),
            s.int("pre_seconds") as f64,
            s.int("post_seconds") as f64,
            level,
            RING_SECONDS as f64 - 10.0,
            s.bool("clip_fights") || s.bool("smart_fights") || full,
        ));
        let mut err = session.audio_note.clone();
        if s.str("capture_target") == "game" && window.is_none() {
            err = Some("League window not found — recording the whole screen".into());
        }
        *self.error.lock() = err;
        r.session = Some(session);
        r.restarts = 0;
        let app = self.me();
        std::thread::spawn(move || app.voice_start()); // "clip that", while you play
    }

    fn stop_capture(&self, r: &mut Rec, assemble: bool) {
        self.voice_stop();
        r.collector = None;
        let Some(mut session) = r.session.take() else { return };
        session.stop();
        if assemble && session.mode == "editor" {
            let (app, work, champ, key) = (self.me(), session.work_dir.clone(), r.champion(), r.game_key.clone());
            std::thread::spawn(move || app.assemble(&work, champ, key, "Full game", None));
        } else {
            let _ = std::fs::remove_dir_all(&session.work_dir);
        }
    }

    /// Join a finished full game into one video, add it to the library and link it to its match.
    fn assemble(
        &self,
        work: &Path,
        champ: Option<String>,
        game_key: Option<String>,
        title: &str,
        started: Option<f64>,
    ) {
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        self.task("Saving full game…", || {
            let stamp = local_stamp(started, "%Y-%m-%d %H.%M");
            let lib = self.library();
            let out = lib.folder.join(safe(&format!(
                "{stamp} Game{}.mp4",
                champ.as_ref().map(|c| format!(" - {c}")).unwrap_or_default()
            )));
            let _ = std::fs::create_dir_all(&lib.folder);
            let segs = capture::segments_in(work);
            // the wall-clock time of the video's first frame: the first segment's end minus its length
            let video_t0 = segs.first().map(|(t, p)| t - probe_duration(&ffmpeg, p));
            if capture::save_full(&ffmpeg, work, &out) {
                if let Some(k) = &game_key {
                    if lib.game(k).is_some_and(|g| g["discarded"] == true) {
                        let _ = std::fs::remove_file(&out);
                        let _ = std::fs::remove_dir_all(work);
                        return;
                    }
                    let mut i = Map::new();
                    if let Some(name) = out.file_name() {
                        i.insert("video".into(), json!(name.to_string_lossy()));
                    }
                    i.insert("video_t0".into(), json!(video_t0));
                    lib.set_game(k, i);
                }
                let dur = probe_duration(&ffmpeg, &out);
                if let Some(stem) = out.file_stem() {
                    make_thumbnail(
                        &ffmpeg,
                        &out,
                        &lib.thumbs().join(format!("{}.jpg", stem.to_string_lossy())),
                        (dur / 2.0).min(60.0),
                    );
                }
                lib.add(
                    &out,
                    obj(json!({"title": title, "kind": "game", "champion": champ, "duration": dur, "game": game_key})),
                );
                self.notify(
                    &format!(
                        "Saved {} ({}:{:02})",
                        title.to_lowercase(),
                        (dur / 60.0) as u64,
                        (dur % 60.0) as u64
                    ),
                    false,
                );
                let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned());
                self.enforce_storage(out_name.as_deref());
                if let Some(k) = &game_key {
                    if self.smart_after.lock().remove(k) {
                        self.smart_video(k);
                    }
                }
            } else {
                self.notify("Couldn't save the full game", true);
            }
            let _ = std::fs::remove_dir_all(work);
        });
    }

    /// Startup: full games left by a crash or forced quit become videos; plain replay buffers are deleted.
    fn recover_buffers(&self) {
        let root = data_dir().join("buffer");
        let Ok(rd) = std::fs::read_dir(&root) else { return };
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            let segs = capture::segments_in(&d);
            if segs.last().is_some_and(|(t, _)| now() - t < 15.0) {
                continue;
            } // something is still writing here
            let marker = d.join("full.json");
            if self.ffmpeg.is_some() && marker.exists() && !segs.is_empty() {
                let info: FullGameMarker = std::fs::read_to_string(&marker)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                let app = self.me();
                std::thread::spawn(move || app.assemble(&d, info.champion, info.game, "Recovered game", info.started));
            } else {
                let _ = std::fs::remove_dir_all(&d);
            }
        }
    }

    /// Quitting: save what's open (highlights, the full game) and let running exports finish first.
    pub fn shutdown(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        self.hotkey.lock().stop();
        self.voice_stop();
        let collector = self.rec.lock().collector.clone();
        if let Some(c) = collector {
            c.flush();
        }
        let (work, champ, key) = {
            let mut r = self.rec.lock();
            r.collector = None;
            match r.session.take() {
                Some(mut s) => {
                    s.stop();
                    (
                        if s.mode == "editor" {
                            Some(s.work_dir.clone())
                        } else {
                            let _ = std::fs::remove_dir_all(&s.work_dir);
                            None
                        },
                        r.champion(),
                        r.game_key.clone(),
                    )
                }
                None => (None, None, None),
            }
        };
        if let Some(w) = work {
            self.assemble(&w, champ, key, "Full game", None);
        }
        let until = std::time::Instant::now() + Duration::from_secs(600); // never cut off a full game or video that's still saving
        while !self.tasks.lock().is_empty() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// ffmpeg stopped mid-game: restart it (up to 3 times; window capture falls back to the screen).
    fn watchdog(&self) {
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let mut r = self.rec.lock();
            let stopped = r.in_game && r.session.as_mut().is_some_and(|s| !s.running());
            if !stopped {
                continue;
            }
            let (last, windowed) = r
                .session
                .as_ref()
                .map(|s| (s.last_error(), s.cfg.window.is_some()))
                .unwrap_or_default();
            let msg = format!(
                "Capture stopped: {}",
                Some(last)
                    .filter(|e| !e.is_empty())
                    .unwrap_or_else(|| "unknown error".into())
            );
            eprintln!("{msg}");
            *self.error.lock() = Some(msg);
            if r.restarts < 3 {
                let restarts = r.restarts + 1;
                if windowed {
                    r.force_screen = true;
                }
                self.stop_capture(&mut r, true);
                self.start_capture(&mut r);
                r.restarts = restarts;
            }
        }
    }

    // -- highlights and clips -----------------------------------------------------------------------
    /// A finished highlight window:
    /// - Full game: a marker for the editor (every moment; you filter there).
    /// - Clips: a clip file, when it's a highlight you keep.
    /// - Smart clipper without Full game: the clip (or, without Clips, a copy kept aside) goes into the
    ///   video it makes after the game. With Full game it picks from the markers once the game is saved.
    fn on_window(&self, start: f64, end: f64, meta: HighlightMeta) {
        let full = {
            let r = self.rec.lock();
            match &r.session {
                Some(s) => s.mode == "editor",
                None => return,
            }
        };
        if full {
            self.add_moment(start, end, &meta);
        }
        let meta_val = serde_json::to_value(&meta).unwrap_or_default();
        let to_video = self.settings.bool("rec_auto") && !full && self.wants_scored(&meta_val, "smart");
        if self.settings.bool("rec_clips") && self.wants_scored(&meta_val, "clips") {
            self.save_clip(
                start,
                end,
                &meta.title,
                &meta.kind,
                meta.key_at,
                meta.score,
                meta.tags,
                to_video,
            );
        } else if to_video {
            self.smart_keep(start, end, &meta);
        }
    }

    fn part_meta(meta: &HighlightMeta, clip_start: f64) -> PartMeta {
        PartMeta {
            key: (meta.key_at - clip_start).max(0.0),
            score: meta.score.unwrap_or(0.0),
            kind: meta.kind.clone(),
            kinds: if meta.kinds.is_empty() {
                vec![meta.kind.clone()]
            } else {
                meta.kinds.clone()
            },
            manual: meta.kind == "manual",
            extra: Map::new(),
        }
    }

    /// A highlight kept aside (not in your library) for the Smart clipper's video.
    fn smart_keep(&self, start: f64, end: f64, meta: &HighlightMeta) {
        let (ffmpeg, work, seg, key, n) = {
            let r = self.rec.lock();
            let Some(s) = &r.session else { return };
            (
                s.cfg.ffmpeg.clone(),
                s.work_dir.clone(),
                s.seg_seconds(),
                r.game_key.clone(),
                r.smart_parts.len(),
            )
        };
        let d = data_dir().join("smart").join(safe(key.as_deref().unwrap_or("game")));
        let _ = std::fs::create_dir_all(&d);
        let out = d.join(format!("{n:03}.mp4"));
        if let Some(cs) = capture::save_range(&ffmpeg, &work, seg, &out, start, end) {
            let mut r = self.rec.lock();
            r.smart_parts.push((start, out, Self::part_meta(meta, cs)));
            r.game_clips.push(GameClipSummary {
                marker: false,
                title: meta.title.clone(),
                kind: meta.kind.clone(),
                score: meta.score.unwrap_or(5.0),
                at: Some(start),
                extra: Map::new(),
            });
            drop(r);
            self.notify(&format!("Highlight: {}", meta.title), false);
        }
    }

    /// Mark a moment on the full recording for the editor.
    fn add_moment(&self, start: f64, end: f64, meta: &HighlightMeta) {
        let kind = meta.kind.as_str();
        let score = meta.score;
        let meta_val = serde_json::to_value(meta).unwrap_or_default();
        // pre-pick what clears your "What to keep" level; deaths and assists are there to filter
        let picked = kind == "manual"
            || (kind != "death"
                && kind != "assist"
                && score.unwrap_or(0.0) * self.likes(&meta_val) >= threshold(&self.settings.str("smart_sensitivity")));
        let mut r = self.rec.lock();
        let Some(key) = r.game_key.clone() else { return };
        let key_at = meta.key_at;
        let id: String = format!("{:x}", (now() * 1e6) as u64 ^ (std::process::id() as u64) << 20)
            .chars()
            .rev()
            .take(10)
            .collect();
        let m = SavedMoment {
            id,
            start,
            end,
            key: key_at,
            title: meta.title.clone(),
            kind: kind.into(),
            kinds: if meta.kinds.is_empty() {
                vec![kind.into()]
            } else {
                meta.kinds.clone()
            },
            score: score.and_then(serde_json::Number::from_f64),
            tags: meta.tags.clone(),
            game_time: r.game_clock(key_at).and_then(serde_json::Number::from_f64),
            picked,
            extra: Map::new(),
        };
        r.moments.push(m);
        r.game_clips.push(GameClipSummary {
            marker: true,
            title: meta.title.clone(),
            kind: kind.into(),
            score: score.unwrap_or(5.0),
            at: None,
            extra: Map::new(),
        });
        let mut i = Map::new();
        i.insert("moments".into(), json!(r.moments));
        drop(r);
        self.library().set_game(&key, i);
        self.notify(&format!("Key moment: {}", meta.title), false);
    }

    /// The save-clip shortcut (or "clip that").
    pub fn save_manual(&self) -> bool {
        let (has_session, full_key) = {
            let r = self.rec.lock();
            (
                r.session.is_some(),
                r.session
                    .as_ref()
                    .filter(|s| s.ring_seconds.is_none())
                    .and(r.game_key.clone()),
            )
        };
        if !has_session {
            let skipped = self.rec.lock().skipped.clone();
            self.notify(
                &match skipped {
                    Some(n) => format!("Not recording — {n} is off in Settings › Recording"),
                    None => "Not recording — clips are available during a game".into(),
                },
                true,
            );
            return false;
        }
        if self.settings.bool("sound_on_save") {
            crate::winutil::play_saved_sound();
        }
        let t = now();
        let secs = self.settings.int("manual_seconds") as f64;
        let manual = HighlightMeta {
            title: "Saved moment".into(),
            kind: "manual".into(),
            kinds: vec!["manual".into()],
            score: None,
            tags: vec![],
            force: false,
            key_at: t - 2.0,
            extra: Map::new(),
        };
        let marked = full_key.is_some();
        if marked {
            self.add_moment(t - secs, t, &manual);
        }
        if !self.settings.bool("rec_clips") {
            if !marked && self.settings.bool("rec_auto") {
                // only the Smart clipper: it goes in its video
                let app = self.me();
                std::thread::spawn(move || app.smart_keep(t - secs, t, &manual));
                return true;
            }
            if !marked {
                self.notify("Shortcut clips are off. Turn on Clips in Settings", true);
            }
            return marked;
        }
        let app = self.me();
        std::thread::spawn(move || app.save_clip(t - secs, t, "Saved moment", "manual", t - 2.0, None, vec![], false));
        true
    }

    // Existing internal helper; bundling parameters into a struct would add churn without clarity.
    #[allow(clippy::too_many_arguments)]
    fn save_clip(
        &self,
        start: f64,
        end: f64,
        title: &str,
        kind: &str,
        key_at: f64,
        score: Option<f64>,
        tags: Vec<String>,
        smart: bool,
    ) {
        let (ffmpeg, work, seg, champ, key, game_time, editor) = {
            let r = self.rec.lock();
            let Some(s) = &r.session else { return };
            (
                s.cfg.ffmpeg.clone(),
                s.work_dir.clone(),
                s.seg_seconds(),
                r.champion(),
                r.game_key.clone(),
                r.game_clock(key_at),
                s.mode == "editor",
            )
        };
        let lib = self.library();
        let stamp = Local::now().format("%Y-%m-%d %H.%M.%S");
        let out = lib.folder.join(safe(&format!(
            "{stamp} {title}{}.mp4",
            champ.as_ref().map(|c| format!(" - {c}")).unwrap_or_default()
        )));
        let _ = std::fs::create_dir_all(&lib.folder);
        let Some(clip_start) = capture::save_range(&ffmpeg, &work, seg, &out, start, end) else {
            self.notify("Couldn't save clip", true);
            return;
        };
        let dur = Some(probe_duration(&ffmpeg, &out))
            .filter(|d| *d > 0.0)
            .unwrap_or(end - start);
        if let Some(stem) = out.file_stem() {
            make_thumbnail(
                &ffmpeg,
                &out,
                &lib.thumbs().join(format!("{}.jpg", stem.to_string_lossy())),
                (key_at - clip_start).max(0.5).min(dur - 0.2),
            );
        }
        lib.add(
            &out,
            obj(
                json!({"title": title, "kind": kind, "champion": champ, "duration": dur, "score": score,
            "tags": tags, "game": key, "game_time": game_time}),
            ),
        );
        {
            let mut r = self.rec.lock();
            r.game_clips.push(GameClipSummary {
                marker: false,
                title: title.into(),
                kind: kind.into(),
                score: score.unwrap_or(5.0),
                at: Some(start),
                extra: Map::new(),
            });
            if smart || (kind == "manual" && !editor && self.settings.bool("rec_auto")) {
                // also goes in the Smart clipper's video
                let hm = HighlightMeta {
                    title: title.into(),
                    kind: kind.into(),
                    kinds: vec![kind.into()],
                    score,
                    tags: vec![],
                    force: false,
                    key_at,
                    extra: Map::new(),
                };
                r.smart_parts
                    .push((start, out.clone(), Self::part_meta(&hm, clip_start)));
            }
        }
        let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned());
        self.enforce_storage(out_name.as_deref());
        self.tell(&format!("Saved: {title}"), false, true);
    }

    /// Settings › Record games automatically, switched mid-game.
    pub fn enabled_changed(&self) {
        let collector = self.rec.lock().collector.clone();
        let mut r = self.rec.lock();
        if !r.in_game || r.skipped.is_some() {
            return;
        }
        if self.settings.bool("enabled") {
            self.start_capture(&mut r);
        } else {
            drop(r);
            if let Some(c) = collector {
                c.flush();
            }
            let mut r = self.rec.lock();
            self.stop_capture(&mut r, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("clipco-rec-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_rec() -> Rec {
        let mut r = Rec {
            player: Some("Me#NA1".into()),
            ..Default::default()
        };
        r.champions.insert(name_key("Me#NA1"), "Ahri".into());
        r.champions.insert(name_key("Ally#NA1"), "Lee Sin".into());
        r.champions.insert(name_key("Foe#NA1"), "Zed".into());
        r.teams.insert(name_key("Me#NA1"), "ORDER".into());
        r.teams.insert(name_key("Ally#NA1"), "ORDER".into());
        r.teams.insert(name_key("Foe#NA1"), "CHAOS".into());
        r
    }

    #[test]
    fn helpers_safe_local_stamp_and_obj() {
        assert_eq!(safe("  Ahri: Pentakill? <2026>  "), "Ahri Pentakill 2026");
        let ts = 1_700_000_000.0;
        let expected = Local
            .timestamp_opt(ts as i64, 0)
            .single()
            .unwrap()
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(local_stamp(Some(ts), "%Y-%m-%d"), expected);
        assert!(obj(json!(123)).is_empty());
        assert_eq!(obj(json!({"a": 1}))["a"], json!(1));
    }

    #[test]
    fn rec_who_champion_and_game_clock() {
        let mut r = sample_rec();
        assert_eq!(r.champion().as_deref(), Some("Ahri"));
        assert_eq!(r.who(Some("Me#NA1")), "Ahri");
        assert_eq!(r.who(Some("Stranger#EUW")), "Stranger");
        assert_eq!(r.who(Some("Minion_T100L1")), "Minion");
        assert_eq!(r.who(Some("SRU_Dragon_Elder")), "Monster");
        assert_eq!(r.who(Some("Turret_T1_L_03_A")), "Turret");
        assert_eq!(r.who(None), "?");
        assert_eq!(r.who(Some("")), "?");

        assert!(r.game_clock(100.0).is_none());
        r.clock = Some((100.0, 60.0));
        assert_eq!(r.game_clock(115.5), Some(75.5));
        assert_eq!(r.game_clock(10.0), Some(0.0));
    }

    #[test]
    fn rec_credit_objectives_and_log_event() {
        let mut r = sample_rec();
        r.events = Some(vec![]);
        for t in ["ORDER", "CHAOS"] {
            r.objectives
                .insert(t.into(), OBJ_KEYS.iter().map(|k| ((*k).into(), 0)).collect());
        }

        let kill = json!({"EventName": "ChampionKill", "EventTime": 61.26, "KillerName": "Me#NA1", "VictimName": "Foe#NA1", "Assisters": ["Ally#NA1"]});
        let turret = json!({"EventName": "TurretKilled", "EventTime": 300.0, "TurretKilled": "Turret_T1_L_03_A", "KillerName": "Minion_T200"});
        let dragon = json!({"EventName": "DragonKill", "EventTime": 420.0, "KillerName": "Foe#NA1", "DragonType": "Fire", "Stolen": "True"});
        let unknown = json!({"EventName": "GameStart", "EventTime": 0.0});

        assert_eq!(r.credit(&kill), (Some("kills"), Some("ORDER".into())));
        assert_eq!(r.credit(&turret), (Some("towers"), Some("CHAOS".into())));
        assert_eq!(r.credit(&dragon), (Some("dragons"), Some("CHAOS".into())));
        assert_eq!(r.credit(&unknown), (None, None));

        for ev in [&kill, &turret, &dragon, &unknown] {
            r.count_objective(ev);
            r.log_event(ev);
        }
        assert_eq!(r.objectives["ORDER"]["kills"], 1);
        assert_eq!(r.objectives["CHAOS"]["towers"], 1);
        assert_eq!(r.objectives["CHAOS"]["dragons"], 1);

        let evs = r.events.unwrap();
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[0].t, 61.3);
        assert_eq!(evs[0].me, Some(Some("kill".into())));
        assert_eq!(evs[0].assists, Some(vec!["Lee Sin".into()]));
        assert_eq!(evs[2].stolen, Some(true));
        assert_eq!(evs[2].sub, Some("Fire".into()));
    }

    #[test]
    fn part_meta_and_app_encoder_feed() {
        let meta = HighlightMeta {
            title: "Kill".into(),
            kind: "kill".into(),
            kinds: vec![],
            score: Some(8.5),
            tags: vec![],
            force: false,
            key_at: 12.0,
            extra: Map::new(),
        };
        let pm = App::part_meta(&meta, 10.0);
        assert_eq!(pm.key, 2.0);
        assert_eq!(pm.kinds, vec!["kill".to_string()]);
        assert!(!pm.manual);

        let d = tmp_dir();
        let app = App::for_test(&d);
        assert_eq!(app.encoder(), "libx264");
        *app.encoders.write() = vec!["h264_nvenc".into(), "libx264".into()];
        app.settings.update(&obj(json!({"encoder": "h264_amf"})));
        assert_eq!(app.encoder(), "h264_nvenc");
        app.settings.update(&obj(json!({"encoder": "libx264"})));
        assert_eq!(app.encoder(), "libx264");

        for i in 0..45 {
            app.feed(&format!("ev-{i}"), "info", Some(i as f64));
        }
        let feed = app.feed.lock();
        assert_eq!(feed.len(), 40);
        assert_eq!(feed.front().unwrap()["text"], json!("ev-44"));
    }

    #[test]
    fn recorder_structs_round_trip() {
        // GameEvent: kill with assists & me="kill", kill with nulls & no assists, stolen dragon, old file with extra
        for raw in [
            r#"{"t":61.3,"type":"kill","team":"ORDER","killer":"Ahri","victim":"Zed","vteam":"CHAOS","assists":["Lee Sin"],"me":"kill"}"#,
            r#"{"t":75.0,"type":"kill","team":null,"victim":"Zed","vteam":null,"me":null}"#,
            r#"{"t":420.0,"type":"dragon","team":"CHAOS","killer":"Zed","stolen":true,"sub":"Fire"}"#,
            r#"{"t":430.0,"type":"baron","team":"ORDER","killer":"Ahri","me":"kill","legacy":1}"#,
        ] {
            let ev: GameEvent = serde_json::from_str(raw).unwrap();
            assert_eq!(serde_json::to_string(&ev).unwrap(), raw);
            assert_eq!(
                serde_json::to_value(&ev).unwrap(),
                serde_json::from_str::<Value>(raw).unwrap()
            );
        }

        // PartMeta
        let pm_raw = r#"{"key":2.0,"score":8.5,"kind":"kill","kinds":["kill"],"manual":false,"extra_k":1}"#;
        let pm: PartMeta = serde_json::from_str(pm_raw).unwrap();
        assert_eq!(serde_json::to_string(&pm).unwrap(), pm_raw);
        assert_eq!(
            serde_json::to_value(&pm).unwrap(),
            serde_json::from_str::<Value>(pm_raw).unwrap()
        );

        // GameClipSummary: clip (at present, marker omitted) and marker (marker true, at omitted)
        for raw in [
            r#"{"title":"Solo kill on Zed","kind":"kill","score":4.0,"at":100.5}"#,
            r#"{"marker":true,"title":"Double kill","kind":"kill","score":6.0}"#,
        ] {
            let gc: GameClipSummary = serde_json::from_str(raw).unwrap();
            assert_eq!(serde_json::to_string(&gc).unwrap(), raw);
            assert_eq!(
                serde_json::to_value(&gc).unwrap(),
                serde_json::from_str::<Value>(raw).unwrap()
            );
        }

        // FullGameMarker
        let fg_raw = r#"{"champion":"Ahri","game":"20261202-201500","started":1700000000.0,"old_v":1}"#;
        let fg: FullGameMarker = serde_json::from_str(fg_raw).unwrap();
        assert_eq!(serde_json::to_string(&fg).unwrap(), fg_raw);
        let fg_empty: FullGameMarker = serde_json::from_str("{}").unwrap();
        assert_eq!(fg_empty, FullGameMarker::default());

        // BoardPlayer & Scoreboard
        let bp_raw = r#"{"name":"Me","tag":"EUW","champion":"Ahri","champion_id":"Ahri","team":"ORDER","position":"MIDDLE","level":14,"bot":false,"k":6,"d":1,"a":4,"cs":160,"wards":15,"items":[3089,3020,null,null,null,null,3340],"spells":["SummonerFlash",null],"keystone":8112,"secondary":8200,"me":true,"legacy_row":true}"#;
        let bp: BoardPlayer = serde_json::from_str(bp_raw).unwrap();
        assert_eq!(serde_json::to_string(&bp).unwrap(), bp_raw);
        assert_eq!(
            serde_json::to_value(&bp).unwrap(),
            serde_json::from_str::<Value>(bp_raw).unwrap()
        );

        let sb_val =
            json!({"players": [serde_json::from_str::<Value>(bp_raw).unwrap()], "teams": {"ORDER": {"kills": 10}}});
        let sb: Scoreboard = serde_json::from_value(sb_val.clone()).unwrap();
        assert_eq!(serde_json::to_value(&sb).unwrap(), sb_val);
    }
}
