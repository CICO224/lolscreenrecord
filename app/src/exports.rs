//! Everything that makes or changes videos after a game, ported from the Python engine: the editor's
//! highlight videos (one at a time, in order), the Smart clipper's video, Best of the week, trims,
//! Discord and vertical copies, uploads, reels, storage limits and cleanup, the League client's
//! queue / rank / match history, and the post-game notification.

use chrono::{Datelike, Local, TimeZone};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::capture::{make_thumbnail, now, probe_duration};
use crate::core::App;
use crate::edit::{self, Card, Clip, EditCfg, Music, CARD_SECONDS};
use crate::highlights::threshold;
use crate::lcu;
use crate::settings::data_dir;
use crate::smart::{self, Part, KINDS};

pub type Job = Box<dyn FnOnce() + Send>;

fn safe(name: &str) -> String {
    name.chars()
        .filter(|c| !r#"<>:"/\|?*"#.contains(*c))
        .collect::<String>()
        .trim()
        .to_string()
}
fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}
fn stamp(fmt: &str) -> String {
    Local::now().format(fmt).to_string()
}
fn kinds(m: &Value) -> Value {
    if m["kinds"].is_array() {
        m["kinds"].clone()
    } else {
        json!([m["kind"]])
    }
}

impl App {
    fn me_arc(&self) -> Arc<App> {
        // infallible: App::this is set in App::new before returning Arc<App>, and &self keeps the Arc alive
        self.this.get().and_then(|w| w.upgrade()).expect("app")
    }

    /// Notify: the status line in the window, and a Windows notification when it's worth one.
    pub fn tell(&self, text: &str, error: bool, toast: bool) {
        self.tell_at(text, error, toast, "library");
    }

    /// As `tell`, with the page a click on the notification opens.
    pub fn tell_at(&self, text: &str, error: bool, toast: bool, page: &str) {
        self.notify(text, error);
        if toast && self.settings.bool("notifications") {
            crate::tray::notify("CLIPCO", text, page);
        }
    }

    /// Background work with its label in the status ("Trimming…"); failures are told, never fatal.
    fn job(&self, label: &'static str, f: impl FnOnce(&App) -> Result<(), String> + Send + 'static) {
        let app = self.me_arc();
        std::thread::spawn(move || {
            let id = now().to_bits();
            app.tasks.lock().push((id, label.to_string()));
            if let Err(e) = f(&app) {
                eprintln!("{label} failed: {e}");
                app.tell(&format!("{} failed", label.trim_end_matches('…')), true, true);
            }
            app.tasks.lock().retain(|(i, _)| *i != id);
        });
    }

    /// Highlight videos are made one after another, in the order asked for.
    fn queue_export(&self, job: Job) {
        let mut q = self.exports.lock();
        let tx = q.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("exports".into())
                .spawn(move || {
                    for j in rx {
                        j();
                    }
                })
                .ok();
            tx
        });
        let _ = tx.send(job);
    }

    /// Exports use x264 (much smaller files at the same quality) unless a game is running, where the
    /// GPU encoder keeps exporting from costing frames.
    pub fn edit_cfg(&self) -> Option<EditCfg> {
        let in_game = self.rec.lock().in_game;
        Some(EditCfg {
            ffmpeg: self.ffmpeg.clone()?,
            encoder: if in_game { self.encoder() } else { "libx264".into() },
            fps: self.settings.int("fps") as u32,
        })
    }

    /// "Learn what I like": how much to boost (or lower) a play's score for you.
    pub fn likes(&self, item: &Value) -> f64 {
        if !self.settings.bool("learn") {
            return 1.0;
        }
        if let Some(p) = self.taste.keep_chance(item) {
            return ((0.5 + p) * 1000.0).round() / 1000.0;
        }
        self.taste.factor(&kinds(item))
    }

    /// Is this moment a highlight for the Smart clipper's video ("smart") or for Clips ("clips")?
    pub fn wants_scored(&self, m: &Value, which: &str) -> bool {
        let kind = m["kind"].as_str().unwrap_or("");
        if kind == "manual" {
            return true;
        }
        let prefix = if which == "clips" { "clip_" } else { "smart_" };
        let names = [
            ("kill", "kills"),
            ("fight", "fights"),
            ("objective", "objectives"),
            ("escape", "escapes"),
            ("assist", "assists"),
            ("death", "deaths"),
        ];
        let ks: Vec<String> = kinds(m)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| k.as_str().map(String::from))
            .collect();
        if !ks.iter().any(|k| {
            names
                .iter()
                .any(|(n, s)| n == k && self.settings.bool(&format!("{prefix}{s}")))
        }) {
            return false;
        }
        let level = self.settings.str(if which == "clips" {
            "sensitivity"
        } else {
            "smart_sensitivity"
        });
        kind == "death" || kind == "assist" || m["score"].as_f64().unwrap_or(0.0) * self.likes(m) >= threshold(&level)
    }

    // -- the League client ------------------------------------------------------------------------
    pub fn region(&self) -> String {
        let r = self.settings.str("region");
        if r != "auto" {
            return r;
        }
        self.region_cache
            .get_or_init(|| lcu::detect_region().unwrap_or_else(|| "na".into()))
            .clone()
    }

    /// The queue (and rank) of the game that just started.
    pub fn label_game(&self, key: &str) {
        if let Some(q) = lcu::current_queue() {
            let group = q["queue_group"].as_str().unwrap_or("").to_string();
            self.library().set_game(key, obj(q));
            if let Some(rank) = lcu::current_rank(&group) {
                let mut m = Map::new();
                m.insert("rank".into(), rank);
                self.library().set_game(key, m);
            }
        }
        self.backfill_queues(None);
    }

    /// Label recorded games with their queue (and match id) from the client's history; after a game,
    /// retry until that game shows up there.
    pub fn backfill_queues(&self, wait_for: Option<&str>) {
        for attempt in 0..if wait_for.is_some() { 4 } else { 1 } {
            if wait_for.is_some() {
                std::thread::sleep(std::time::Duration::from_secs(20 + attempt * 40));
            }
            let history = lcu::recent_games();
            if history.is_empty() {
                continue;
            }
            let lib = self.library();
            let games = lib.games_all();
            let found = lcu::match_history(&games, &history);
            let hit = wait_for.is_none_or(|w| found.iter().any(|(k, _)| k == w));
            for (k, info) in found {
                lib.set_game(&k, info);
            }
            if hit || wait_for.is_some_and(|w| games.iter().any(|g| g["key"] == w && !g["queue"].is_null())) {
                return;
            }
        }
    }

    /// A game's kills and objectives for Review: logged during the game, or once from the client.
    pub fn review_full(&self, key: &str) -> Value {
        let out = self.review(key);
        if out["source"].as_str().is_some() {
            return out;
        }
        let Some(g) = self.library().game(key) else { return out };
        {
            let mut tried = self.review_tried.lock();
            let live = {
                let r = self.rec.lock();
                r.in_game && r.game_key.as_deref() == Some(key)
            };
            if tried.get(key).is_some_and(|t| now() - t < 60.0) || live {
                return out;
            }
            tried.insert(key.to_string(), now());
        }
        let mut g = g;
        if g["game_id"].is_null() {
            self.backfill_queues(None);
            g = self.library().game(key).unwrap_or(g);
        }
        let Some(id) = g["game_id"].as_i64() else { return out };
        let Some(r) = lcu::game_timeline(id, |k| self.ddragon.champion_name(k), g["player"].as_str()) else {
            return out;
        };
        let mut events: Vec<Value> = r["events"].as_array().cloned().unwrap_or_default();
        if events.is_empty() {
            return out;
        }
        let mut me_team = r["me_team"].clone();
        if me_team.is_null() {
            me_team = out["me_team"].clone();
        }
        if !events.iter().any(|e| !e["me"].is_null()) {
            if let Some(champ) = g["champion"].as_str() {
                // older games don't know your name
                for e in events.iter_mut().filter(|e| e["type"] == "kill") {
                    e["me"] = if e["killer"] == champ {
                        json!("kill")
                    } else if e["victim"] == champ {
                        json!("death")
                    } else if e["assists"].as_array().is_some_and(|a| a.iter().any(|x| x == champ)) {
                        json!("assist")
                    } else {
                        Value::Null
                    };
                }
                if me_team.is_null() {
                    me_team = events
                        .iter()
                        .find(|e| e["me"] == "kill")
                        .map(|e| e["team"].clone())
                        .or_else(|| events.iter().find(|e| e["me"] == "death").map(|e| e["vteam"].clone()))
                        .unwrap_or(Value::Null);
                }
            }
        }
        let mut m = Map::new();
        m.insert("events_client".into(), json!(events));
        m.insert("me_team".into(), me_team.clone());
        self.library().set_game(key, m);
        json!({"events": events, "source": "client", "me_team": me_team, "clock0": out["clock0"]})
    }

    /// The rank for a ranked game's title card: saved when it was played, or (older games) the
    /// account's rank now, if the client is open.
    pub fn rank(&self, key: &str) -> Option<Value> {
        let g = self.library().game(key)?;
        let group = g["queue_group"].as_str()?;
        if group != "solo" && group != "flex" {
            return None;
        }
        if !g["rank"].is_null() {
            return Some(g["rank"].clone());
        }
        let r = lcu::current_rank(group)?;
        let mut m = Map::new();
        m.insert("rank".into(), r.clone());
        self.library().set_game(key, m);
        Some(r)
    }

    fn title_card(&self, g: &Value, mode: &str, show_rank: bool) -> Card {
        let champ = g["champion"].as_str();
        let mut bits = vec![];
        if !g["kills"].is_null() {
            bits.push(format!("{} / {} / {}", g["kills"], g["deaths"], g["assists"]));
        }
        if let Some(t) = g["started"]
            .as_f64()
            .and_then(|t| Local.timestamp_opt(t as i64, 0).single())
        {
            bits.push(t.format("%a %d %b %Y").to_string());
        }
        let rank = if show_rank {
            g["key"].as_str().and_then(|k| self.rank(k))
        } else {
            None
        };
        Card {
            name: champ.unwrap_or("Highlights").into(),
            result: match g["result"].as_str() {
                Some("win") => "Victory".into(),
                Some("lose") => "Defeat".into(),
                _ => {
                    if champ.is_some() {
                        "Highlights".into()
                    } else {
                        String::new()
                    }
                }
            },
            sub: if bits.is_empty() {
                "CLIPCO".into()
            } else {
                bits.join("  ·  ")
            },
            art: champ.and_then(|c| self.ddragon.splash(c, g["skin_id"].as_i64().unwrap_or(0))),
            mode: if mode.is_empty() {
                g["queue_name"].as_str().unwrap_or("")
            } else {
                mode
            }
            .trim()
            .chars()
            .take(40)
            .collect(),
            rank: lcu::rank_text(rank.as_ref()),
            tier: rank.as_ref().and_then(|r| r["tier"].as_str()).unwrap_or("").into(),
        }
    }

    // -- music ------------------------------------------------------------------------------------
    pub fn add_music(&self, src: &Path) -> Option<String> {
        let ext = src.extension()?.to_string_lossy().to_lowercase();
        if !src.is_file()
            || !["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"].contains(&ext.as_str())
            || src.metadata().ok()?.len() > 200_000_000
        {
            return None;
        }
        let folder = data_dir().join("music");
        std::fs::create_dir_all(&folder).ok()?;
        let dest = folder.join(safe(&src.file_name()?.to_string_lossy()));
        if std::fs::canonicalize(src).ok() != std::fs::canonicalize(&dest).ok() {
            std::fs::copy(src, &dest).ok()?;
        }
        Some(format!("user:{}", dest.file_name()?.to_string_lossy()))
    }
    pub fn remove_music(&self, id: &str) -> bool {
        if !id.starts_with("user:") {
            return false;
        }
        match self.music_path(id) {
            Some(p) => std::fs::remove_file(p).is_ok(),
            None => false,
        }
    }
    fn music_opts(&self, m: &Value) -> Option<Music> {
        let path = self.music_path(m["id"].as_str()?)?;
        let num =
            |k: &str, d: f64, lo: f64, hi: f64| m[k].as_f64().filter(|v| v.is_finite()).map_or(d, |v| v.clamp(lo, hi));
        Some(Music {
            path,
            volume: num("volume", 0.6, 0.0, 1.5),
            game: num("game", 1.0, 0.0, 1.5),
            start: num("start", 0.0, 0.0, 36000.0),
            at: num("at", 0.0, 0.0, 36000.0),
            duck: m["duck"].as_bool().unwrap_or(true),
        })
    }

    // -- the editor's highlight videos -----------------------------------------------------------------
    /// The game and its pieces, from the editor's [start, end] list (seconds into the full video).
    fn parts(&self, key: &str, ranges: &[Value]) -> (Option<Value>, Vec<Clip>) {
        let lib = self.library();
        let g = lib.game(key);
        let Some(video) = g.as_ref().and_then(|g| g["video"].as_str()).and_then(|v| lib.path(v)) else {
            return (g, vec![]);
        };
        if self.ffmpeg.is_none() {
            return (g, vec![]);
        }
        let clips = ranges
            .iter()
            .take(60)
            .filter_map(|r| {
                let (a, b) = (r.get(0)?.as_f64()?.max(0.0), r.get(1)?.as_f64()?);
                (a.is_finite() && b.is_finite() && b - a >= 0.5).then(|| Clip {
                    path: video.clone(),
                    start: Some(a),
                    length: Some(b - a),
                })
            })
            .collect();
        (g, clips)
    }

    pub fn loudness(&self, key: &str, ranges: &[Value]) -> Option<f64> {
        let (_, parts) = self.parts(key, ranges);
        if parts.is_empty() {
            None
        } else {
            edit::game_loudness(self.ffmpeg.as_ref()?, &parts)
        }
    }

    // Public export entry point matching the HTTP API payload fields directly.
    #[allow(clippy::too_many_arguments)]
    pub fn export_highlights(
        &self,
        key: &str,
        ranges: &[Value],
        intro: bool,
        title: &str,
        music: &Value,
        vertical: Option<f64>,
        mode: &str,
        show_rank: bool,
        batch: Option<(i64, i64)>,
    ) -> bool {
        let (g, parts) = self.parts(key, ranges);
        if parts.is_empty() {
            return false;
        }
        self.taste_export(g.as_ref(), ranges);
        let card = if intro {
            Some(self.title_card(g.as_ref().unwrap_or(&Value::Null), mode, show_rank))
        } else {
            None
        };
        self.export_parts(
            g.unwrap_or(Value::Null),
            Some(key.to_string()),
            parts,
            card,
            title,
            self.music_opts(music),
            vertical,
            batch,
            "editor",
            "Your highlight video is ready",
            None,
        );
        true
    }

    /// You exported these moments (+1 for their kinds); pre-picked ones you unticked get -0.5.
    fn taste_export(&self, g: Option<&Value>, ranges: &[Value]) {
        let Some(g) = g else { return };
        let t0 = g["video_t0"].as_f64().unwrap_or(0.0);
        let spans: Vec<(f64, f64)> = ranges
            .iter()
            .filter_map(|r| Some((r.get(0)?.as_f64()?, r.get(1)?.as_f64()?)))
            .collect();
        for m in g["moments"].as_array().into_iter().flatten() {
            if !KINDS.contains(&m["kind"].as_str().unwrap_or("")) {
                continue;
            }
            let (a, b) = (
                m["start"].as_f64().unwrap_or(0.0) - t0,
                m["end"].as_f64().unwrap_or(0.0) - t0,
            );
            let w = if spans.iter().any(|(x, y)| *x < b && a < *y) {
                1.0
            } else if m["picked"] == true {
                -0.5
            } else {
                0.0
            };
            if w != 0.0 {
                self.taste.note(&kinds(m), w);
                let mut ex = m.clone();
                ex["length"] = json!(b - a);
                self.taste.add_example(
                    &ex,
                    w,
                    &format!("{}:{}", g["key"].as_str().unwrap_or(""), m["id"].as_str().unwrap_or("")),
                );
            }
        }
    }

    /// The game a new video belongs to: a clip opened in the editor belongs to its clip's game, so videos
    /// made from it land in that game's folder.
    fn owner(&self, g: &Value, key: Option<String>) -> Option<String> {
        g["of_game"].as_str().map(String::from).or(key)
    }

    /// Join pieces into one highlight video, in the export queue.
    // Shared internal export pipeline; keeping parameters explicit avoids a single-use options struct.
    #[allow(clippy::too_many_arguments)]
    fn export_parts(
        &self,
        g: Value,
        key: Option<String>,
        parts: Vec<Clip>,
        card: Option<Card>,
        title: &str,
        music: Option<Music>,
        vertical: Option<f64>,
        batch: Option<(i64, i64)>,
        made: &'static str,
        done: &'static str,
        cleanup: Option<PathBuf>,
    ) {
        let app = self.me_arc();
        let title = title.trim().chars().take(100).collect::<String>();
        self.queue_export(Box::new(move || {
            let label = match batch { Some((i, n)) => format!("Making video {i} of {n}…"), None => "Making your highlight video…".into() };
            let id = now().to_bits();
            app.tasks.lock().push((id, label));
            let res = (|| -> Result<(), String> {
                let cfg = app.edit_cfg().ok_or("no ffmpeg")?;
                let champ = g["champion"].as_str().map(String::from);
                let lib = app.library();
                let out = lib.folder.join(safe(&format!("{} {}{}.mp4", stamp("%Y-%m-%d %H.%M.%S"), if title.is_empty() { "Highlights" } else { &title },
                                                        champ.as_ref().map(|c| format!(" - {c}")).unwrap_or_default())));
                if !edit::build_reel(&cfg, &parts, &out, &data_dir().join("reel"), card.as_ref(), music.as_ref(), vertical) { return Err("export failed".into()); }
                let dur = probe_duration(&cfg.ffmpeg, &out);
                let first = parts.first().and_then(|p| p.length).unwrap_or(dur) / 2.0;
                if let Some(stem) = out.file_stem() {
                    make_thumbnail(
                        &cfg.ffmpeg,
                        &out,
                        &lib.thumbs().join(format!("{}.jpg", stem.to_string_lossy())),
                        (dur / 2.0).min(if card.is_some() { CARD_SECONDS } else { 0.0 } + first),
                    );
                }
                let n = parts.len();
                let name = if title.is_empty() { format!("Highlights ({n} moment{})", if n == 1 { "" } else { "s" }) } else { title.clone() };
                lib.add(&out, obj(json!({"title": name, "kind": "reel", "made": made, "champion": champ, "duration": dur, "game": app.owner(&g, key.clone())})));
                let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned());
                app.enforce_storage(out_name.as_deref());
                match batch {
                    None => app.tell(done, false, true),
                    Some((i, n)) if i >= n => app.tell(&format!("All {n} videos are ready"), false, true),
                    _ => {}
                }
                Ok(())
            })();
            if let Err(e) = res { eprintln!("export failed: {e}"); app.tell("Making your highlight video failed", true, true); }
            if let Some(c) = cleanup { let _ = std::fs::remove_dir_all(c); }
            app.tasks.lock().retain(|(i, _)| *i != id);
        }));
    }

    // -- the Smart clipper ---------------------------------------------------------------------------
    fn smart_settings(&self, g: &Value) -> (Option<Value>, String, bool) {
        let s = &self.settings;
        let music = (!s.str("editor_music").is_empty()).then(|| {
            json!({"id": s.str("editor_music"), "volume": s.int("editor_music_volume") as f64 / 100.0,
            "game": s.int("editor_game_volume") as f64 / 100.0, "start": 0, "at": 0, "duck": true})
        });
        let ranked = g["queue_name"].as_str().unwrap_or("").to_lowercase().contains("rank");
        (
            music,
            g["queue_name"].as_str().unwrap_or("").to_string(),
            s.bool("editor_rank") && ranked,
        )
    }

    /// Moments (wall clock) as parts of the full-game video; overlapping ones play as one.
    fn moment_parts(&self, g: &Value, video: &Path, moments: &[Value]) -> Vec<Part> {
        let t0 = g["video_t0"].as_f64().unwrap_or(0.0);
        let total = self.ffmpeg.as_ref().map_or(0.0, |f| probe_duration(f, video));
        let mut ms = moments.to_vec();
        ms.sort_by(|a, b| {
            a["start"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&b["start"].as_f64().unwrap_or(0.0))
        });
        let mut parts: Vec<Part> = vec![];
        for m in ms {
            let a = (m["start"].as_f64().unwrap_or(0.0) - t0).max(0.0);
            let mut b = m["end"].as_f64().unwrap_or(0.0) - t0;
            if total > 0.0 {
                b = b.min(total);
            }
            if b - a < 0.5 {
                continue;
            }
            let key = m["key"].as_f64().or(m["start"].as_f64()).unwrap_or(0.0) - t0;
            let score = m["score"].as_f64().unwrap_or(0.0) * self.likes(&m);
            let kind = m["kind"].as_str().unwrap_or("kill").to_string();
            let ks: Vec<String> = kinds(&m)
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|k| k.as_str().map(String::from))
                .collect();
            if let Some(last) = parts.last_mut().filter(|l| a <= l.start + l.length + 1.0) {
                // overlaps: one play
                let end = (last.start + last.length).max(b);
                if score > last.score {
                    last.key = key - last.start;
                    last.score = score;
                    last.kind = kind.clone();
                }
                last.length = end - last.start;
                last.manual |= kind == "manual";
                for k in ks {
                    if !last.kinds.contains(&k) {
                        last.kinds.push(k);
                    }
                }
                last.kinds.sort();
                continue;
            }
            let mut info = obj(m.clone());
            info.insert("length".into(), json!(b - a));
            parts.push(Part {
                path: video.to_path_buf(),
                start: a,
                length: b - a,
                key: key - a,
                score,
                manual: kind == "manual",
                kind,
                kinds: ks,
                at: m["start"].as_f64().unwrap_or(0.0),
                room_before: 0.0,
                room_after: 0.0,
                info,
            });
        }
        for p in parts.iter_mut() {
            p.room_before = p.start;
            p.room_after = ((if total > 0.0 { total } else { p.start + p.length }) - p.start - p.length).max(0.0);
        }
        parts
    }

    /// Full game + Smart clipper: once the full game is saved, its best moments (and every clip you saved)
    /// become one highlight video.
    pub fn smart_video(&self, key: &str) {
        let lib = self.library();
        let Some(g) = lib.game(key) else { return };
        let Some(video) = g["video"].as_str().and_then(|v| lib.path(v)) else {
            return;
        };
        let moments: Vec<Value> = g["moments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| self.wants_scored(m, "smart"))
            .cloned()
            .collect();
        let parts = self.moment_parts(&g, &video, &moments);
        if parts.is_empty() {
            self.tell(
                "No highlights this game, so the Smart clipper made no video",
                false,
                false,
            );
            return;
        }
        self.smart_compose(
            &g,
            Some(key.to_string()),
            parts,
            None,
            None,
            "",
            None,
            "Your Smart clipper highlight video is ready",
        );
    }

    pub fn smart_video_now(&self, key: &str) -> bool {
        let ok = self.ffmpeg.is_some() && self.library().game(key).is_some_and(|g| g["video"].is_string());
        if ok {
            let (app, k) = (self.me_arc(), key.to_string());
            std::thread::spawn(move || app.smart_video(&k));
        }
        ok
    }

    /// Without Full game: the highlights kept aside during the game (plus your saved clips).
    pub fn smart_from_clips(
        &self,
        key: Option<String>,
        kept: Vec<(f64, PathBuf, crate::recorder::PartMeta)>,
        temp: PathBuf,
    ) {
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        let mut kept = kept;
        kept.sort_by(|a, b| a.0.total_cmp(&b.0));
        let parts: Vec<Part> = kept
            .into_iter()
            .filter_map(|(start, path, meta)| {
                let dur = if path.exists() {
                    probe_duration(&ffmpeg, &path)
                } else {
                    0.0
                };
                if dur < 0.5 {
                    return None;
                }
                let mut info = obj(serde_json::to_value(&meta).unwrap_or_default());
                info.insert("length".into(), json!(dur));
                let score = meta.score * self.likes(&Value::Object(info.clone()));
                Some(Part {
                    key: meta.key.min(dur),
                    score,
                    kind: meta.kind,
                    kinds: meta.kinds,
                    manual: meta.manual,
                    at: start,
                    room_before: 0.0,
                    room_after: 0.0,
                    info,
                    path,
                    start: 0.0,
                    length: dur,
                })
            })
            .collect();
        if parts.is_empty() {
            let _ = std::fs::remove_dir_all(&temp);
            return;
        }
        let mut g = key
            .as_deref()
            .and_then(|k| self.library().game(k))
            .unwrap_or_else(|| json!({"key": key}));
        if g["champion"].is_null() {
            g["champion"] = json!(self.rec.lock().champion());
        }
        self.smart_compose(
            &g,
            key,
            parts,
            Some(temp),
            None,
            "",
            None,
            "Your Smart clipper highlight video is ready",
        );
    }

    /// The seconds you were dead, in the parts' own time base (full-game video seconds only).
    fn dead_for(&self, g: &Value, parts: &[Part]) -> Vec<(f64, f64)> {
        let (Some(t0), Some(video)) = (g["video_t0"].as_f64().filter(|t| *t != 0.0), g["video"].as_str()) else {
            return vec![];
        };
        if parts.is_empty()
            || parts
                .iter()
                .any(|p| p.path.file_name().is_none_or(|n| n.to_string_lossy() != video))
        {
            return vec![];
        }
        g["dead"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| Some((d.get(0)?.as_f64()? - t0, d.get(1)?.as_f64()? - t0)))
            .collect()
    }

    /// No dead screens -> tighter cuts -> length target -> cut to the beat -> export (title card, music).
    // Shared internal smart-export helper; keeping parameters explicit avoids a single-use options struct.
    #[allow(clippy::too_many_arguments)]
    fn smart_compose(
        &self,
        g: &Value,
        key: Option<String>,
        mut parts: Vec<Part>,
        cleanup: Option<PathBuf>,
        card: Option<Card>,
        title: &str,
        length: Option<f64>,
        done: &'static str,
    ) {
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        let s = &self.settings;
        let (music, mode, show_rank) = self.smart_settings(g);
        let mut music = music.and_then(|m| self.music_opts(&m));
        self.look(&mut parts);
        let dead = self.dead_for(g, &parts);
        smart::avoid_dead(&mut parts, &ffmpeg, &dead);
        if s.bool("smart_tight") {
            smart::tighten_parts(&ffmpeg, &mut parts);
        }
        let mut parts = smart::fit_length(parts, length.unwrap_or(s.int("smart_length") as f64));
        if let (Some(m), true) = (music.as_mut(), s.bool("smart_beat")) {
            let peaks = smart::song_peaks(&ffmpeg, &m.path);
            let card_s = CARD_SECONDS;
            let (d0, hits) = smart::beat_sync(&mut parts, &smart::song_drops(&peaks), card_s);
            if hits > 0 {
                let off = card_s - d0;
                m.at = off.max(0.0);
                m.start = (-off).max(0.0);
            }
        }
        let card = card.or_else(|| Some(self.title_card(g, &mode, show_rank)));
        let clips: Vec<Clip> = parts
            .iter()
            .map(|p| Clip {
                path: p.path.clone(),
                start: Some(p.start),
                length: Some(p.length),
            })
            .collect();
        self.export_parts(
            g.clone(),
            key,
            clips,
            card,
            title,
            music,
            None,
            None,
            "smart",
            done,
            cleanup,
        );
    }

    /// Best of the week: the first time CLIPCO runs after a week (Monday to Sunday) ends, a montage of its top plays.
    pub fn weekly_check(&self) {
        if !self.settings.bool("weekly") || self.rec.lock().in_game || self.ffmpeg.is_none() {
            return;
        }
        let today = Local::now().date_naive();
        let monday = today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64);
        let Some(midnight) = monday.and_hms_opt(0, 0, 0) else {
            return;
        };
        let Some(end) = Local.from_local_datetime(&midnight).single() else {
            return;
        };
        let (start, end) = (end.timestamp() as f64 - 7.0 * 86400.0, end.timestamp() as f64);
        let mark = data_dir().join("weekly.json");
        let week = (monday - chrono::Duration::days(7)).format("%Y-%m-%d").to_string();
        let done = std::fs::read_to_string(&mark)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v["week"].as_str().map(String::from));
        if done.as_deref() == Some(week.as_str()) {
            return;
        }
        let _ = std::fs::create_dir_all(data_dir());
        let _ = std::fs::write(&mark, json!({"week": week}).to_string());
        self.make_weekly(Some(start), Some(end));
    }

    /// A montage of the top plays between start and end (default: the last 7 days), about 2 minutes.
    pub fn make_weekly(&self, start: Option<f64>, end: Option<f64>) -> bool {
        let end = end.unwrap_or_else(now);
        let start = start.unwrap_or(end - 7.0 * 86400.0);
        let lib = self.library();
        let games: Vec<Value> = lib
            .games()
            .into_iter()
            .filter(|g| {
                let t = g["started"].as_f64().unwrap_or(0.0);
                start <= t && t < end
            })
            .collect();
        let mut parts = vec![];
        let mut with_video = vec![];
        for g in &games {
            let Some(video) = g["video"].as_str().and_then(|v| lib.path(v)) else {
                continue;
            };
            with_video.push(g["key"].clone());
            let ms: Vec<Value> = g["moments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| {
                    !matches!(m["kind"].as_str(), Some("death" | "assist" | "manual")) && self.wants_scored(m, "smart")
                })
                .cloned()
                .collect();
            for mut p in self.moment_parts(g, &video, &ms) {
                p.manual = false;
                parts.push(p);
            }
        }
        for c in lib.items() {
            let at = c
                .match_started
                .as_ref()
                .and_then(|n| n.as_f64())
                .or_else(|| c.created.as_f64())
                .unwrap_or(0.0);
            let kind = c.kind.as_str();
            let game_val = c.game.as_deref().map(|g| json!(g)).unwrap_or(Value::Null);
            if !(start <= at && at < end)
                || !KINDS.contains(&kind)
                || kind == "death"
                || kind == "assist"
                || with_video.contains(&game_val)
            {
                continue;
            }
            let (Some(path), Some(dur)) = (lib.path(&c.id), c.duration.as_f64().filter(|d| *d > 0.0)) else {
                continue;
            };
            let cv = serde_json::to_value(&c).unwrap_or_default();
            parts.push(Part {
                path,
                start: 0.0,
                length: dur,
                key: dur * 0.65,
                score: c.score.as_ref().and_then(|n| n.as_f64()).unwrap_or(0.0) * self.likes(&cv),
                kind: kind.into(),
                kinds: vec![kind.into()],
                manual: false,
                at: c.created.as_f64().unwrap_or(at),
                room_before: 0.0,
                room_after: 0.0,
                info: obj(cv),
            });
        }
        if parts.len() < 3 {
            return false;
        }
        parts.sort_by(|a, b| b.score.total_cmp(&a.score));
        parts.truncate(30);
        parts.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut count: HashMap<String, usize> = HashMap::new();
        for g in &games {
            if let Some(c) = g["champion"].as_str() {
                *count.entry(c.into()).or_default() += 1;
            }
        }
        let champ = count.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c);
        let (Some(a), Some(b)) = (
            Local.timestamp_opt(start as i64, 0).earliest(),
            Local.timestamp_opt(end as i64 - 1, 0).earliest(),
        ) else {
            return false;
        };
        let span = if a.month() == b.month() {
            format!("{} – {} {}", a.day(), b.day(), b.format("%b"))
        } else {
            format!("{} {} – {} {}", a.day(), a.format("%b"), b.day(), b.format("%b"))
        };
        let n = games.len();
        let card = Card {
            name: "Best of the week".into(),
            result: span.clone(),
            art: champ.as_ref().and_then(|c| self.ddragon.splash(c, 0)),
            mode: String::new(),
            rank: String::new(),
            tier: String::new(),
            sub: format!(
                "{n} game{}{}",
                if n == 1 { "" } else { "s" },
                champ.as_ref().map(|c| format!("  ·  mostly {c}")).unwrap_or_default()
            ),
        };
        let g = json!({"champion": champ, "key": null});
        let app = self.me_arc();
        let title = format!("Best of the week · {span}");
        std::thread::spawn(move || {
            app.smart_compose(
                &g,
                None,
                parts,
                None,
                Some(card),
                &title,
                Some(120.0),
                "Your Best of the week video is ready",
            )
        });
        true
    }

    // -- clips --------------------------------------------------------------------------------------
    pub fn trim_clip(&self, name: &str, start: f64, end: f64) -> bool {
        let lib = self.library();
        let Some(src) = lib.path(name) else { return false };
        if self.ffmpeg.is_none() || end - start < 0.5 {
            return false;
        }
        let meta = lib.meta(name);
        self.job("Trimming…", move |app| {
            let cfg = app.edit_cfg().ok_or("no ffmpeg")?;
            let stem = src
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "clip".into());
            let title = format!(
                "{} (trimmed)",
                meta.get("title").and_then(Value::as_str).unwrap_or(&stem)
            );
            let out = src.with_file_name(safe(&format!("{stem} (trimmed).mp4")));
            if !edit::trim(&cfg, &src, &out, start, end) {
                return Err("trim failed".into());
            }
            let dur = probe_duration(&cfg.ffmpeg, &out);
            let lib = app.library();
            if let Some(out_stem) = out.file_stem() {
                make_thumbnail(
                    &cfg.ffmpeg,
                    &out,
                    &lib.thumbs().join(format!("{}.jpg", out_stem.to_string_lossy())),
                    dur / 2.0,
                );
            }
            let mut m: Map<String, Value> = ["kind", "made", "champion", "score", "tags", "game"]
                .iter()
                .filter_map(|k| meta.get(*k).map(|v| (k.to_string(), v.clone())))
                .collect();
            m.insert("title".into(), json!(title));
            m.insert("duration".into(), json!(dur));
            lib.add(&out, m);
            app.tell(&format!("Saved trimmed copy: {title}"), false, true);
            Ok(())
        });
        true
    }

    pub fn export_clip(&self, name: &str, preset: &str, focus: f64) -> bool {
        let lib = self.library();
        let Some(src) = lib.path(name) else { return false };
        if self.ffmpeg.is_none() {
            return false;
        }
        self.taste_clip(name, 0.5); // shared or exported it: you liked it
        if preset == "copy" {
            let ok = crate::winutil::copy_file_to_clipboard(&src);
            self.tell(
                if ok {
                    "Copied — paste it into Discord or a chat"
                } else {
                    "Couldn't copy"
                },
                !ok,
                false,
            );
            return ok;
        }
        if preset != "discord" && preset != "vertical" {
            return false;
        }
        let exports = lib.folder.join("Exports");
        let _ = std::fs::create_dir_all(&exports);
        let out = exports.join(safe(&format!(
            "{}{}.mp4",
            src.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "clip".into()),
            if preset == "discord" {
                " - Discord"
            } else {
                " - Vertical"
            }
        )));
        let (discord, name) = (preset == "discord", name.to_string());
        self.job(
            if discord {
                "Exporting for Discord…"
            } else {
                "Making vertical video…"
            },
            move |app| {
                let cfg = app.edit_cfg().ok_or("no ffmpeg")?;
                let ok = if discord {
                    let dur = app
                        .library()
                        .meta(&name)
                        .get("duration")
                        .and_then(Value::as_f64)
                        .unwrap_or_else(|| probe_duration(&cfg.ffmpeg, &src));
                    match edit::export_discord(&cfg, &src, &out, dur) {
                        Ok(ok) => ok,
                        Err(max) => {
                            app.tell(
                                &format!(
                                    "Too long for Discord's {} MB limit. Trim it to under {} minutes, then try again.",
                                    edit::DISCORD_LIMIT_MB,
                                    ((max / 60.0) as u64).max(1)
                                ),
                                true,
                                true,
                            );
                            return Ok(());
                        }
                    }
                } else {
                    edit::export_vertical(&cfg, &src, &out, focus)
                };
                if !ok {
                    return Err("export failed".into());
                }
                let copied = crate::winutil::copy_file_to_clipboard(&out);
                let size = out.metadata().map(|m| m.len() as f64 / 1e6).unwrap_or(0.0);
                app.tell(
                    &format!(
                        "{} ready ({size:.1} MB){}",
                        if discord { "Discord version" } else { "Vertical video" },
                        if copied { " — copied, just paste it" } else { "" }
                    ),
                    false,
                    true,
                );
                Ok(())
            },
        );
        true
    }

    pub fn custom_reel(&self, key: &str, ids: &[String], intro: bool) -> bool {
        let lib = self.library();
        let paths: Vec<PathBuf> = ids.iter().filter_map(|i| lib.path(i)).collect();
        if paths.is_empty() || self.ffmpeg.is_none() {
            return false;
        }
        let g = lib.game(key).unwrap_or(Value::Null);
        let key = (!key.is_empty()).then(|| key.to_string());
        self.job("Making highlight reel…", move |app| {
            let cfg = app.edit_cfg().ok_or("no ffmpeg")?;
            let champ = g["champion"].as_str().map(String::from);
            let card = if intro { Some(app.title_card(&g, "", false)) } else { None };
            let lib = app.library();
            let out = lib.folder.join(safe(&format!("{} Highlight reel{}.mp4", stamp("%Y-%m-%d %H.%M.%S"), champ.as_ref().map(|c| format!(" - {c}")).unwrap_or_default())));
            let clips: Vec<Clip> = paths.iter().cloned().map(Clip::whole).collect();
            if !edit::build_reel(&cfg, &clips, &out, &data_dir().join("reel"), card.as_ref(), None, None) { return Err("reel failed".into()); }
            let dur = probe_duration(&cfg.ffmpeg, &out);
            if let (Some(src_stem), Some(out_stem)) = (paths.first().and_then(|p| p.file_stem()), out.file_stem()) {
                let first = lib.thumbs().join(format!("{}.jpg", src_stem.to_string_lossy()));
                if first.exists() {
                    let _ = std::fs::copy(&first, lib.thumbs().join(format!("{}.jpg", out_stem.to_string_lossy())));
                }
            }
            lib.add(&out, obj(json!({"title": format!("Highlight reel ({} plays)", paths.len()), "kind": "reel", "champion": champ, "duration": dur, "game": key})));
            app.tell("Your highlight reel is ready", false, true);
            Ok(())
        });
        true
    }

    pub fn upload_clip(&self, name: &str) -> bool {
        let Some(src) = self.library().path(name) else {
            return false;
        };
        let name = name.to_string();
        self.job("Uploading to catbox.moe…", move |app| {
            let size = src.metadata().map(|m| m.len()).unwrap_or(0);
            if size > 200_000_000 {
                app.tell(&format!("Clip is {:.0} MB; uploads are limited to 200 MB. Make a Discord-ready copy first, then upload that.", size as f64 / 1e6), true, true);
                return Ok(());
            }
            let url = std::env::var("CLIPCO_UPLOAD_URL").unwrap_or_else(|_| "https://catbox.moe/user/api.php".into());
            let form = reqwest::blocking::multipart::Form::new().text("reqtype", "fileupload").file("fileToUpload", &src).map_err(|e| e.to_string())?;
            let link = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(600)).user_agent("CLIPCO").build().map_err(|e| e.to_string())?
                .post(url).multipart(form).send().and_then(|r| r.text()).map_err(|e| e.to_string())?.trim().to_string();
            if !link.starts_with("https://") { return Err(format!("upload failed: {}", link.chars().take(200).collect::<String>())); }
            let mut m = Map::new(); m.insert("share_url".into(), json!(link)); app.library().set_meta(&name, m);
            let copied = crate::winutil::copy_text_to_clipboard(&link);
            app.tell(&format!("Link {}: {link}", if copied { "copied" } else { "ready" }), false, true);
            Ok(())
        });
        true
    }

    /// Open any clip in the editor: a small project whose "full video" is the clip, the whole clip picked.
    pub fn clip_project(&self, id: &str) -> Option<String> {
        let lib = self.library();
        let path = lib.path(id)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        if let Some(g) = lib.games_all().into_iter().find(|g| g["video"] == name.as_str()) {
            return g["key"].as_str().map(String::from);
        }
        let stem = path.file_stem()?.to_string_lossy().into_owned();
        let key = format!(
            "edit-{}",
            stem.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-")
                .chars()
                .take(80)
                .collect::<String>()
        );
        let meta = lib.meta(&name);
        let of_game = meta.get("game").cloned().unwrap_or(Value::Null);
        let m = of_game.as_str().and_then(|k| lib.game(k)).unwrap_or(Value::Null);
        let dur = meta
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|d| *d > 0.0)
            .or_else(|| {
                self.ffmpeg
                    .as_ref()
                    .map(|f| probe_duration(f, &path))
                    .filter(|d| *d > 0.0)
            })
            .unwrap_or(30.0);
        let mut info: Map<String, Value> = [
            "champion",
            "champion_id",
            "skin_id",
            "result",
            "kills",
            "deaths",
            "assists",
            "started",
            "mode",
        ]
        .iter()
        .filter_map(|k| m.get(*k).filter(|v| !v.is_null()).map(|v| (k.to_string(), v.clone())))
        .collect();
        info.entry("champion")
            .or_insert_with(|| meta.get("champion").cloned().unwrap_or(Value::Null));
        info.entry("started")
            .or_insert_with(|| meta.get("created").cloned().unwrap_or(json!(now())));
        let title = meta.get("title").cloned().unwrap_or(json!(stem));
        let kind = meta.get("kind").cloned().unwrap_or(json!("manual"));
        info.extend(obj(json!({"edit_of": name, "of_game": of_game, "title": title, "video": name, "video_t0": 0,
            "moments": [{"id": "whole", "start": 0, "end": dur, "key": dur / 2.0, "title": title, "kind": kind, "kinds": [kind],
                         "score": meta.get("score").cloned().unwrap_or(Value::Null), "tags": [], "game_time": null, "picked": true}]})));
        lib.set_game(&key, info);
        Some(key)
    }

    /// Ask mode: keep a game's recording, or discard its videos (the stats stay).
    pub fn keep_game(&self, key: &str, keep: bool) -> bool {
        let lib = self.library();
        if lib.game(key).is_none() {
            return false;
        }
        if keep {
            lib.set_game(key, obj(json!({"pending": false})));
            return true;
        }
        for c in lib.items() {
            if c.game.as_deref() == Some(key) {
                lib.delete(&c.id);
            }
        }
        lib.set_game(
            key,
            obj(json!({"pending": false, "discarded": true, "video": null, "moments": []})),
        );
        self.tell("Game discarded", false, false);
        true
    }

    pub fn set_favorite(&self, name: &str, fav: bool) {
        self.library().set_meta(name, obj(json!({"fav": fav})));
        if fav {
            self.taste_clip(name, 1.0);
        }
    }

    /// You deleted it yourself (not the storage cleanup): a small "less of this".
    pub fn delete_clip(&self, name: &str) {
        self.taste_clip(name, -1.0);
        self.library().delete(name);
    }

    fn taste_clip(&self, name: &str, w: f64) {
        let meta = Value::Object(self.library().meta(name));
        if KINDS.contains(&meta["kind"].as_str().unwrap_or("")) {
            self.taste.note(&meta["kind"], w);
            self.taste.add_example(&meta, w, name);
            if let (Some(p), Some(d)) = (self.library().path(name), meta["duration"].as_f64()) {
                self.see_later(vec![(name.to_string(), p, 0.0, d * 0.65)]);
            }
        }
    }

    pub fn change_output(&self, path: &str, mv: bool) -> bool {
        let target = PathBuf::from(path);
        if std::fs::create_dir_all(&target).is_err() {
            return false;
        }
        let old = self.library();
        if std::fs::canonicalize(&target).ok() == std::fs::canonicalize(&old.folder).ok() {
            return true;
        }
        self.apply_settings(&obj(json!({"output_dir": path})));
        if mv {
            self.job("Moving your clips…", move |app| {
                let n = old.move_to(&target);
                app.library().bump();
                app.tell(
                    &format!(
                        "Moved {n} video{} to {}",
                        if n == 1 { "" } else { "s" },
                        target.display()
                    ),
                    false,
                    true,
                );
                Ok(())
            });
        }
        true
    }

    pub fn clean(&self, what: &str) -> usize {
        let lib = self.library();
        let mut n = 0;
        if what == "game" || what == "reel" {
            for c in lib.items() {
                if c.kind == what && !c.fav {
                    lib.delete(&c.id);
                    n += 1;
                }
            }
        } else if what == "exports" {
            for e in std::fs::read_dir(lib.folder.join("Exports"))
                .into_iter()
                .flatten()
                .flatten()
            {
                if e.path().extension().is_some_and(|x| x == "mp4") && std::fs::remove_file(e.path()).is_ok() {
                    n += 1;
                }
            }
        }
        lib.bump();
        n
    }

    // -- storage ------------------------------------------------------------------------------------
    pub fn cleanup(&self) {
        self.library().delete_older_than(self.settings.int("auto_delete_days"));
        self.enforce_storage(None);
    }

    /// Keep the folder under the storage limit the way you chose: delete automatically (oldest, biggest
    /// or clips only), or leave everything and ask after the game.
    pub fn enforce_storage(&self, keep: Option<&str>) {
        let gb = self.settings.int("storage_limit_gb");
        let limit = gb.max(0) as u64 * 1024u64.pow(3);
        let policy = self.settings.str("storage_full");
        let lib = self.library();
        let over = if policy == "ask" {
            lib.over_limit(limit)
        } else {
            lib.enforce_limit(
                limit,
                if policy == "biggest" { "biggest" } else { "oldest" },
                policy == "clips",
                &keep.map(|k| vec![k.to_string()]).unwrap_or_default(),
            )
        };
        let mut warned = self.storage_warned.lock();
        if over == 0 {
            *warned = false;
        } else if !self.rec.lock().in_game && !*warned {
            // never interrupt a game
            *warned = true;
            drop(warned);
            self.tell_at(
                &format!(
                    "Storage full: {:.1} GB over your {gb} GB limit. Open CLIPCO to choose what to delete",
                    over as f64 / 1024f64.powi(3)
                ),
                false,
                true,
                "home",
            );
        }
    }

    /// One notification after each game: result, how many highlights, the best one.
    pub fn session_summary(&self, key: Option<&str>, clips: &[crate::recorder::GameClipSummary]) {
        let g = key.and_then(|k| self.library().game(k)).unwrap_or(Value::Null);
        let result = match g["result"].as_str() {
            Some("win") => "Victory",
            Some("lose") => "Defeat",
            _ => "Game over",
        };
        let kda = if g["kills"].is_null() {
            String::new()
        } else {
            format!(" · {}/{}/{}", g["kills"], g["deaths"], g["assists"])
        };
        let editor = self.settings.bool("rec_full");
        let hl: Vec<&crate::recorder::GameClipSummary> = clips
            .iter()
            .filter(|c| !matches!(c.kind.as_str(), "manual" | "death" | "assist") && c.marker == editor)
            .collect();
        let noun = if editor { "key moment" } else { "highlight" };
        let text = match hl.iter().max_by(|a, b| a.score.total_cmp(&b.score)) {
            Some(best) => format!(
                "{result}{kda} · {} {noun}{} · best: {}{}",
                hl.len(),
                if hl.len() == 1 { "" } else { "s" },
                best.title,
                if self.settings.bool("rec_auto") {
                    " · making your highlight video"
                } else if editor {
                    " · open the editor to make your video"
                } else {
                    ""
                }
            ),
            None => format!("{result}{kda} · no highlights this time"),
        };
        if self.settings.str("keep_games") == "ask" {
            self.tell_at(
                &format!("{result}{kda} · keep this game? Open CLIPCO to keep or discard it"),
                false,
                true,
                "home",
            );
        } else {
            self.tell_at(&text, false, true, "matches");
        } // clicking it opens the scoreboard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("clipco-exp-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn helpers_safe_obj_and_kinds() {
        assert_eq!(safe("  My: Clip? <1>  "), "My Clip 1");
        assert!(obj(json!("nope")).is_empty());
        assert_eq!(kinds(&json!({"kind": "kill"})), json!(["kill"]));
        assert_eq!(
            kinds(&json!({"kind": "kill", "kinds": ["kill", "fight"]})),
            json!(["kill", "fight"])
        );
    }

    #[test]
    fn wants_scored_and_likes_respect_settings() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        app.settings.update(&obj(json!({
            "learn": false,
            "clip_kills": true,
            "clip_deaths": true,
            "clip_assists": false,
            "sensitivity": "best"
        })));
        let low_kill = json!({"kind": "kill", "score": 3.0});
        let high_kill = json!({"kind": "kill", "score": 9.0});
        assert_eq!(app.likes(&low_kill), 1.0);
        assert!(app.wants_scored(&json!({"kind": "manual"}), "clips"));
        assert!(!app.wants_scored(&low_kill, "clips"));
        assert!(app.wants_scored(&high_kill, "clips"));
        assert!(app.wants_scored(&json!({"kind": "death", "score": 0.0}), "clips"));
        assert!(!app.wants_scored(&json!({"kind": "assist", "score": 0.0}), "clips"));
    }

    #[test]
    fn owner_title_card_and_smart_settings() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        assert_eq!(
            app.owner(&json!({"of_game": "orig"}), Some("edit-1".into())).as_deref(),
            Some("orig")
        );
        assert_eq!(app.owner(&json!({}), Some("edit-1".into())).as_deref(), Some("edit-1"));

        let g = json!({
            "key": "g1",
            "champion": "Ahri",
            "result": "win",
            "kills": 10,
            "deaths": 2,
            "assists": 8,
            "queue_name": "Ranked Solo/Duo",
            "queue_group": "solo",
            "rank": {"tier": "Gold", "division": "II", "lp": 45}
        });
        app.library().set_game("g1", obj(g.clone()));
        let card = app.title_card(&g, "", true);
        assert_eq!(card.name, "Ahri");
        assert_eq!(card.result, "Victory");
        assert_eq!(card.sub, "10 / 2 / 8");
        assert_eq!(card.mode, "Ranked Solo/Duo");
        assert_eq!(card.rank, "GOLD II  ·  45 LP");
        assert_eq!(card.tier, "Gold");

        app.settings
            .update(&obj(json!({"editor_music": "builtin:chill", "editor_rank": true})));
        let (music, mode, show_rank) = app.smart_settings(&g);
        assert_eq!(music.unwrap()["id"], json!("builtin:chill"));
        assert_eq!(mode, "Ranked Solo/Duo");
        assert!(show_rank);
    }

    #[test]
    fn moment_parts_sorts_and_merges_overlaps() {
        let d = tmp_dir();
        let app = App::for_test(&d);
        let g = json!({"video_t0": 100.0});
        let video = d.join("full.mp4");
        let moments = vec![
            json!({"start": 120.0, "end": 130.0, "key": 125.0, "kind": "fight", "score": 8.0}),
            json!({"start": 105.0, "end": 110.0, "key": 107.0, "kind": "kill", "score": 5.0}),
            json!({"start": 110.5, "end": 115.0, "key": 112.0, "kind": "manual", "score": 9.0}),
            json!({"start": 140.0, "end": 140.2, "kind": "kill", "score": 5.0}), // < 0.5s, skipped
        ];
        let parts = app.moment_parts(&g, &video, &moments);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].start, 5.0);
        assert_eq!(parts[0].length, 10.0);
        assert!(parts[0].manual);
        assert_eq!(parts[0].kind, "manual");
        assert_eq!(parts[0].kinds, vec!["kill", "manual"]);
        assert_eq!(parts[1].start, 20.0);
        assert_eq!(parts[1].length, 10.0);
        assert_eq!(parts[1].room_before, 20.0);
        assert_eq!(parts[1].room_after, 0.0);
    }
}
