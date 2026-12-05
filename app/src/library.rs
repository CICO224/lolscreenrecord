//! Clips and games in the output folder plus `.library.json`, the same index (and sidecar files)
//! as the Python app, so both read and write one library.

use parking_lot::Mutex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Number, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

pub const SIDECAR: &str = ".clipco.json";

fn zero_num() -> Number {
    Number::from(0)
}
pub(crate) fn num_f64(v: f64) -> Number {
    Number::from_f64(v).unwrap_or_else(|| Number::from(0))
}

pub(crate) fn de_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}
pub(crate) fn de_opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => Some(b),
        _ => None,
    })
}
pub(crate) fn de_opt_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(Value::deserialize(d)?.as_i64())
}
pub(crate) fn de_opt_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Number>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => Some(n),
        _ => None,
    })
}
pub(crate) fn de_opt_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(Some(s)),
        _ => Some(None),
    })
}
pub(crate) fn de_opt_opt_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Ok(Some(Value::deserialize(d)?.as_i64()))
}
pub(crate) fn de_opt_opt_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<Number>>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => Some(Some(n)),
        _ => Some(None),
    })
}
pub(crate) fn de_string_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        _ => vec![],
    })
}
pub(crate) fn de_opt_string_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => Some(
            a.into_iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    })
}

/// A highlight marker saved on a full-game record (editor & Smart clipper).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedMoment {
    #[serde(default)]
    pub id: String,
    pub start: f64,
    pub end: f64,
    pub key: f64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default, deserialize_with = "de_string_vec")]
    pub kinds: Vec<String>,
    #[serde(default, deserialize_with = "de_opt_number")]
    pub score: Option<Number>,
    #[serde(default, deserialize_with = "de_string_vec")]
    pub tags: Vec<String>,
    #[serde(default, deserialize_with = "de_opt_number")]
    pub game_time: Option<Number>,
    #[serde(default)]
    pub picked: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One KDA/CS point on a match's timeline chart.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TimelinePoint {
    pub t: Number,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_i64"
    )]
    pub k: Option<Option<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_i64"
    )]
    pub d: Option<Option<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_i64"
    )]
    pub a: Option<Option<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_i64"
    )]
    pub cs: Option<Option<i64>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One item in the player's build on a match record.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlayerItem {
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub id: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64")]
    pub slot: Option<i64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Per-video metadata stored in `.library.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ClipMeta {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_number")]
    pub created: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_string")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_string")]
    pub kind: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_string"
    )]
    pub champion: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_number")]
    pub duration: Option<Number>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_number"
    )]
    pub score: Option<Option<Number>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_string_vec"
    )]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_bool")]
    pub fav: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_string"
    )]
    pub game: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_opt_opt_number"
    )]
    pub game_time: Option<Option<Number>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_string")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_string")]
    pub made: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_string")]
    pub share_url: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One video entry returned by `Library::items()` and `/api/clips`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ClipItem {
    pub id: String,
    pub title: String,
    pub kind: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub champion: Option<String>,
    #[serde(default = "zero_num")]
    pub duration: Number,
    #[serde(default, deserialize_with = "de_opt_number")]
    pub score: Option<Number>,
    #[serde(default, deserialize_with = "de_string_vec")]
    pub tags: Vec<String>,
    #[serde(default = "zero_num")]
    pub created: Number,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub thumb: bool,
    #[serde(default)]
    pub fav: bool,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub game: Option<String>,
    #[serde(default, deserialize_with = "de_opt_number")]
    pub game_time: Option<Number>,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub made: String,
    #[serde(default, deserialize_with = "de_opt_number")]
    pub match_started: Option<Number>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub struct Library {
    pub folder: PathBuf,
    lock: Mutex<()>,
    pub version: AtomicU64,
}

fn mtime(p: &Path) -> f64 {
    p.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0.0, |d| d.as_secs_f64())
}
fn stem(name: &str) -> &str {
    name.strip_suffix(".mp4").unwrap_or(name)
}
/// A plain file name: no folders, nothing outside the library.
pub fn plain_name(name: &str) -> Option<String> {
    let n = name.rsplit(['/', '\\']).next().unwrap_or("");
    if n.is_empty() || n == "." || n == ".." {
        None
    } else {
        Some(n.to_string())
    }
}

impl Library {
    pub fn new(folder: PathBuf) -> Self {
        Library {
            folder,
            lock: Mutex::new(()),
            version: AtomicU64::new(0),
        }
    }
    pub fn index_path(&self) -> PathBuf {
        self.folder.join(".library.json")
    }
    pub fn thumbs(&self) -> PathBuf {
        self.folder.join(".thumbs")
    }
    pub fn bump(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    fn load(&self) -> Map<String, Value> {
        std::fs::read_to_string(self.index_path())
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None })
            .unwrap_or_default()
    }
    fn save(&self, data: &Map<String, Value>) {
        let _ = std::fs::create_dir_all(&self.folder);
        let tmp = self.folder.join(".library.tmp");
        if std::fs::write(&tmp, serde_json::to_string_pretty(data).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, self.index_path());
        }
        self.bump();
    }

    fn videos(&self) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(&self.folder) else {
            return vec![];
        };
        rd.flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp4"))
                    && !p.to_string_lossy().ends_with(".part.mp4")
            })
            .collect()
    }

    /// Every video with what the index knows about it, newest first.
    pub fn items(&self) -> Vec<ClipItem> {
        let _g = self.lock.lock();
        let data = self.load();
        let games = data
            .get("_games")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut out: Vec<ClipItem> = self
            .videos()
            .into_iter()
            .filter_map(|p| {
                let name = p.file_name()?.to_string_lossy().into_owned();
                let m: ClipMeta = data
                    .get(&name)
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let game = m.game.flatten();
                let match_started = game
                    .as_deref()
                    .and_then(|k| games.get(k))
                    .and_then(|x| x.get("started"))
                    .and_then(|v| match v {
                        Value::Number(n) => Some(n.clone()),
                        _ => None,
                    });
                Some(ClipItem {
                    title: m
                        .title
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| stem(&name).to_string()),
                    kind: m.kind.unwrap_or_else(|| "clip".into()),
                    champion: m.champion.flatten(),
                    duration: m.duration.unwrap_or_else(zero_num),
                    score: m.score.flatten(),
                    tags: m.tags.unwrap_or_default(),
                    created: m.created.unwrap_or_else(|| num_f64(mtime(&p))),
                    size: p.metadata().map(|m| m.len()).unwrap_or(0),
                    thumb: self.thumbs().join(format!("{}.jpg", stem(&name))).exists(),
                    fav: m.fav.unwrap_or(false),
                    game,
                    game_time: m.game_time.flatten(),
                    folder: m.folder.unwrap_or_default(),
                    made: m.made.unwrap_or_default(),
                    match_started,
                    id: name,
                    extra: Map::new(),
                })
            })
            .collect();
        out.sort_by(|a, b| {
            b.created
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a.created.as_f64().unwrap_or(0.0))
        });
        out
    }

    /// A video in the clips folder by file name; never a folder or anything outside it.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        let p = self.folder.join(plain_name(name)?);
        p.is_file().then_some(p)
    }

    pub fn meta(&self, name: &str) -> Map<String, Value> {
        let _g = self.lock.lock();
        self.load()
            .get(name)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_meta(&self, name: &str, changes: Map<String, Value>) {
        let Some(n) = plain_name(name) else { return };
        let _g = self.lock.lock();
        let mut data = self.load();
        let e = data.entry(n).or_insert_with(|| json!({}));
        if let Some(o) = e.as_object_mut() {
            o.extend(changes);
        }
        self.save(&data);
    }

    /// A new video in the library, with what's known about it.
    pub fn add(&self, file: &Path, meta: Map<String, Value>) {
        let Some(n) = file.file_name().map(|f| f.to_string_lossy().into_owned()) else {
            return;
        };
        let _g = self.lock.lock();
        let mut data = self.load();
        let mut m = Map::new();
        m.insert("created".into(), json!(crate::capture::now()));
        m.extend(meta);
        data.insert(n, Value::Object(m));
        self.save(&data);
    }

    /// A KDA/CS sample on a match's timeline (Matches' trend chart).
    pub fn add_game_point(&self, key: &str, point: TimelinePoint) {
        let _g = self.lock.lock();
        let mut data = self.load();
        let games = data.entry("_games").or_insert_with(|| json!({}));
        if !games.is_object() {
            *games = json!({});
        }
        let Some(games_obj) = games.as_object_mut() else {
            return;
        };
        let g = games_obj.entry(key.to_string()).or_insert_with(|| json!({}));
        let Some(g) = g.as_object_mut() else { return };
        let tl = g.entry("timeline").or_insert_with(|| json!([]));
        if let Some(a) = tl.as_array_mut() {
            if a.last().is_none_or(|l| l["t"] != Value::Number(point.t.clone())) {
                if let Ok(v) = serde_json::to_value(point) {
                    a.push(v);
                }
            }
        }
        self.save(&data);
    }

    pub fn rename(&self, name: &str, title: &str) {
        let t: String = title.trim().chars().take(120).collect();
        let mut m = Map::new();
        m.insert("title".into(), json!(t));
        self.set_meta(name, m);
    }

    pub fn delete(&self, name: &str) {
        let Some(n) = plain_name(name) else { return };
        let _g = self.lock.lock();
        let p = self.folder.join(&n);
        if p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
        let _ = std::fs::remove_file(self.thumbs().join(format!("{}.jpg", stem(&n))));
        let _ = std::fs::remove_file(self.folder.join(format!("{}{SIDECAR}", stem(&n))));
        let mut data = self.load();
        data.remove(&n);
        self.save(&data);
    }

    // -- storage --
    fn favorites(&self) -> std::collections::HashSet<String> {
        let _g = self.lock.lock();
        self.load()
            .iter()
            .filter(|(_, v)| v["fav"] == true)
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Videos oldest first, with their sizes.
    fn sized(&self) -> Vec<(PathBuf, u64, f64)> {
        let mut v: Vec<(PathBuf, u64, f64)> = self
            .videos()
            .into_iter()
            .map(|p| {
                let s = p.metadata().map(|m| m.len()).unwrap_or(0);
                let t = mtime(&p);
                (p, s, t)
            })
            .collect();
        v.sort_by(|a, b| a.2.total_cmp(&b.2));
        v
    }

    /// How many bytes the videos are over the limit (0 when they fit or there's no limit).
    pub fn over_limit(&self, max: u64) -> u64 {
        if max == 0 {
            return 0;
        }
        self.sized().iter().map(|x| x.1).sum::<u64>().saturating_sub(max)
    }

    /// Delete non-favorite videos until the folder fits: oldest or biggest first, optionally only clips
    /// (never full games or reels); videos in `keep` stay. Returns how many bytes are still over.
    pub fn enforce_limit(&self, max: u64, order: &str, clips_only: bool, keep: &[String]) -> u64 {
        if max == 0 {
            return 0;
        }
        let favs = self.favorites();
        let files = self.sized();
        let mut total: u64 = files.iter().map(|x| x.1).sum();
        let data = {
            let _g = self.lock.lock();
            self.load()
        };
        let kind = |n: &str| {
            data.get(n)
                .and_then(|m| m["kind"].as_str())
                .unwrap_or("clip")
                .to_string()
        };
        let mut victims: Vec<&(PathBuf, u64, f64)> = files
            .iter()
            .filter(|(p, _, _)| {
                let Some(n) = p.file_name().map(|f| f.to_string_lossy().into_owned()) else {
                    return false;
                };
                !favs.contains(&n)
                    && !keep.contains(&n)
                    && !(clips_only && matches!(kind(&n).as_str(), "game" | "reel"))
            })
            .collect();
        if order == "biggest" {
            victims.sort_by_key(|b| std::cmp::Reverse(b.1));
        }
        for (p, size, _) in victims {
            if total <= max {
                break;
            }
            if let Some(name) = p.file_name() {
                total -= size;
                self.delete(&name.to_string_lossy());
            }
        }
        total.saturating_sub(max)
    }

    /// Delete non-favorite videos older than `days`; returns how many.
    pub fn delete_older_than(&self, days: i64) -> usize {
        if days <= 0 {
            return 0;
        }
        let cutoff = crate::capture::now() - days as f64 * 86400.0;
        let favs = self.favorites();
        let old: Vec<String> = self
            .sized()
            .into_iter()
            .filter(|(_, _, t)| *t < cutoff)
            .filter_map(|(p, _, _)| p.file_name().map(|f| f.to_string_lossy().into_owned()))
            .filter(|n| !favs.contains(n))
            .collect();
        for n in &old {
            self.delete(n);
        }
        old.len()
    }

    /// Move every video, sidecar, thumbnail, export and the index into `target` (merging); returns how many videos moved.
    pub fn move_to(&self, target: &Path) -> usize {
        let _ = std::fs::create_dir_all(target);
        let _g = self.lock.lock();
        let data = self.load();
        let other: Map<String, Value> = std::fs::read_to_string(target.join(".library.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let mut merged = other.clone();
        for (k, v) in &data {
            if k != "_games" {
                merged.insert(k.clone(), v.clone());
            }
        }
        let mut games = other
            .get("_games")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        games.extend(
            data.get("_games")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        );
        merged.insert("_games".into(), Value::Object(games));
        let mut moved = 0;
        for e in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !(n.ends_with(".mp4") || n.ends_with(SIDECAR)) || target.join(&n).exists() {
                continue;
            }
            if std::fs::rename(e.path(), target.join(&n)).is_ok()
                || (std::fs::copy(e.path(), target.join(&n)).is_ok() && std::fs::remove_file(e.path()).is_ok())
            {
                moved += 1;
            }
        }
        for sub in [".thumbs", "Exports"] {
            let src = self.folder.join(sub);
            if !src.is_dir() {
                continue;
            }
            let _ = std::fs::create_dir_all(target.join(sub));
            for e in std::fs::read_dir(&src).into_iter().flatten().flatten() {
                let to = target.join(sub).join(e.file_name());
                if !to.exists() && std::fs::rename(e.path(), &to).is_err() {
                    let _ = std::fs::copy(e.path(), &to).map(|_| std::fs::remove_file(e.path()));
                }
            }
            let _ = std::fs::remove_dir(&src);
        }
        let _ = std::fs::write(
            target.join(".library.json"),
            serde_json::to_string_pretty(&Value::Object(merged)).unwrap_or_default(),
        );
        let _ = std::fs::remove_file(self.index_path());
        moved
    }

    // -- folders (only in CLIPCO: the files stay where they are) --
    pub fn folders(&self) -> Vec<String> {
        let _g = self.lock.lock();
        self.load()
            .get("_folders")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default()
    }

    pub fn edit_folder(&self, action: &str, name: &str, new: &str) -> bool {
        let name: String = name.trim().chars().take(40).collect();
        let new: String = new.trim().chars().take(40).collect();
        let _g = self.lock.lock();
        let mut data = self.load();
        let mut folders: Vec<String> = data
            .get("_folders")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let taken = |fs: &[String], n: &str, except: &str| {
            fs.iter().any(|f| f != except && f.to_lowercase() == n.to_lowercase())
        };
        let retag = |data: &mut Map<String, Value>, from: &str, to: Option<&str>| {
            for v in data.values_mut() {
                if let Some(o) = v.as_object_mut() {
                    if o.get("folder").and_then(Value::as_str) == Some(from) {
                        match to {
                            Some(t) => {
                                o.insert("folder".into(), json!(t));
                            }
                            None => {
                                o.remove("folder");
                            }
                        }
                    }
                }
            }
        };
        match action {
            "add" => {
                if name.is_empty() || taken(&folders, &name, "") {
                    return false;
                }
                folders.push(name);
            }
            "rename" => {
                let Some(i) = folders.iter().position(|f| *f == name) else {
                    return false;
                };
                if new.is_empty() || taken(&folders, &new, &name) {
                    return false;
                }
                folders[i] = new.clone();
                retag(&mut data, &name, Some(&new));
            }
            "delete" => {
                let Some(i) = folders.iter().position(|f| *f == name) else {
                    return false;
                };
                folders.remove(i);
                retag(&mut data, &name, None);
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
        let known = data
            .get("_folders")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(folder)));
        if !folder.is_empty() && !known {
            return false;
        }
        for n in names {
            let Some(n) = plain_name(n) else { continue };
            if !self.folder.join(&n).exists() {
                continue;
            }
            if !folder.is_empty() {
                let e = data.entry(n).or_insert_with(|| json!({}));
                if let Some(o) = e.as_object_mut() {
                    o.insert("folder".into(), json!(folder));
                }
            } else if let Some(o) = data.get_mut(&n).and_then(Value::as_object_mut) {
                o.remove("folder");
            }
        }
        self.save(&data);
        true
    }

    // -- matches --
    pub fn set_game(&self, key: &str, info: Map<String, Value>) {
        let _g = self.lock.lock();
        let mut data = self.load();
        let games = data.entry("_games").or_insert_with(|| json!({}));
        if !games.is_object() {
            *games = json!({});
        }
        let Some(games_obj) = games.as_object_mut() else {
            return;
        };
        let game = games_obj.entry(key.to_string()).or_insert_with(|| json!({}));
        if let Some(o) = game.as_object_mut() {
            o.extend(info);
        }
        let snapshot = game.clone();
        self.save(&data);
        self.write_sidecar(key, &snapshot);
    }

    /// Each match (stats, scoreboard, moments) also lives in a JSON file next to its full-game video.
    fn write_sidecar(&self, key: &str, game: &Value) {
        let Some(video) = game.get("video").and_then(Value::as_str) else {
            return;
        };
        let path = self.folder.join(format!("{}{SIDECAR}", stem(video)));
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
            if !e.file_name().to_string_lossy().ends_with(SIDECAR) {
                continue;
            }
            let Some(side) = std::fs::read_to_string(e.path())
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            else {
                continue;
            };
            let (Some(key), Some(game)) = (side["key"].as_str(), side["game"].as_object()) else {
                continue;
            };
            let games = data.entry("_games").or_insert_with(|| json!({}));
            if !games.is_object() {
                *games = json!({});
            }
            if games.get(key).is_some() {
                continue;
            }
            let video = game.get("video").and_then(Value::as_str).map(String::from);
            if video.as_ref().is_some_and(|v| !self.folder.join(v).exists()) {
                continue;
            }
            if let Some(games_obj) = games.as_object_mut() {
                games_obj.insert(key.into(), Value::Object(game.clone()));
            }
            if let Some(v) = video {
                if !data.contains_key(&v) {
                    data.insert(v, json!({"created": game.get("started").cloned().unwrap_or(json!(crate::capture::now())), "title": "Full game",
                                          "kind": "game", "champion": game.get("champion"), "game": key}));
                }
            }
            added += 1;
        }
        if added > 0 {
            self.save(&data);
        }
        added
    }

    pub fn games_all(&self) -> Vec<Value> {
        let _g = self.lock.lock();
        self.load()
            .get("_games")
            .and_then(Value::as_object)
            .map(|g| {
                g.iter()
                    .filter_map(|(k, v)| {
                        let mut o = v.as_object()?.clone();
                        o.insert("key".into(), json!(k));
                        Some(Value::Object(o))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn game(&self, key: &str) -> Option<Value> {
        self.games_all().into_iter().find(|g| g["key"].as_str() == Some(key))
    }

    /// Matches (newest first) with the ids of their clips; the event logs stay out (/api/review has them).
    pub fn games(&self) -> Vec<Value> {
        let clips = self.items();
        let all = {
            let _g = self.lock.lock();
            self.load()
                .get("_games")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        let mut out = vec![];
        for (key, info) in all {
            let Some(info) = info.as_object() else { continue };
            let mut info: Map<String, Value> = info
                .iter()
                .filter(|(k, _)| *k != "events" && *k != "events_client")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let ids: Vec<String> = clips
                .iter()
                .filter(|c| c.game.as_deref() == Some(key.as_str()))
                .map(|c| c.id.clone())
                .collect();
            if info
                .get("edit_of")
                .is_some_and(|v| !v.is_null() && v != &json!(false) && v != &json!(""))
            {
                if info
                    .get("video")
                    .and_then(Value::as_str)
                    .is_some_and(|v| self.folder.join(v).exists())
                {
                    info.insert("key".into(), json!(key));
                    info.insert("clips".into(), json!([]));
                    out.push(Value::Object(info));
                }
                continue;
            }
            let has_stats =
                info.get("board").is_some_and(|b| !b.is_null()) || info.get("kills").is_some_and(|k| !k.is_null());
            if ids.is_empty() && !has_stats {
                continue;
            }
            if !info.contains_key("started") {
                if let Some(t) = key_time(&key) {
                    info.insert("started".into(), json!(t));
                }
            }
            info.insert("key".into(), json!(key));
            info.insert("clips".into(), json!(ids));
            out.push(Value::Object(info));
        }
        out.sort_by(|a, b| {
            b["started"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["started"].as_f64().unwrap_or(0.0))
        });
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
        let d = std::env::temp_dir().join(format!(
            "clipco-lib-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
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
        assert_eq!(it[0].title, "Pentakill");
        assert!(l.edit_folder("add", "Best", ""));
        assert!(!l.edit_folder("add", "best", ""));
        assert!(l.set_folder(&["a.mp4".into()], "Best"));
        assert!(l.edit_folder("rename", "Best", "Top"));
        assert_eq!(l.items()[0].folder, "Top");
        let mut g = Map::new();
        g.insert("kills".into(), json!(3));
        g.insert("events".into(), json!([1, 2]));
        l.set_game("20261202-201500", g);
        let games = l.games();
        assert_eq!(games.len(), 1);
        assert!(games[0].get("events").is_none());
        assert!(games[0]["started"].as_f64().unwrap() > 1.7e9);
        assert!(l.path("../a.mp4").is_some()); // only the name counts
        assert!(l.path("nope.mp4").is_none());
        l.delete("a.mp4");
        assert!(l.items().is_empty());
    }

    const MB: u64 = 1_000_000;

    fn obj(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }

    fn seeded_storage_lib() -> Library {
        let l = lib();
        let now = std::time::SystemTime::now();
        for (name, mb, kind, age_days) in [
            ("old clip", 1u64, "kill", 5u64),
            ("old game", 6, "game", 4),
            ("reel", 2, "reel", 3),
            ("new clip", 1, "kill", 1),
            ("fav clip", 3, "kill", 6),
        ] {
            let p = l.folder.join(format!("{name}.mp4"));
            {
                use std::io::Write;
                let mut f = std::fs::File::create(&p).unwrap();
                f.write_all(&vec![0u8; (mb * MB) as usize]).unwrap();
                f.set_modified(now - std::time::Duration::from_secs(age_days * 86400))
                    .unwrap();
            }
            l.add(&p, obj(json!({"title": name, "kind": kind})));
        }
        l.set_meta("fav clip.mp4", obj(json!({"fav": true})));
        l
    }

    fn stems(l: &Library) -> Vec<String> {
        let mut s: Vec<String> = std::fs::read_dir(&l.folder)
            .unwrap()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                (p.extension().and_then(|x| x.to_str()) == Some("mp4"))
                    .then(|| p.file_stem().unwrap().to_string_lossy().into_owned())
            })
            .collect();
        s.sort();
        s
    }

    #[test]
    fn over_limit_deletes_nothing() {
        let l = seeded_storage_lib();
        assert_eq!(l.over_limit(10 * MB), 3 * MB);
        assert_eq!(l.over_limit(0), 0);
        assert_eq!(stems(&l).len(), 5);
    }

    #[test]
    fn enforce_limit_oldest_first() {
        let l = seeded_storage_lib();
        assert_eq!(l.enforce_limit(10 * MB, "oldest", false, &[]), 0);
        assert_eq!(stems(&l), vec!["fav clip", "new clip", "reel"]);
    }

    #[test]
    fn enforce_limit_biggest_first() {
        let l = seeded_storage_lib();
        assert_eq!(l.enforce_limit(10 * MB, "biggest", false, &[]), 0);
        assert_eq!(stems(&l), vec!["fav clip", "new clip", "old clip", "reel"]);
    }

    #[test]
    fn enforce_limit_clips_only_keeps_games_and_reels() {
        let l = seeded_storage_lib();
        let over = l.enforce_limit(10 * MB, "oldest", true, &[]);
        assert_eq!(stems(&l), vec!["fav clip", "old game", "reel"]);
        assert_eq!(over, MB);
    }

    #[test]
    fn enforce_limit_keep_protects_saved_video() {
        let l = seeded_storage_lib();
        l.enforce_limit(10 * MB, "biggest", false, &["old game.mp4".into()]);
        let left = stems(&l);
        assert!(left.contains(&"old game".to_string()));
        assert!(left.contains(&"fav clip".to_string()));
    }

    #[test]
    fn plain_name_strips_dirs_and_rejects_dots() {
        assert_eq!(plain_name("clip.mp4"), Some("clip.mp4".into()));
        assert_eq!(plain_name("../secret.txt"), Some("secret.txt".into()));
        assert_eq!(plain_name(r"C:\dir\clip.mp4"), Some("clip.mp4".into()));
        for bad in ["", ".", "..", "a/..", r"a\."] {
            assert!(plain_name(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn delete_older_than_respects_favorites_and_days() {
        let l = seeded_storage_lib();
        assert_eq!(l.delete_older_than(0), 0);
        let removed = l.delete_older_than(3); // old clip (5d), old game (4d), reel (3d); fav clip (6d) stays
        assert_eq!(removed, 3);
        assert_eq!(stems(&l), vec!["fav clip", "new clip"]);
    }

    #[test]
    fn sidecars_restore_missing_index_entries() {
        let l = lib();
        std::fs::write(l.folder.join("match.mp4"), b"video").unwrap();
        l.set_game(
            "20261202-201500",
            obj(json!({"video": "match.mp4", "champion": "Ahri", "kills": 7})),
        );
        assert!(l.folder.join("match.clipco.json").is_file());

        // Missing video sidecar should not be imported
        std::fs::write(
            l.folder.join("ghost.clipco.json"),
            json!({"clipco": 1, "key": "20261201-000000", "game": {"video": "ghost.mp4"}}).to_string(),
        )
        .unwrap();

        std::fs::remove_file(l.index_path()).unwrap();
        assert_eq!(l.import_sidecars(), 1);
        assert!(l.game("20261202-201500").is_some());
        assert!(l.game("20261201-000000").is_none());
        assert_eq!(l.items().len(), 1);
    }

    #[test]
    fn move_to_merges_files_and_games() {
        let src = lib();
        let dst = lib();
        std::fs::write(src.folder.join("a.mp4"), b"123").unwrap();
        src.add(&src.folder.join("a.mp4"), obj(json!({"title": "A", "kind": "kill"})));
        src.set_game("g1", obj(json!({"kills": 2})));
        std::fs::create_dir_all(src.thumbs()).unwrap();
        std::fs::write(src.thumbs().join("a.jpg"), b"jpg").unwrap();

        std::fs::write(dst.folder.join("b.mp4"), b"456").unwrap();
        dst.add(&dst.folder.join("b.mp4"), obj(json!({"title": "B", "kind": "kill"})));
        dst.set_game("g2", obj(json!({"kills": 4})));

        let moved = src.move_to(&dst.folder);
        assert_eq!(moved, 1);
        assert!(!src.index_path().exists());
        assert!(dst.folder.join("a.mp4").is_file());
        assert!(dst.thumbs().join("a.jpg").is_file());
        assert_eq!(dst.items().len(), 2);
        assert!(dst.game("g1").is_some() && dst.game("g2").is_some());
    }

    #[test]
    fn timeline_points_and_folder_cleanup() {
        let l = lib();
        std::fs::write(l.folder.join("a.mp4"), b"x").unwrap();
        assert!(l.edit_folder("add", "Clutch", ""));
        assert!(l.set_folder(&["a.mp4".into()], "Clutch"));
        assert!(!l.set_folder(&["a.mp4".into()], "Missing"));
        assert!(l.edit_folder("delete", "Clutch", ""));
        assert_eq!(l.items()[0].folder, "");

        l.add_game_point(
            "g1",
            TimelinePoint {
                t: Number::from(60),
                k: Some(Some(1)),
                d: None,
                a: None,
                cs: None,
                extra: Map::new(),
            },
        );
        l.add_game_point(
            "g1",
            TimelinePoint {
                t: Number::from(60),
                k: Some(Some(2)),
                d: None,
                a: None,
                cs: None,
                extra: Map::new(),
            },
        ); // duplicate timestamp ignored
        l.add_game_point(
            "g1",
            TimelinePoint {
                t: Number::from(90),
                k: Some(Some(3)),
                d: None,
                a: None,
                cs: None,
                extra: Map::new(),
            },
        );
        let g = l.game("g1").unwrap();
        assert_eq!(g["timeline"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn saved_moment_timeline_and_player_item_round_trip() {
        let m_raw = r#"{"id":"a1b2c3d4e5","start":100.5,"end":120.5,"key":115.0,"title":"Solo kill on Zed","kind":"kill","kinds":["kill"],"score":4.0,"tags":["Solo kill on Zed"],"game_time":312.5,"picked":true}"#;
        let m: SavedMoment = serde_json::from_str(m_raw).unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), m_raw);
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            serde_json::from_str::<Value>(m_raw).unwrap()
        );

        let m_old = r#"{"start":5.0,"end":15.0,"key":10.0,"score":5,"game_time":null,"legacy":"keep"}"#;
        let mo: SavedMoment = serde_json::from_str(m_old).unwrap();
        assert_eq!(mo.extra.get("legacy"), Some(&json!("keep")));
        let mo_val = serde_json::to_value(&mo).unwrap();
        assert_eq!(mo_val["score"], json!(5));
        assert_eq!(mo_val["game_time"], Value::Null);
        assert_eq!(mo_val["legacy"], json!("keep"));

        for raw in [
            r#"{"t":60.0,"k":2,"d":1,"a":3,"cs":45}"#,
            r#"{"t":60,"k":1}"#,
            r#"{"t":120.0,"k":null,"d":0,"extra_stat":99}"#,
        ] {
            let tp: TimelinePoint = serde_json::from_str(raw).unwrap();
            assert_eq!(serde_json::to_string(&tp).unwrap(), raw);
            assert_eq!(
                serde_json::to_value(&tp).unwrap(),
                serde_json::from_str::<Value>(raw).unwrap()
            );
        }

        let item_raw = r#"{"id":3089,"name":"Rabadon's Deathcap","slot":0}"#;
        let item: PlayerItem = serde_json::from_str(item_raw).unwrap();
        assert_eq!(serde_json::to_string(&item).unwrap(), item_raw);
        let item_old = r#"{"id":1056,"extra":true}"#;
        let io: PlayerItem = serde_json::from_str(item_old).unwrap();
        assert_eq!(io.id, Some(1056));
        assert_eq!(io.name, None);
        assert_eq!(io.extra.get("extra"), Some(&json!(true)));
    }

    #[test]
    fn clip_meta_and_clip_item_round_trip() {
        let meta_raw = r#"{"created":1700000000.5,"title":"Solo kill on Zed","kind":"kill","champion":"Ahri","duration":18.5,"score":4.0,"tags":["Solo kill on Zed"],"fav":true,"game":"20261202-201500","game_time":310.2,"folder":"Top","made":"smart","share_url":"https://example.com/c","legacy_flag":1}"#;
        let cm: ClipMeta = serde_json::from_str(meta_raw).unwrap();
        assert_eq!(serde_json::to_string(&cm).unwrap(), meta_raw);
        assert_eq!(
            serde_json::to_value(&cm).unwrap(),
            serde_json::from_str::<Value>(meta_raw).unwrap()
        );

        let meta_nulls = r#"{"champion":null,"score":null,"game":null,"game_time":null}"#;
        let cn: ClipMeta = serde_json::from_str(meta_nulls).unwrap();
        assert_eq!(serde_json::to_string(&cn).unwrap(), meta_nulls);

        // Old/corrupt file with wrong types still loads cleanly
        let bad_old = r#"{"fav":"yes","duration":"bad","tags":123,"unknown_field":42}"#;
        let cb: ClipMeta = serde_json::from_str(bad_old).unwrap();
        assert_eq!(cb.fav, None);
        assert_eq!(cb.duration, None);
        assert_eq!(cb.tags, None);
        assert_eq!(cb.extra.get("unknown_field"), Some(&json!(42)));

        let item_raw = r#"{"id":"clip.mp4","title":"Solo kill","kind":"kill","champion":"Ahri","duration":0,"score":null,"tags":["Solo kill"],"created":1700000000.25,"size":1048576,"thumb":true,"fav":false,"game":"20261202-201500","game_time":null,"folder":"","made":"","match_started":1700000000.0}"#;
        let ci: ClipItem = serde_json::from_str(item_raw).unwrap();
        assert_eq!(serde_json::to_string(&ci).unwrap(), item_raw);
        assert_eq!(
            serde_json::to_value(&ci).unwrap(),
            serde_json::from_str::<Value>(item_raw).unwrap()
        );
    }

    #[test]
    fn corrupted_games_field_does_not_panic() {
        let lib = lib();
        let dir = lib.folder.clone();
        // Write a .library.json where `_games` is not an object (used to panic on unwrap)
        std::fs::write(dir.join(".library.json"), r#"{"_games": "corrupt"}"#).unwrap();
        assert!(lib.games_all().is_empty());

        let mut info = Map::new();
        info.insert("champion".into(), json!("Ahri"));
        lib.set_game("g1", info);
        assert_eq!(lib.game("g1").unwrap()["champion"], json!("Ahri"));

        // Corrupt `_games` again as null and test add_game_point + import_sidecars
        std::fs::write(dir.join(".library.json"), r#"{"_games": null}"#).unwrap();
        lib.add_game_point(
            "g2",
            TimelinePoint {
                t: serde_json::Number::from(60),
                k: Some(Some(1)),
                d: Some(Some(0)),
                a: Some(Some(0)),
                cs: Some(Some(10)),
                extra: Map::new(),
            },
        );
        assert_eq!(lib.game("g2").unwrap()["timeline"].as_array().unwrap().len(), 1);

        std::fs::write(dir.join(".library.json"), r#"{"_games": 123}"#).unwrap();
        std::fs::write(
            dir.join("match.clipco.json"),
            r#"{"clipco": 1, "key": "g3", "game": {"champion": "Lux"}}"#,
        )
        .unwrap();
        assert_eq!(lib.import_sidecars(), 1);
        assert_eq!(lib.game("g3").unwrap()["champion"], json!("Lux"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
