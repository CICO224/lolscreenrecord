//! Champion, item, spell and rune icons and splash art from Riot's public Data Dragon CDN,
//! cached in %LOCALAPPDATA%\CLIPCO\ddragon (the same cache as the Python app).

use parking_lot::Mutex;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const CDN: &str = "https://ddragon.leagueoflegends.com";

pub struct DataDragon {
    cache: PathBuf,
    version: Mutex<Option<(String, Instant)>>,
    names: Mutex<HashMap<String, String>>,  // "kai'sa" / "kaisa" -> "Kaisa"
    by_key: Mutex<HashMap<String, String>>, // "145" -> "Kai'Sa"
}

fn alnum(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric())
}
fn chroma() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // infallible: valid constant regex literal
    R.get_or_init(|| Regex::new(r"^(.+) \([^)]*\)$").unwrap())
}

fn fetch(url: &str, secs: u64) -> Option<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(secs))
        .user_agent("CLIPCO")
        .build()
        .ok()?;
    let r = client.get(url).send().ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.bytes().ok().map(|b| b.to_vec())
}

impl DataDragon {
    pub fn new(cache: PathBuf) -> Self {
        DataDragon {
            cache,
            version: Mutex::new(None),
            names: Mutex::new(HashMap::new()),
            by_key: Mutex::new(HashMap::new()),
        }
    }

    pub fn version(&self) -> Option<String> {
        let mut v = self.version.lock();
        if let Some((ver, at)) = v.as_ref() {
            if at.elapsed() < Duration::from_secs(86400) {
                return Some(ver.clone());
            }
        }
        let fresh = fetch(&format!("{CDN}/api/versions.json"), 6)
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
            .and_then(|l| l.into_iter().next());
        let ver = fresh.or_else(|| {
            // offline: whatever was cached before
            let mut dirs: Vec<String> = std::fs::read_dir(&self.cache)
                .ok()?
                .flatten()
                .filter(|e| e.path().is_dir() && e.file_name() != "splash")
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            dirs.sort();
            dirs.pop()
        })?;
        *v = Some((ver.clone(), Instant::now()));
        Some(ver)
    }

    fn load_champions(&self) {
        if !self.names.lock().is_empty() {
            return;
        }
        let Some(ver) = self.version() else { return };
        let path = self.cache.join(&ver).join("champion.json");
        let raw = std::fs::read(&path).ok().or_else(|| {
            let b = fetch(&format!("{CDN}/cdn/{ver}/data/en_US/champion.json"), 10)?;
            let _ = std::fs::create_dir_all(path.parent()?);
            let _ = std::fs::write(&path, &b);
            Some(b)
        });
        let Some(v) = raw.and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            return;
        };
        let (mut names, mut keys) = (self.names.lock(), self.by_key.lock());
        for (cid, c) in v["data"].as_object().into_iter().flatten() {
            if let Some(n) = c["name"].as_str() {
                names.insert(n.to_lowercase(), cid.clone());
                keys.insert(c["key"].as_str().unwrap_or("").into(), n.into());
            }
            names.insert(cid.to_lowercase(), cid.clone());
        }
    }

    /// Display name ("Kai'Sa", "Wukong") -> Data Dragon id ("Kaisa", "MonkeyKing").
    pub fn champion_id(&self, name: &str) -> Option<String> {
        if name.is_empty() {
            return None;
        }
        self.load_champions();
        self.names
            .lock()
            .get(&name.to_lowercase())
            .cloned()
            .or_else(|| Some(name.chars().filter(|c| c.is_ascii_alphanumeric()).collect()))
    }

    /// The League client's champion number -> display name.
    pub fn champion_name(&self, key: &str) -> Option<String> {
        self.load_champions();
        self.by_key.lock().get(key).cloned()
    }

    fn skins_of(&self, ver: &str, cid: &str) -> Vec<(i64, String)> {
        let path = self.cache.join(ver).join("champion").join(format!("{cid}.json"));
        let raw = std::fs::read(&path).ok().or_else(|| {
            let b = fetch(&format!("{CDN}/cdn/{ver}/data/en_US/champion/{cid}.json"), 10)?;
            let _ = std::fs::create_dir_all(path.parent()?);
            let _ = std::fs::write(&path, &b);
            Some(b)
        });
        let Some(v) = raw.and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            return vec![];
        };
        v["data"][cid]["skins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Some((s["num"].as_i64()?, s["name"].as_str()?.to_string())))
            .collect()
    }

    /// A champion's skins that have their own splash art (no chromas).
    pub fn skins(&self, champion: &str) -> Vec<Value> {
        let (Some(ver), Some(cid)) = (self.version(), self.champion_id(champion)) else {
            return vec![];
        };
        if !alnum(&cid) {
            return vec![];
        }
        let mut skins = self.skins_of(&ver, &cid);
        skins.sort();
        let names: Vec<&String> = skins.iter().map(|(_, n)| n).collect();
        skins
            .iter()
            .filter(|(_, n)| !chroma().captures(n).is_some_and(|c| names.contains(&&c[1].to_string())))
            .map(|(num, n)| serde_json::json!({"num": num, "name": if *num == 0 { "Default" } else { n }}))
            .collect()
    }

    /// Local JPG of a champion's splash art (chromas and unknown skins fall back to the base skin).
    pub fn splash(&self, champion: &str, skin: i64) -> Option<PathBuf> {
        let ver = self.version()?;
        let cid = self.champion_id(champion)?;
        if !alnum(&cid) {
            return None;
        }
        let mut tries = vec![0];
        if skin > 0 {
            let skins = self.skins_of(&ver, &cid);
            let base = skins
                .iter()
                .find(|(n, _)| *n == skin)
                .and_then(|(_, name)| chroma().captures(name))
                .and_then(|c| skins.iter().find(|(_, n)| n == &c[1]).map(|(n, _)| *n))
                .unwrap_or(skin);
            tries.insert(0, base);
        }
        for num in tries {
            let path = self.cache.join("splash").join(format!("{cid}_{num}.jpg"));
            if path.exists() {
                return Some(path);
            }
            if let Some(b) = fetch(&format!("{CDN}/cdn/img/champion/splash/{cid}_{num}.jpg"), 15) {
                if b.starts_with(&[0xff, 0xd8]) {
                    let _ = std::fs::create_dir_all(path.parent()?);
                    let _ = std::fs::write(&path, &b);
                    return Some(path);
                }
            }
        }
        None
    }

    /// Local PNG for 'champion' (id or name), 'item' (id), 'spell' (SummonerFlash) or 'rune' (id).
    pub fn icon(&self, kind: &str, key: &str) -> Option<PathBuf> {
        let ver = self.version()?;
        let key = match kind {
            "champion" => self.champion_id(key)?,
            "item" | "rune" if !key.chars().all(|c| c.is_ascii_digit()) => return None,
            "item" | "rune" | "spell" => key.to_string(),
            _ => return None,
        };
        if !alnum(&key) {
            return None;
        }
        let path = self.cache.join(&ver).join(kind).join(format!("{key}.png"));
        if path.exists() {
            return Some(path);
        }
        let data = if kind == "rune" {
            self.rune_path(&ver, &key)
                .and_then(|rel| fetch(&format!("{CDN}/cdn/img/{rel}"), 6))
        } else {
            fetch(&format!("{CDN}/cdn/{ver}/img/{kind}/{key}.png"), 6).or_else(|| {
                // mode variants (ARAM/Arena) use prefixed item ids, e.g. 223069 -> 3069
                (kind == "item" && key.len() > 4)
                    .then(|| key.parse::<u64>().ok())
                    .flatten()
                    .and_then(|n| fetch(&format!("{CDN}/cdn/{ver}/img/item/{}.png", n % 10000), 6))
            })
        }?;
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(&path, data).ok()?;
        Some(path)
    }

    fn rune_path(&self, ver: &str, id: &str) -> Option<String> {
        let path = self.cache.join(ver).join("runesReforged.json");
        let raw = std::fs::read(&path).ok().or_else(|| {
            let b = fetch(&format!("{CDN}/cdn/{ver}/data/en_US/runesReforged.json"), 10)?;
            let _ = std::fs::write(&path, &b);
            Some(b)
        })?;
        let id_num: u64 = id.parse().ok()?;
        let v: Value = serde_json::from_slice(&raw).ok()?;
        for tree in v.as_array()? {
            if tree["id"].as_u64() == Some(id_num) {
                return tree["icon"].as_str().map(String::from);
            }
            for slot in tree["slots"].as_array().into_iter().flatten() {
                for r in slot["runes"].as_array().into_iter().flatten() {
                    if r["id"].as_u64() == Some(id_num) {
                        return r["icon"].as_str().map(String::from);
                    }
                }
            }
        }
        None
    }
}
