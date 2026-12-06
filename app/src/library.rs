//! Clips and games in the output folder plus `.library.json`, the same index (and sidecar files)
//! as the Python app, so both read and write one library.

use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

pub const SIDECAR: &str = ".clipco.json";

pub struct Library {
    pub folder: PathBuf,
    lock: Mutex<()>,
    pub version: AtomicU64,
}

fn mtime(p: &Path) -> f64 {
    p.metadata().and_then(|m| m.modified()).ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64())
}
fn stem(name: &str) -> &str { name.strip_suffix(".mp4").unwrap_or(name) }
/// A plain file name: no folders, nothing outside the library.
pub fn plain_name(name: &str) -> Option<String> {
    let n = name.rsplit(['/', '\\']).next().unwrap_or("");
    if n.is_empty() || n == "." || n == ".." { None } else { Some(n.to_string()) }
}

/// A path that doesn't exist yet, appending ` (2)`, ` (3)`… before the extension if needed.
/// A name handed out once isn't handed out again, so two jobs started together never share one.
pub fn free_path(path: PathBuf) -> PathBuf {
    static TAKEN: std::sync::OnceLock<Mutex<std::collections::HashSet<PathBuf>>> = std::sync::OnceLock::new();
    let mut taken = TAKEN.get_or_init(Default::default).lock();
    let free = |p: &PathBuf| !p.exists() && !taken.contains(p);
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let out = if free(&path) { path } else { (2..).map(|n| parent.join(format!("{stem} ({n}){ext}"))).find(|p| free(p)).unwrap() };
    taken.insert(out.clone());
    out
}

impl Library {
    pub fn new(folder: PathBuf) -> Self { Library { folder, lock: Mutex::new(()), version: AtomicU64::new(0) } }
    pub fn index_path(&self) -> PathBuf { self.folder.join(".library.json") }
    pub fn thumbs(&self) -> PathBuf { self.folder.join(".thumbs") }
    pub fn bump(&self) { self.version.fetch_add(1, Ordering::Relaxed); }

    fn load(&self) -> Map<String, Value> {
        std::fs::read_to_string(self.index_path()).ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None })
            .unwrap_or_default()
    }
    fn save(&self, data: &Map<String, Value>) -> bool {
        let _ = std::fs::create_dir_all(&self.folder);
        let tmp = self.folder.join(".library.tmp");
        let ok = std::fs::write(&tmp, serde_json::to_string_pretty(data).unwrap_or_default()).is_ok()
            && std::fs::rename(&tmp, self.index_path()).is_ok();
        if ok { self.bump(); }
        ok
    }

    fn videos(&self) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(&self.folder) else { return vec![] };
        rd.flatten().map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().map_or(false, |x| x.eq_ignore_ascii_case("mp4"))
                && !p.to_string_lossy().ends_with(".part.mp4"))
            .collect()
    }

    /// Every video with what the index knows about it, newest first.
    pub fn items(&self) -> Vec<Value> {
        let _g = self.lock.lock();
        let data = self.load();
        let games = data.get("_games").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut out: Vec<Value> = self.videos().into_iter().map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let m = data.get(&name).and_then(Value::as_object).cloned().unwrap_or_default();
            let g = |k: &str| m.get(k).cloned().unwrap_or(Value::Null);
            let game_key = m.get("game").and_then(Value::as_str).unwrap_or("");
            json!({
                "id": name,
                "title": m.get("title").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(stem(&name)),
                "kind": m.get("kind").and_then(Value::as_str).unwrap_or("clip"),
                "champion": g("champion"),
                "duration": m.get("duration").cloned().unwrap_or(json!(0)),
                "score": g("score"),
                "tags": m.get("tags").cloned().unwrap_or(json!([])),
                "created": m.get("created").cloned().unwrap_or(json!(mtime(&p))),
                "size": p.metadata().map(|m| m.len()).unwrap_or(0),
                "thumb": self.thumbs().join(format!("{}.jpg", stem(&name))).exists(),
                "fav": m.get("fav").and_then(Value::as_bool).unwrap_or(false),
                "liked": m.get("liked").and_then(Value::as_bool).unwrap_or(false),
                "game": g("game"),
                "game_time": g("game_time"),
                "folder": m.get("folder").and_then(Value::as_str).unwrap_or(""),
                "made": m.get("made").and_then(Value::as_str).unwrap_or(""),
                "match_started": games.get(game_key).and_then(|x| x.get("started")).cloned().unwrap_or(Value::Null),
            })
        }).collect();
        out.sort_by(|a, b| b["created"].as_f64().unwrap_or(0.0).total_cmp(&a["created"].as_f64().unwrap_or(0.0)));
        out
    }

    /// A video in the clips folder by file name; never a folder or anything outside it.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        let p = self.folder.join(plain_name(name)?);
        p.is_file().then_some(p)
    }

    pub fn meta(&self, name: &str) -> Map<String, Value> {
        let _g = self.lock.lock();
        self.load().get(name).and_then(Value::as_object).cloned().unwrap_or_default()
    }

    pub fn set_meta(&self, name: &str, changes: Map<String, Value>) {
        let Some(n) = plain_name(name) else { return };
        let _g = self.lock.lock();
        let mut data = self.load();
        let e = data.entry(n).or_insert_with(|| json!({}));
        if let Some(o) = e.as_object_mut() { o.extend(changes); }
        self.save(&data);
    }

    /// A new video in the library, with what's known about it.
    pub fn add(&self, file: &Path, meta: Map<String, Value>) {
        let Some(n) = file.file_name().map(|f| f.to_string_lossy().into_owned()) else { return };
        let _g = self.lock.lock();
        let mut data = self.load();
        let mut m = Map::new();
        m.insert("created".into(), json!(crate::capture::now()));
        m.extend(meta);
        data.insert(n, Value::Object(m));
        self.save(&data);
    }

    /// A KDA/CS sample on a match's timeline (Matches' trend chart).
    pub fn add_game_point(&self, key: &str, point: Value) {
        let _g = self.lock.lock();
        let mut data = self.load();
        let games = data.entry("_games").or_insert_with(|| json!({}));
        let g = games.as_object_mut().unwrap().entry(key.to_string()).or_insert_with(|| json!({}));
        let Some(g) = g.as_object_mut() else { return };
        let tl = g.entry("timeline").or_insert_with(|| json!([]));
        if let Some(a) = tl.as_array_mut() {
            if a.last().map_or(true, |l| l["t"] != point["t"]) { a.push(point); }
        }
        self.save(&data);
    }

    pub fn rename(&self, name: &str, title: &str) {
        let t: String = title.trim().chars().take(120).collect();
        let mut m = Map::new(); m.insert("title".into(), json!(t));
        self.set_meta(name, m);
    }

    pub fn delete(&self, name: &str) {
        let Some(n) = plain_name(name) else { return };
        let _g = self.lock.lock();
        let p = self.folder.join(&n);
        if p.is_file() { let _ = std::fs::remove_file(&p); }
        let _ = std::fs::remove_file(self.thumbs().join(format!("{}.jpg", stem(&n))));
        let _ = std::fs::remove_file(self.folder.join(format!("{}{SIDECAR}", stem(&n))));
        let mut data = self.load();
        data.remove(&n);
        self.save(&data);
    }

    // -- storage --
    fn favorites(&self) -> std::collections::HashSet<String> {
        let _g = self.lock.lock();
        self.load().iter().filter(|(_, v)| v["fav"] == true).map(|(k, _)| k.clone()).collect()
    }

    /// Videos oldest first, with their sizes.
    fn sized(&self) -> Vec<(PathBuf, u64, f64)> {
        let mut v: Vec<(PathBuf, u64, f64)> = self.videos().into_iter().map(|p| { let s = p.metadata().map(|m| m.len()).unwrap_or(0); let t = mtime(&p); (p, s, t) }).collect();
        v.sort_by(|a, b| a.2.total_cmp(&b.2));
        v
    }

    /// How many bytes the videos are over the limit (0 when they fit or there's no limit).
    pub fn over_limit(&self, max: u64) -> u64 {
        if max == 0 { return 0; }
        self.sized().iter().map(|x| x.1).sum::<u64>().saturating_sub(max)
    }

    /// Delete non-favorite videos until the folder fits: oldest or biggest first, optionally only clips
    /// (never full games or reels); videos in `keep` stay. Returns how many bytes are still over.
    pub fn enforce_limit(&self, max: u64, order: &str, clips_only: bool, keep: &[String]) -> u64 {
        if max == 0 { return 0; }
        let favs = self.favorites();
        let files = self.sized();
        let mut total: u64 = files.iter().map(|x| x.1).sum();
        let data = { let _g = self.lock.lock(); self.load() };
        let kind = |n: &str| data.get(n).and_then(|m| m["kind"].as_str()).unwrap_or("clip").to_string();
        let mut victims: Vec<&(PathBuf, u64, f64)> = files.iter().filter(|(p, _, _)| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            !favs.contains(&n) && !keep.contains(&n) && !(clips_only && matches!(kind(&n).as_str(), "game" | "reel"))
        }).collect();
        if order == "biggest" { victims.sort_by(|a, b| b.1.cmp(&a.1)); }
        for (p, size, _) in victims {
            if total <= max { break; }
            total -= size;
            self.delete(&p.file_name().unwrap().to_string_lossy());
        }
        total.saturating_sub(max)
    }

    /// Delete non-favorite videos older than `days`; returns how many.
    pub fn delete_older_than(&self, days: i64) -> usize {
        if days <= 0 { return 0; }
        let cutoff = crate::capture::now() - days as f64 * 86400.0;
        let favs = self.favorites();
        let old: Vec<String> = self.sized().into_iter().filter(|(_, _, t)| *t < cutoff).map(|(p, _, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .filter(|n| !favs.contains(n)).collect();
        for n in &old { self.delete(n); }
        old.len()
    }

    /// Move every video, sidecar, thumbnail, export and the index into `target` (merging); returns how many videos moved.
    pub fn move_to(&self, target: &Library) -> usize {
        let _ = std::fs::create_dir_all(&target.folder);
        let _g = self.lock.lock();
        let data = self.load();
        let mut moved = 0;
        let files: Vec<_> = std::fs::read_dir(&self.folder).into_iter().flatten().flatten().collect();
        for (i, e) in files.iter().enumerate() {
            crate::progress::report(i as f64 / files.len() as f64);  // (another drive: a copy, so it takes a while)
            let n = e.file_name().to_string_lossy().into_owned();
            if !(n.ends_with(".mp4") || n.ends_with(SIDECAR)) || target.folder.join(&n).exists() { continue; }
            if std::fs::rename(e.path(), target.folder.join(&n)).is_ok() || (std::fs::copy(e.path(), target.folder.join(&n)).is_ok() && std::fs::remove_file(e.path()).is_ok()) { moved += 1; }
        }
        for sub in [".thumbs", "Exports"] {
            let src = self.folder.join(sub);
            if !src.is_dir() { continue; }
            let _ = std::fs::create_dir_all(target.folder.join(sub));
            for e in std::fs::read_dir(&src).into_iter().flatten().flatten() {
                let to = target.folder.join(sub).join(e.file_name());
                if !to.exists() && std::fs::rename(e.path(), &to).is_err() { let _ = std::fs::copy(e.path(), &to).map(|_| std::fs::remove_file(e.path())); }
            }
            let _ = std::fs::remove_dir(&src);
        }
        let written = {
            let _tg = target.lock.lock();
            let other = target.load();
            let mut merged = other.clone();
            for (k, v) in &data { if k != "_games" { merged.insert(k.clone(), v.clone()); } }
            let mut games = other.get("_games").and_then(Value::as_object).cloned().unwrap_or_default();
            games.extend(data.get("_games").and_then(Value::as_object).cloned().unwrap_or_default());
            merged.insert("_games".into(), Value::Object(games));
            target.save(&merged)
        };
        if written { let _ = std::fs::remove_file(self.index_path()); }
        moved
    }

    // -- folders (only in CLIPCO: the files stay where they are) --
    pub fn folders(&self) -> Vec<String> {
        let _g = self.lock.lock();
        self.load().get("_folders").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
    }

    pub fn edit_folder(&self, action: &str, name: &str, new: &str) -> bool {
        let name: String = name.trim().chars().take(40).collect();
        let new: String = new.trim().chars().take(40).collect();
        let _g = self.lock.lock();
        let mut data = self.load();
        let mut folders: Vec<String> = data.get("_folders").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        let taken = |fs: &[String], n: &str, except: &str| fs.iter().any(|f| f != except && f.to_lowercase() == n.to_lowercase());
        let retag = |data: &mut Map<String, Value>, from: &str, to: Option<&str>| {
            for v in data.values_mut() {
                if let Some(o) = v.as_object_mut() {
                    if o.get("folder").and_then(Value::as_str) == Some(from) {
                        match to { Some(t) => { o.insert("folder".into(), json!(t)); } None => { o.remove("folder"); } }
                    }
                }
            }
        };
        match action {
            "add" => { if name.is_empty() || taken(&folders, &name, "") { return false; } folders.push(name); }
            "rename" => {
                let Some(i) = folders.iter().position(|f| *f == name) else { return false };
                if new.is_empty() || taken(&folders, &new, &name) { return false; }
                folders[i] = new.clone(); retag(&mut data, &name, Some(&new));
            }
            "delete" => {
                let Some(i) = folders.iter().position(|f| *f == name) else { return false };
                folders.remove(i); retag(&mut data, &name, None);
            }
            _ => return false,
        }
        data.insert("_folders".into(), json!(folders));
        self.save(&data);
        true
    }

    pub fn set_folder(&self, names: &[String], folder: &str) -> bool {
        let _g = self.lock.lock();
        let mut data = self.load();
        let known = data.get("_folders").and_then(Value::as_array).map_or(false, |a| a.iter().any(|v| v.as_str() == Some(folder)));
        if !folder.is_empty() && !known { return false; }
        for n in names {
            let Some(n) = plain_name(n) else { continue };
            if !self.folder.join(&n).exists() { continue; }
            if !folder.is_empty() {
                let e = data.entry(n).or_insert_with(|| json!({}));
                if let Some(o) = e.as_object_mut() { o.insert("folder".into(), json!(folder)); }
            } else if let Some(o) = data.get_mut(&n).and_then(Value::as_object_mut) { o.remove("folder"); }
        }
        self.save(&data);
        true
    }

    // -- matches --
    pub fn set_game(&self, key: &str, info: Map<String, Value>) {
        let _g = self.lock.lock();
        let mut data = self.load();
        let games = data.entry("_games").or_insert_with(|| json!({}));
        let game = games.as_object_mut().unwrap().entry(key.to_string()).or_insert_with(|| json!({}));
        if let Some(o) = game.as_object_mut() { o.extend(info); }
        let snapshot = game.clone();
        self.save(&data);
        self.write_sidecar(key, &snapshot);
    }

    /// Each match (stats, scoreboard, moments) also lives in a JSON file next to its full-game video.
    fn write_sidecar(&self, key: &str, game: &Value) {
        let Some(video) = game.get("video").and_then(Value::as_str).and_then(|v| plain_name(v).filter(|n| n == v)) else { return };
        let path = self.folder.join(format!("{}{SIDECAR}", stem(&video)));
        let body = json!({"clipco": 1, "key": key, "game": game});
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, serde_json::to_string_pretty(&body).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// Bring back matches whose JSON files (next to their full games) exist but aren't in the index.
    pub fn import_sidecars(&self) -> usize {
        let _g = self.lock.lock();
        let mut data = self.load();
        let mut added = 0;
        for e in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if !e.file_name().to_string_lossy().ends_with(SIDECAR) { continue; }
            let Some(side) = std::fs::read_to_string(e.path()).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) else { continue };
            let (Some(key), Some(game)) = (side["key"].as_str(), side["game"].as_object()) else { continue };
            let games = data.entry("_games").or_insert_with(|| json!({}));
            if games.get(key).is_some() { continue; }
            let video = match game.get("video").and_then(Value::as_str) {
                Some(v) => match plain_name(v) {
                    Some(n) if n == v && self.folder.join(&n).is_file() => Some(n),
                    _ => continue,
                },
                None => None,
            };
            games.as_object_mut().unwrap().insert(key.into(), Value::Object(game.clone()));
            if let Some(v) = video {
                if !data.contains_key(&v) {
                    data.insert(v, json!({"created": game.get("started").cloned().unwrap_or(json!(crate::capture::now())), "title": "Full game",
                                          "kind": "game", "champion": game.get("champion"), "game": key}));
                }
            }
            added += 1;
        }
        if added > 0 { self.save(&data); }
        added
    }

    pub fn games_all(&self) -> Vec<Value> {
        let _g = self.lock.lock();
        self.load().get("_games").and_then(Value::as_object).map(|g| g.iter()
            .filter(|(_, v)| v.is_object())
            .map(|(k, v)| { let mut o = v.as_object().unwrap().clone(); o.insert("key".into(), json!(k)); Value::Object(o) })
            .collect()).unwrap_or_default()
    }

    pub fn game(&self, key: &str) -> Option<Value> {
        self.games_all().into_iter().find(|g| g["key"].as_str() == Some(key))
    }

    /// Matches (newest first) with the ids of their clips; the event logs stay out (/api/review has them).
    pub fn games(&self) -> Vec<Value> {
        let clips = self.items();
        let all = { let _g = self.lock.lock(); self.load().get("_games").and_then(Value::as_object).cloned().unwrap_or_default() };
        let mut out = vec![];
        for (key, info) in all {
            let Some(info) = info.as_object() else { continue };
            // your Review notes: just how many of each kind and where the first is (Review loads the rest)
            let notes: Vec<&Value> = info.get("notes").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
            let count = |k: &str| notes.iter().filter(|n| n["kind"] == k).count();
            let first = notes.iter().filter_map(|n| n["t"].as_f64()).fold(f64::INFINITY, f64::min);
            let mut info: Map<String, Value> = info.iter().filter(|(k, _)| *k != "events" && *k != "events_client" && *k != "notes")
                .map(|(k, v)| (k.clone(), v.clone())).collect();
            if let Some(v) = info.get("video").and_then(Value::as_str) {
                if !plain_name(v).filter(|n| n == v).map_or(false, |n| self.folder.join(n).is_file()) {
                    info.insert("video".into(), Value::Null);
                }
            }
            if !notes.is_empty() {
                info.insert("notes_summary".into(), json!({"mistakes": count("mistake"), "good": count("good"), "drawings": count("draw"),
                                                           "first": first.is_finite().then_some(first)}));
            }
            let ids: Vec<Value> = clips.iter().filter(|c| c["game"].as_str() == Some(key.as_str())).map(|c| c["id"].clone()).collect();
            if info.get("edit_of").map_or(false, |v| !v.is_null() && v != &json!(false) && v != &json!("")) {
                if info.get("video").and_then(Value::as_str).is_some() {
                    info.insert("key".into(), json!(key)); info.insert("clips".into(), json!([]));
                    out.push(Value::Object(info));
                }
                continue;
            }
            let has_stats = info.get("board").map_or(false, |b| !b.is_null()) || info.get("kills").map_or(false, |k| !k.is_null());
            if ids.is_empty() && !has_stats { continue; }
            if !info.contains_key("started") {
                if let Some(t) = key_time(&key) { info.insert("started".into(), json!(t)); }
            }
            info.insert("key".into(), json!(key)); info.insert("clips".into(), json!(ids));
            out.push(Value::Object(info));
        }
        out.sort_by(|a, b| b["started"].as_f64().unwrap_or(0.0).total_cmp(&a["started"].as_f64().unwrap_or(0.0)));
        out
    }
}

/// Older records: the key is the local start time, "20261202-201500".
fn key_time(key: &str) -> Option<f64> {
    use chrono::{Local, NaiveDateTime, TimeZone};
    let dt = NaiveDateTime::parse_from_str(key.get(..15)?, "%Y%m%d-%H%M%S").ok()?;
    Local.from_local_datetime(&dt).earliest().map(|d| d.timestamp() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lib() -> Library {
        let d = std::env::temp_dir().join(format!("clipco-lib-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&d).unwrap();
        Library::new(d)
    }

    #[test]
    fn items_folders_and_games() {
        let l = lib();
        std::fs::write(l.folder.join("a.mp4"), b"x").unwrap();
        std::fs::write(l.folder.join("b.part.mp4"), b"x").unwrap();
        l.rename("a.mp4", "  Pentakill  ");
        let it = l.items();
        assert_eq!(it.len(), 1);
        assert_eq!(it[0]["title"], "Pentakill");
        assert!(l.edit_folder("add", "Best", ""));
        assert!(!l.edit_folder("add", "best", ""));
        assert!(l.set_folder(&["a.mp4".into()], "Best"));
        assert!(l.edit_folder("rename", "Best", "Top"));
        assert_eq!(l.items()[0]["folder"], "Top");
        let mut g = Map::new(); g.insert("kills".into(), json!(3)); g.insert("events".into(), json!([1, 2]));
        l.set_game("20261202-201500", g);
        let games = l.games();
        assert_eq!(games.len(), 1);
        assert!(games[0].get("events").is_none());
        assert!(games[0]["started"].as_f64().unwrap() > 1.7e9);
        assert!(l.path("../a.mp4").is_some());  // only the name counts
        assert!(l.path("nope.mp4").is_none());
        l.delete("a.mp4");
        assert!(l.items().is_empty());
    }

    #[test]
    fn free_path_appends_counter() {
        let l = lib();
        let base = l.folder.join("clip.mp4");
        assert_eq!(free_path(base.clone()), base);
        std::fs::write(&base, b"1").unwrap();
        let p2 = l.folder.join("clip (2).mp4");
        assert_eq!(free_path(base.clone()), p2);
        std::fs::write(&p2, b"2").unwrap();
        assert_eq!(free_path(base), l.folder.join("clip (3).mp4"));
        // two jobs asking before either file exists get different names
        let t = l.folder.join("trim.mp4");
        assert_ne!(free_path(t.clone()), free_path(t));
    }

    #[test]
    fn games_clears_missing_video() {
        let l = lib();
        let mut g = Map::new();
        g.insert("kills".into(), json!(5));
        g.insert("video".into(), json!("gone.mp4"));
        l.set_game("20261202-201500", g);
        let games = l.games();
        assert_eq!(games.len(), 1);
        assert!(games[0]["video"].is_null());

        std::fs::write(l.folder.join("present.mp4"), b"x").unwrap();
        let mut g2 = Map::new();
        g2.insert("kills".into(), json!(2));
        g2.insert("video".into(), json!("present.mp4"));
        l.set_game("20261202-211500", g2);
        let games = l.games();
        assert_eq!(games.iter().find(|g| g["key"] == "20261202-211500").unwrap()["video"], "present.mp4");
    }
}
