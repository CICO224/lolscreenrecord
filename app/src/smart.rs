//! How the Smart clipper builds a highlight video, ported rule for rule: tighter cuts from the game's
//! loudness, no dead screens (dead, shopping, picking an augment), a length target, beat sync to the
//! song's drops, and the small local "what you like" profile and keep model.

use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use crate::winutil::NO_WINDOW;

const STEP: f64 = 0.1; // seconds per loudness sample
pub const KINDS: [&str; 6] = ["kill", "fight", "objective", "escape", "assist", "death"];

/// ffmpeg's standard output (where the metadata filters print), at low priority.
fn stdout_of(ffmpeg: &Path, args: &[String]) -> Vec<u8> {
    Command::new(ffmpeg)
        .args(args)
        .creation_flags(NO_WINDOW | 0x4000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default()
}

/// One highlight in the video: `length` seconds of `path` from `start`.
#[derive(Clone, Debug)]
pub struct Part {
    pub path: PathBuf,
    pub start: f64,
    pub length: f64,
    pub key: f64, // the play's key second, from the part's start
    pub score: f64,
    pub kind: String,
    pub kinds: Vec<String>,
    pub manual: bool, // a clip you saved yourself: always in, never trimmed into nothing
    pub at: f64,      // when it happened (wall clock), for game order
    pub room_before: f64,
    pub room_after: f64,
    pub info: Map<String, Value>,
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

// -- tighter cuts --------------------------------------------------------------------------------
/// RMS loudness (dB) of the game sound every 0.1 s over [start, start + length].
pub fn loudness_curve(ffmpeg: &Path, path: &Path, start: f64, length: f64) -> Vec<f64> {
    let mut a: Vec<String> = ["-hide_banner", "-nostats", "-loglevel", "error"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if start > 0.0 {
        a.extend(["-ss".into(), format!("{:.3}", start.max(0.0))]);
    }
    a.extend(["-t".into(), format!("{length:.3}"), "-i".into(), path.to_string_lossy().into(), "-vn".into(), "-ac".into(), "1".into(), "-af".into(),
              "aresample=8000,asetnsamples=n=800:p=0,astats=metadata=1:reset=1,ametadata=print:key=lavfi.astats.Overall.RMS_level:file=-".into(),
              "-f".into(), "null".into(), "-".into()]);
    let out = String::from_utf8_lossy(&stdout_of(ffmpeg, &a)).into_owned();
    static R: OnceLock<Regex> = OnceLock::new();
    // infallible: valid constant regex literal
    R.get_or_init(|| Regex::new(r"RMS_level=(-?[\d.]+|-inf)").unwrap())
        .captures_iter(&out)
        .map(|c| {
            if &c[1] == "-inf" {
                -90.0
            } else {
                c[1].parse::<f64>().unwrap_or(-90.0).max(-90.0)
            }
        })
        .collect()
}

/// Where the action is: the louder-than-usual stretch around the key second (quiet gaps up to 5 s are
/// fine), with a lead-in and a tail. Gentle: removes at most half of the build-up, keeps 6 s before and
/// 3 s after the key second, never shorter than `min_len`. Returns (start, end) inside [0, length].
pub fn tighten(curve: &[f64], key: f64, length: f64) -> (f64, f64) {
    let (before, after, min_len) = (4.0, 2.0, 8.0);
    if curve.len() < 20 {
        return (0.0, length);
    }
    let floor = median(curve.to_vec());
    let loud: Vec<bool> = curve.iter().map(|v| *v > floor + 3.0).collect();
    let n = curve.len() as i64;
    let k = ((key / STEP) as i64).clamp(0, n - 1);
    let gap = (5.0 / STEP) as i64;
    let reach = |step: i64| -> i64 {
        let (mut edge, mut quiet, mut i) = (k, 0, k);
        loop {
            let more = if step < 0 { 0 < i && i < n - 1 } else { i < n - 1 };
            if !more {
                break;
            }
            i += step;
            quiet = if loud[i as usize] { 0 } else { quiet + 1 };
            if quiet > gap {
                break;
            }
            if loud[i as usize] {
                edge = i;
            }
        }
        edge
    };
    let (lo, hi) = (reach(-1), reach(1));
    let mut a = (lo as f64 * STEP - before).min(key - 6.0).min(key * 0.5).max(0.0);
    let mut b = length.min(((hi + 1) as f64 * STEP + after).max(key + 3.0));
    if b - a < min_len {
        let grow = (min_len - (b - a)) / 2.0;
        a = (a - grow).max(0.0);
        b = (b + grow).min(length);
        if b - a < min_len {
            if a == 0.0 {
                b = length.min(min_len);
            } else {
                a = (length - min_len).max(0.0);
                b = length;
            }
        }
    }
    ((a * 100.0).round() / 100.0, (b * 100.0).round() / 100.0)
}

pub fn tighten_parts(ffmpeg: &Path, parts: &mut [Part]) {
    for p in parts.iter_mut().filter(|p| !p.manual) {
        let curve = loudness_curve(ffmpeg, &p.path, p.start, p.length);
        let (a, b) = tighten(&curve, p.key, p.length);
        if b - a < p.length - 0.3 {
            p.room_before += a;
            p.room_after += p.length - b;
            p.start += a;
            p.length = b - a;
            p.key -= a;
        }
    }
}

// -- dead screens ---------------------------------------------------------------------------------
/// (brightness, colour, change) of the middle of the screen, `rate` times a second.
fn screen_stats(ffmpeg: &Path, path: &Path, start: f64, length: f64, rate: u32) -> Vec<(f64, f64, f64)> {
    let mut a: Vec<String> = ["-hide_banner", "-nostats", "-loglevel", "error", "-threads", "2"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if start > 0.0 {
        a.extend(["-ss".into(), format!("{:.3}", start.max(0.0))]);
    }
    a.extend([
        "-t".into(),
        format!("{length:.3}"),
        "-i".into(),
        path.to_string_lossy().into(),
        "-an".into(),
        "-vf".into(),
        format!("fps={rate},crop=iw*0.46:ih*0.62:iw*0.27:ih*0.12,scale=240:-2,signalstats,metadata=print:file=-"),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]);
    let out = String::from_utf8_lossy(&stdout_of(ffmpeg, &a)).into_owned();
    static R: OnceLock<Regex> = OnceLock::new();
    // infallible: valid constant regex literal
    let re = R.get_or_init(|| Regex::new(r"signalstats\.(YAVG|SATAVG|YDIF)=([\d.]+)").unwrap());
    let (mut rows, mut cur): (Vec<[f64; 3]>, Option<[f64; 3]>) = (vec![], None);
    for line in out.lines() {
        if line.contains("pts_time") {
            if let Some(c) = cur.take() {
                rows.push(c);
            }
            cur = Some([0.0; 3]);
        }
        if let Some(c) = re.captures(line) {
            let v = c[2].parse().unwrap_or(0.0);
            let slot = match &c[1] {
                "YAVG" => 0,
                "SATAVG" => 1,
                _ => 2,
            };
            cur.get_or_insert([0.0; 3])[slot] = v;
        }
    }
    if let Some(c) = cur {
        rows.push(c);
    }
    rows.into_iter().map(|r| (r[0], r[1], r[2])).collect()
}

fn dead_flags(stats: &[(f64, f64, f64)], normal: (f64, f64, f64)) -> Vec<bool> {
    let (y0, s0, d0) = normal;
    stats
        .iter()
        .map(|(y, s, d)| {
            let dim = *y < 0.65 * y0 && *s < 0.8 * s0; // dark and grey: death screen, shop
            let grey = *s < 0.55 * s0; // colour drained: augment pick, grey death
            let still = *d < 0.4 * d0 && *y < 0.8 * y0; // a menu over a frozen picture
            dim || grey || still
        })
        .collect()
}

/// Trim each play to its longest stretch without a dead screen (keeping the key second when it can) and
/// move plays that are mostly dead time down the list. `dead`: when your HP was 0, in the parts' time base.
pub fn avoid_dead(parts: &mut [Part], ffmpeg: &Path, dead: &[(f64, f64)]) {
    let rate = 2u32;
    let stats: Vec<Vec<(f64, f64, f64)>> = parts
        .iter()
        .map(|p| screen_stats(ffmpeg, &p.path, p.start, p.length, rate))
        .collect();
    let pool: Vec<&(f64, f64, f64)> = stats.iter().flatten().collect();
    if pool.len() < 10 {
        return;
    }
    let normal = (
        median(pool.iter().map(|s| s.0).collect()),
        median(pool.iter().map(|s| s.1).collect()),
        median(pool.iter().map(|s| s.2).collect()),
    );
    for (i, p) in parts.iter_mut().enumerate() {
        let mut flags = dead_flags(&stats[i], normal);
        for (a, b) in dead {
            for (j, f) in flags.iter_mut().enumerate() {
                let t = p.start + j as f64 / rate as f64;
                if *a <= t && t < *b {
                    *f = true;
                }
            }
        }
        if flags.is_empty() || !flags.iter().any(|f| *f) {
            continue;
        }
        let share = flags.iter().filter(|f| **f).count() as f64 / flags.len() as f64;
        p.info
            .insert("dead_share".into(), json!((share * 100.0).round() / 100.0));
        let mut runs = vec![];
        let mut j = 0;
        while j < flags.len() {
            if flags[j] {
                j += 1;
                continue;
            }
            let mut k = j;
            while k < flags.len() && !flags[k] {
                k += 1;
            }
            runs.push((j, k));
            j = k;
        }
        if runs.is_empty() {
            p.score *= 0.2;
            continue;
        }
        let keyi = (p.key * rate as f64) as usize;
        let Some(&best) = runs
            .iter()
            .max_by_key(|r| ((r.0 <= keyi && keyi < r.1) as usize) * 1000 + (r.1 - r.0))
        else {
            continue;
        };
        let (a, b) = (best.0 as f64 / rate as f64, p.length.min(best.1 as f64 / rate as f64));
        if b - a < 4.0 {
            p.score *= 0.3;
            continue;
        }
        if !(a <= p.key && p.key < b) {
            p.score *= 0.5;
        }
        p.room_before += a;
        p.room_after += p.length - b;
        p.start += a;
        p.length = b - a;
        p.key = (p.key - a).clamp(0.0, b - a);
        if share > 0.4 {
            p.score *= 0.7;
        }
    }
}

/// The best parts that fit in about `target` seconds (10% over is fine): your clips first, then the
/// highest scores; back in game order. 0 = no limit.
pub fn fit_length(parts: Vec<Part>, target: f64) -> Vec<Part> {
    if target <= 0.0 || parts.iter().map(|p| p.length).sum::<f64>() <= target * 1.1 {
        return parts;
    }
    let mut sorted = parts;
    sorted.sort_by(|a, b| (!a.manual).cmp(&!b.manual).then(b.score.total_cmp(&a.score)));
    let (mut chosen, mut total) = (vec![], 0.0);
    for p in sorted {
        if total + p.length <= target * 1.1 || chosen.is_empty() {
            total += p.length;
            chosen.push(p);
        }
    }
    chosen.sort_by(|a, b| a.at.total_cmp(&b.at));
    chosen
}

// -- beat sync ------------------------------------------------------------------------------------
const RATE: usize = 50; // waveform samples per second

/// The song's waveform as 50 peaks a second (0..1).
pub fn song_peaks(ffmpeg: &Path, path: &Path) -> Vec<f64> {
    let a: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        &path.to_string_lossy(),
        "-vn",
        "-ac",
        "1",
        "-ar",
        "2000",
        "-f",
        "s16le",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let data = stdout_of(ffmpeg, &a);
    let samples: Vec<i16> = data.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
    if samples.is_empty() {
        return vec![];
    }
    let peaks: Vec<f64> = samples
        .chunks(2000 / RATE)
        .map(|c| c.iter().map(|x| (*x as i32).abs()).max().unwrap_or(0) as f64)
        .collect();
    let top = peaks.iter().cloned().fold(0.0, f64::max).max(1.0);
    peaks.into_iter().map(|p| p / top).collect()
}

/// Seconds where the song suddenly gets much louder (the drops), strongest first, at least 1.5 s apart.
pub fn song_drops(peaks: &[f64]) -> Vec<f64> {
    let (r, n, most, gap) = (RATE, peaks.len(), 40, 1.5);
    if n < 3 * r {
        return vec![];
    }
    let mut acc = Vec::with_capacity(n + 1);
    acc.push(0.0);
    let mut sum = 0.0;
    for p in peaks {
        sum += p * p;
        acc.push(sum);
    }
    let avg = |a: usize, b: usize| (acc[b] - acc[a]) / (b - a) as f64;
    let mut cand = vec![];
    let mut i = 2 * r;
    while i < n - r {
        let (before, after) = (avg(i - 2 * r, i), avg(i, i + r));
        if after > 0.2 {
            cand.push((i as f64 / r as f64, after - before));
        }
        i += 2;
    }
    cand.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut picked: Vec<f64> = vec![];
    for (t, sc) in cand {
        if sc <= 0.02 || picked.len() >= most {
            break;
        }
        if picked.iter().all(|p| (p - t).abs() > gap) {
            picked.push(t);
        }
    }
    picked
}

/// Cut the parts on the song's drops; returns (the drop the first part starts on, cuts on a drop).
pub fn beat_sync(parts: &mut [Part], drops: &[f64], card: f64) -> (f64, usize) {
    let mut drops = drops.to_vec();
    drops.sort_by(|a, b| a.total_cmp(b));
    if drops.len() < 2 || parts.is_empty() {
        return (0.0, 0);
    }
    let lims: Vec<(f64, f64)> = parts
        .iter()
        .map(|p| {
            let lo = 3f64.max(p.length.min((p.key + 2.0) - (p.key - 3.0).max(0.0)));
            (lo, p.length + 12f64.min(p.room_after + p.room_before.min(4.0)))
        })
        .collect();
    let mut best: Option<(f64, f64, Vec<f64>, usize)> = None;
    for &d0 in &drops {
        let off = card - d0;
        let (mut t, mut hits, mut cost, mut lens) = (card, 0, 0.0, vec![]);
        for (p, (lo, hi)) in parts.iter().zip(&lims) {
            let mut pick: Option<f64> = None;
            for d in &drops {
                let v = d + off - t;
                if *lo - 1e-6 <= v
                    && v <= *hi + 1e-6
                    && pick.is_none_or(|pk| (v - p.length).abs() < (pk - p.length).abs())
                {
                    pick = Some(v);
                }
            }
            let chosen_len = match pick {
                None => p.length,
                Some(v) => {
                    hits += 1;
                    cost += (v - p.length).abs();
                    v
                }
            };
            lens.push(chosen_len);
            t += chosen_len;
        }
        let score = hits as f64 * 10.0 - cost * 0.4;
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, d0, lens, hits));
        }
    }
    let Some((_, d0, lens, hits)) = best else {
        return (0.0, 0);
    };
    if hits == 0 {
        return (0.0, 0);
    }
    for (p, new) in parts.iter_mut().zip(lens) {
        let delta = new - p.length;
        if delta.abs() < 0.02 {
            continue;
        }
        if delta < 0.0 {
            // shorter: the build-up first (never the play itself)
            let cut = (-delta).min((p.key - 3.0).max(0.0));
            p.start += cut;
            p.key -= cut;
            p.length = new;
        } else {
            // longer: after the play first, then a little build-up
            let add_after = delta.min(p.room_after);
            let add_before = (delta - add_after).min(p.room_before);
            p.room_after -= add_after;
            p.room_before -= add_before;
            p.start -= add_before;
            p.key += add_before;
            p.length += add_after + add_before;
        }
    }
    (d0, hits)
}

// -- what you like --------------------------------------------------------------------------------
/// What you keep, favorite, export and share (+) and what you delete or untick (-), per kind of play,
/// in %LOCALAPPDATA%\CLIPCO\taste.json (the same file as the Python app).
pub struct Taste {
    path: PathBuf,
    data: Mutex<Map<String, Value>>,
    model: Mutex<Option<KeepModel>>,
}

fn kinds_of(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
        Value::String(s) => vec![s.clone()],
        _ => vec![],
    }
    .into_iter()
    .filter(|k| KINDS.contains(&k.as_str()))
    .collect()
}

impl Taste {
    pub fn new(path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None })
            .unwrap_or_default();
        Taste {
            path,
            data: Mutex::new(data),
            model: Mutex::new(None),
        }
    }
    fn save(&self, d: &Map<String, Value>) {
        if let Some(p) = self.path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let _ = std::fs::write(&self.path, Value::Object(d.clone()).to_string());
    }
    pub fn note(&self, kinds: &Value, weight: f64) {
        let ks = kinds_of(kinds);
        if ks.is_empty() {
            return;
        }
        let mut d = self.data.lock();
        for k in ks {
            let cur = d
                .get(&k)
                .and_then(Value::as_array)
                .map(|a| {
                    (
                        a.first().and_then(Value::as_f64).unwrap_or(0.0),
                        a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                    )
                })
                .unwrap_or((0.0, 0.0));
            let (mut pos, mut neg) = cur;
            if weight > 0.0 {
                pos += weight
            } else {
                neg -= weight
            }
            d.insert(k, json!([(pos * 100.0).round() / 100.0, (neg * 100.0).round() / 100.0]));
        }
        self.save(&d);
    }
    /// 0.6..1.6: how much more (or less) you seem to like this kind of play.
    pub fn factor(&self, kinds: &Value) -> f64 {
        let ks = kinds_of(kinds);
        if ks.is_empty() {
            return 1.0;
        }
        let d = self.data.lock();
        let f = ks
            .iter()
            .map(|k| {
                let a = d.get(k).and_then(Value::as_array);
                let (p, n) = a
                    .map(|a| {
                        (
                            a.first().and_then(Value::as_f64).unwrap_or(0.0),
                            a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                        )
                    })
                    .unwrap_or((0.0, 0.0));
                (p + 3.0) / (n + 3.0)
            })
            .fold(f64::MIN, f64::max);
        (f.sqrt().clamp(0.6, 1.6) * 100.0).round() / 100.0
    }
    pub fn summary(&self) -> Value {
        let keys: Vec<String> = self
            .data
            .lock()
            .keys()
            .filter(|k| KINDS.contains(&k.as_str()))
            .cloned()
            .collect();
        Value::Object(
            keys.into_iter()
                .map(|k| {
                    let f = self.factor(&json!(k));
                    (k, json!(f))
                })
                .collect(),
        )
    }
    pub fn reset(&self) {
        let mut d = self.data.lock();
        d.clear();
        self.save(&d);
        *self.model.lock() = Some(KeepModel::default());
    }

    pub fn add_example(&self, item: &Value, weight: f64, key: &str) {
        let ex = json!({"y": if weight > 0.0 { 1 } else { 0 }, "w": weight.abs(), "s": summarize(item), "key": key, "t": crate::capture::now().round()});
        {
            let mut d = self.data.lock();
            let entry = d.entry("_examples").or_insert_with(|| json!([]));
            if !entry.is_array() {
                *entry = json!([]);
            }
            let Some(exs) = entry.as_array_mut() else {
                return;
            };
            if !key.is_empty() {
                exs.retain(|e| e["key"] != key);
            } // the latest opinion on a clip wins
            exs.push(ex);
            let n = exs.len();
            if n > 1000 {
                exs.drain(..n - 1000);
            }
            let snapshot = d.clone();
            self.save(&snapshot);
        }
        self.retrain();
    }
    fn retrain(&self) {
        let exs: Vec<Value> = self
            .data
            .lock()
            .get("_examples")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut m = KeepModel::default();
        m.train(&exs);
        *self.model.lock() = Some(m);
    }
    /// What a rated play looks like (from the vision model), for the keep model.
    pub fn add_visual(&self, key: &str, vis: Value) {
        {
            let mut d = self.data.lock();
            if let Some(exs) = d.get_mut("_examples").and_then(Value::as_array_mut) {
                for e in exs.iter_mut().filter(|e| e["key"] == key) {
                    e["s"]["vis"] = vis.clone();
                }
            }
            let snapshot = d.clone();
            self.save(&snapshot);
        }
        self.retrain();
    }

    /// 0..1: how likely you are to keep a play like this (None until there are enough examples).
    pub fn keep_chance(&self, item: &Value) -> Option<f64> {
        if self.model.lock().is_none() {
            self.retrain();
        }
        self.model.lock().as_ref().and_then(|m| m.predict(&summarize(item)))
    }
    pub fn model_info(&self) -> Value {
        let d = self.data.lock();
        let exs = d
            .get("_examples")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let m = self.model.lock();
        json!({"examples": exs.len(), "liked": exs.iter().filter(|e| e["y"].as_i64().unwrap_or(0) > 0).count(),
               "trained": m.as_ref().is_some_and(|m| m.w.is_some()), "accuracy": m.as_ref().map_or(0.0, |m| m.accuracy),
               "with_vision": exs.iter().filter(|e| e["s"].get("vis").is_some()).count()})
    }
}

/// The few things the keep model learns from, for a clip or a moment.
pub fn summarize(item: &Value) -> Value {
    let kinds = if item["kinds"].is_array() {
        kinds_of(&item["kinds"])
    } else {
        kinds_of(&item["kind"])
    };
    let mut s = json!({"kinds": kinds, "score": item["score"].as_f64().unwrap_or(0.0),
        "tags": item["tags"].as_array().map(|a| a.iter().take(8).map(|t| json!(t.as_str().unwrap_or("").chars().take(40).collect::<String>())).collect::<Vec<_>>()).unwrap_or_default(),
        "length": item["length"].as_f64().or(item["duration"].as_f64()).unwrap_or(0.0),
        "minute": item["game_time"].as_f64().unwrap_or(0.0) / 60.0});
    if !item["vis"].is_null() {
        s["vis"] = item["vis"].clone();
    }
    s
}

const FEATURES: usize = 20; // k_* (6), score, multikill, shutdown, solo, outplay, steal, ace, length, minute, has_vis, motion, flash, color, looks_liked

fn cos(a: &[f64], b: &[f64]) -> f64 {
    let d: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let n = a.iter().map(|x| x * x).sum::<f64>().sqrt() * b.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n == 0.0 {
        d
    } else {
        d / n
    }
}

fn emb(v: &Value) -> Option<Vec<f64>> {
    v["vis"]["emb"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
}

fn features(s: &Value, centroids: &(Option<Vec<f64>>, Option<Vec<f64>>)) -> Vec<f64> {
    let mut f = vec![0.0; FEATURES];
    for k in s["kinds"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(i) = KINDS.iter().position(|x| *x == k) {
            f[i] = 1.0;
        }
    }
    f[6] = s["score"].as_f64().unwrap_or(0.0).max(0.0).ln_1p() / 3.0;
    let tags = [
        ("double", 7, 0.25),
        ("triple", 7, 0.5),
        ("quadra", 7, 0.75),
        ("penta", 7, 1.0),
        ("shutdown", 8, 1.0),
        ("solo", 9, 1.0),
        ("outplay", 10, 1.0),
        ("steal", 11, 1.0),
        ("ace", 12, 1.0),
    ];
    for t in s["tags"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let low = t.to_lowercase();
        for (word, i, v) in tags {
            if low.contains(word) {
                f[i] = f[i].max(v);
            }
        }
    }
    f[13] = (s["length"].as_f64().unwrap_or(0.0) / 60.0).min(2.0);
    f[14] = (s["minute"].as_f64().unwrap_or(0.0) / 40.0).min(1.5);
    if let Some(vis) = s.get("vis").filter(|v| v.is_object()) {
        f[15] = 1.0;
        f[16] = vis["motion"].as_f64().unwrap_or(0.0);
        f[17] = vis["flash"].as_f64().unwrap_or(0.0);
        f[18] = vis["color"].as_f64().unwrap_or(0.0);
        if let Some(e) = emb(s) {
            f[19] = centroids.0.as_ref().map_or(0.0, |p| cos(&e, p)) - centroids.1.as_ref().map_or(0.0, |n| cos(&e, n));
        }
    }
    f
}

/// Logistic regression on your own examples: about 20 numbers, trained in milliseconds.
#[derive(Default)]
pub struct KeepModel {
    w: Option<Vec<f64>>,
    centroids: (Option<Vec<f64>>, Option<Vec<f64>>),
    accuracy: f64,
}

impl KeepModel {
    fn train(&mut self, examples: &[Value]) -> bool {
        let pos: Vec<&Value> = examples
            .iter()
            .filter(|e| e["y"].as_f64().unwrap_or(0.0) > 0.0)
            .collect();
        let neg: Vec<&Value> = examples
            .iter()
            .filter(|e| e["y"].as_f64().unwrap_or(0.0) <= 0.0)
            .collect();
        if examples.len() < 20 || pos.len() < 5 || neg.len() < 5 {
            self.w = None;
            return false;
        }
        let centroid = |es: &[&Value]| -> Option<Vec<f64>> {
            let embs: Vec<Vec<f64>> = es.iter().filter_map(|e| emb(&e["s"])).collect();
            if embs.is_empty() {
                return None;
            }
            let n = embs[0].len();
            Some(
                (0..n)
                    .map(|j| embs.iter().map(|e| e.get(j).copied().unwrap_or(0.0)).sum::<f64>() / embs.len() as f64)
                    .collect(),
            )
        };
        self.centroids = (centroid(&pos), centroid(&neg));
        let x: Vec<Vec<f64>> = examples
            .iter()
            .map(|e| {
                let mut f = features(&e["s"], &self.centroids);
                f.push(1.0);
                f
            })
            .collect();
        let y: Vec<f64> = examples
            .iter()
            .map(|e| if e["y"].as_f64().unwrap_or(0.0) > 0.0 { 1.0 } else { 0.0 })
            .collect();
        let wt: Vec<f64> = examples.iter().map(|e| e["w"].as_f64().unwrap_or(1.0).abs()).collect();
        let tot: f64 = wt.iter().sum::<f64>().max(1e-9);
        let mut w = vec![0.0; FEATURES + 1];
        for _ in 0..400 {
            let mut grad = vec![0.0; w.len()];
            for ((xi, yi), wi) in x.iter().zip(&y).zip(&wt) {
                let z: f64 = w.iter().zip(xi).map(|(a, b)| a * b).sum::<f64>().clamp(-30.0, 30.0);
                let err = (1.0 / (1.0 + (-z).exp()) - yi) * wi;
                for (g, xj) in grad.iter_mut().zip(xi) {
                    *g += err * xj;
                }
            }
            for (wj, g) in w.iter_mut().zip(&grad) {
                *wj -= 0.5 * (g / tot + 0.01 * *wj);
            }
        }
        let p =
            |xi: &Vec<f64>| 1.0 / (1.0 + (-w.iter().zip(xi).map(|(a, b)| a * b).sum::<f64>().clamp(-30.0, 30.0)).exp());
        let right = x
            .iter()
            .zip(&y)
            .filter(|(xi, yi)| (p(xi) >= 0.5) == (**yi > 0.5))
            .count();
        self.accuracy = (right as f64 / x.len() as f64 * 100.0).round() / 100.0;
        self.w = Some(w);
        true
    }
    fn predict(&self, s: &Value) -> Option<f64> {
        let w = self.w.as_ref()?;
        let mut f = features(s, &self.centroids);
        f.push(1.0);
        Some(1.0 / (1.0 + (-w.iter().zip(&f).map(|(a, b)| a * b).sum::<f64>().clamp(-30.0, 30.0)).exp()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn part(len: f64, key: f64, score: f64, at: f64, manual: bool) -> Part {
        Part {
            path: "x".into(),
            start: 0.0,
            length: len,
            key,
            score,
            kind: "kill".into(),
            kinds: vec![],
            manual,
            at,
            room_before: 0.0,
            room_after: 10.0,
            info: Map::new(),
        }
    }

    #[test]
    fn tighten_keeps_the_action() {
        let mut curve = vec![-40.0; 300]; // 30 s, a loud stretch from 18 s to 22 s
        for v in curve.iter_mut().take(220).skip(180) {
            *v = -20.0;
        }
        let (a, b) = tighten(&curve, 20.0, 30.0);
        assert!((9.0..=14.0).contains(&a), "{a}"); // 4 s lead-in, at most half the build-up
        assert!((b - 24.1).abs() < 0.2, "{b}");
    }

    #[test]
    fn length_target_keeps_your_clips_and_the_best() {
        let parts = vec![
            part(20.0, 10.0, 3.0, 1.0, false),
            part(20.0, 10.0, 9.0, 2.0, false),
            part(20.0, 10.0, 0.0, 3.0, true),
        ];
        let out = fit_length(parts, 40.0);
        assert_eq!(out.iter().map(|p| p.at).collect::<Vec<_>>(), vec![2.0, 3.0]);
    }

    #[test]
    fn beat_sync_lands_cuts_on_drops() {
        let mut parts = vec![part(10.0, 6.0, 1.0, 0.0, false), part(10.0, 6.0, 1.0, 1.0, false)];
        let (_, hits) = beat_sync(&mut parts, &[5.0, 14.0, 25.0], 3.0);
        assert!(hits >= 1);
    }

    #[test]
    fn taste_factor_like_the_python_app() {
        let t = Taste::new(std::env::temp_dir().join(format!("clipco-taste-{}.json", std::process::id())));
        t.reset();
        for _ in 0..6 {
            t.note(&json!("kill"), 1.0);
        }
        assert_eq!(t.factor(&json!(["kill"])), 1.6); // sqrt((6+3)/3) = 1.73 -> capped
        t.note(&json!("death"), -1.0);
        assert_eq!(t.factor(&json!("death")), 0.87);
        assert_eq!(t.factor(&json!("nothing")), 1.0);
    }

    fn tmp_taste() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("clipco-smart-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("taste.json")
    }

    fn part_room(len: f64, key: f64, score: f64, at: f64, manual: bool, before: f64, after: f64) -> Part {
        Part {
            path: "x.mp4".into(),
            start: 0.0,
            length: len,
            key,
            score,
            kind: "kill".into(),
            kinds: vec!["kill".into()],
            manual,
            at,
            room_before: before,
            room_after: after,
            info: Map::new(),
        }
    }

    #[test]
    fn tighten_trims_to_the_loud_part() {
        let mut curve = vec![-50.0; 90];
        curve.extend(vec![-20.0; 80]);
        curve.extend(vec![-50.0; 30]);
        let (a, b) = tighten(&curve, 13.0, 20.0);
        assert!((a - 5.0).abs() <= 0.2, "{a}");
        assert!((b - 19.0).abs() <= 0.2, "{b}");
        assert!(a <= 13.0 - 6.0);
        assert!(b >= 13.0 + 3.0);
    }

    #[test]
    fn tighten_never_more_than_half_the_build_up() {
        let mut curve = vec![-50.0; 280];
        curve.extend(vec![-20.0; 20]);
        curve.extend(vec![-50.0; 50]);
        let (a, _) = tighten(&curve, 28.0, 35.0);
        assert!(a <= 14.0, "{a}");
    }

    #[test]
    fn tighten_quiet_game_keeps_the_play() {
        let (a, b) = tighten(&vec![-60.0; 200], 15.0, 20.0);
        assert!(a <= 9.0, "{a}");
        assert!(b >= 18.0, "{b}");
        assert!(b - a >= 8.0);
    }

    #[test]
    fn tighten_short_curve_is_left_alone() {
        assert_eq!(tighten(&[-20.0; 5], 1.0, 20.0), (0.0, 20.0));
    }

    #[test]
    fn dead_flags_shop_death_and_menus() {
        let normal = (85.0, 23.0, 33.0);
        let rows = [
            (90.0, 22.0, 35.0),
            (35.0, 12.0, 8.0),
            (69.0, 11.0, 13.0),
            (52.0, 26.0, 31.0),
            (100.0, 30.0, 40.0),
            (60.0, 22.0, 9.0),
        ];
        assert_eq!(dead_flags(&rows, normal), vec![false, true, true, false, false, true]);
    }

    #[test]
    fn fit_length_keeps_best_and_your_clips_in_order() {
        let parts = vec![
            part_room(20.0, 15.0, 2.0, 1.0, false, 0.0, 0.0),
            part_room(20.0, 15.0, 9.0, 2.0, false, 0.0, 0.0),
            part_room(20.0, 15.0, 1.0, 3.0, true, 0.0, 0.0),
            part_room(20.0, 15.0, 7.0, 4.0, false, 0.0, 0.0),
        ];
        let out = fit_length(parts.clone(), 60.0);
        assert_eq!(out.iter().map(|p| p.at).collect::<Vec<_>>(), vec![2.0, 3.0, 4.0]);
        assert_eq!(fit_length(parts, 0.0).len(), 4);
    }

    #[test]
    fn song_drops_found() {
        let mut unit = vec![0.05; 50 * 4];
        unit.extend(vec![0.9; 50 * 4]);
        let mut peaks = Vec::with_capacity(unit.len() * 3);
        for _ in 0..3 {
            peaks.extend_from_slice(&unit);
        }
        let drops = song_drops(&peaks);
        let mut top3: Vec<i64> = drops.iter().take(3).map(|d| d.round() as i64).collect();
        top3.sort();
        assert_eq!(top3, vec![4, 12, 20]);
    }

    #[test]
    fn beat_sync_cuts_land_on_drops_and_keep_play() {
        let drops = [3.0, 13.0, 21.0, 33.0, 41.0];
        let mut parts = vec![
            part_room(9.5, 6.0, 5.0, 0.0, false, 5.0, 10.0),
            part_room(8.5, 5.0, 5.0, 1.0, false, 5.0, 10.0),
            part_room(11.0, 7.0, 5.0, 2.0, false, 5.0, 10.0),
        ];
        let (d0, hits) = beat_sync(&mut parts, &drops, 3.0);
        assert!(hits >= 2, "hits={hits}");
        let mut t = 3.0;
        let mut ends = vec![];
        for p in &parts {
            t += p.length;
            ends.push(((t - 3.0 + d0) * 100.0).round() / 100.0);
        }
        let aligned = ends
            .iter()
            .filter(|e| drops.iter().any(|d| (**e - d).abs() < 0.05))
            .count();
        assert!(aligned >= hits);
        for p in &parts {
            assert!(p.key >= 0.0);
            assert!(p.key + 2.0 <= p.length + 1e-6);
        }
    }

    #[test]
    fn taste_likes_dislikes_persistence_and_reset() {
        let p = tmp_taste();
        let t = Taste::new(p.clone());
        assert_eq!(t.factor(&json!("kill")), 1.0);
        for _ in 0..6 {
            t.note(&json!("objective"), 1.0);
            t.note(&json!("escape"), -1.0);
        }
        assert!(t.factor(&json!("objective")) > 1.2);
        assert!(t.factor(&json!("escape")) < 0.8);
        assert!(t.factor(&json!("objective")) <= 1.6);
        assert!(t.factor(&json!(["escape", "objective"])) >= t.factor(&json!("objective")));
        let t2 = Taste::new(p);
        assert_eq!(t2.factor(&json!("objective")), t.factor(&json!("objective")));
        t.reset();
        assert_eq!(t.factor(&json!("objective")), 1.0);
    }

    #[test]
    fn keep_model_learns_your_taste() {
        let t = Taste::new(tmp_taste());
        assert!(t.keep_chance(&json!({"kind": "kill", "score": 5})).is_none());
        let mut rng = 0x1234_5678u64;
        let mut next = || -> f64 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((rng >> 33) as f64) / ((1u64 << 31) as f64)
        };
        let kinds = ["objective", "escape", "fight"];
        for i in 0..40 {
            let kind = kinds[i % 3];
            let motion = next();
            let score = 3.0 + 7.0 * next();
            let liked = kind == "objective" || (kind == "fight" && motion > 0.5);
            t.add_example(
                &json!({"kind": kind, "score": score, "duration": 20,
                                  "vis": {"motion": motion, "flash": 0.05, "color": 0.15}}),
                if liked { 1.0 } else { -1.0 },
                &i.to_string(),
            );
        }
        let info = t.model_info();
        assert_eq!(info["trained"], json!(true));
        assert_eq!(info["examples"], json!(40));
        let obj = t
            .keep_chance(&json!({"kind": "objective", "score": 5, "duration": 20}))
            .unwrap();
        let esc = t
            .keep_chance(&json!({"kind": "escape", "score": 5, "duration": 20}))
            .unwrap();
        assert!(obj > 0.6, "obj={obj}");
        assert!(esc < 0.4, "esc={esc}");
        let busy = t.keep_chance(&json!({"kind": "fight", "score": 5, "duration": 20, "vis": {"motion": 0.9, "flash": 0.05, "color": 0.15}})).unwrap();
        let calm = t.keep_chance(&json!({"kind": "fight", "score": 5, "duration": 20, "vis": {"motion": 0.1, "flash": 0.05, "color": 0.15}})).unwrap();
        assert!(busy > calm, "busy={busy}, calm={calm}");
    }

    #[test]
    fn keep_model_latest_opinion_wins_and_remembered() {
        let p = tmp_taste();
        let t = Taste::new(p.clone());
        t.add_example(&json!({"kind": "kill", "score": 5}), 1.0, "clip.mp4");
        t.add_example(&json!({"kind": "kill", "score": 5}), -1.0, "clip.mp4");
        let info = Taste::new(p).model_info();
        assert_eq!(info["examples"], json!(1));
        assert_eq!(info["liked"], json!(0));
    }

    #[test]
    fn corrupted_taste_file_does_not_panic() {
        let p = tmp_taste();
        // Short arrays and non-array `_examples` used to panic with out-of-bounds / unwrap
        std::fs::write(&p, r#"{"kill": [], "fight": [2.0], "_examples": "not_an_array"}"#).unwrap();
        let t = Taste::new(p.clone());
        assert!(t.factor(&json!("kill")) >= 0.6);
        assert!(t.factor(&json!("fight")) >= 0.6);
        t.note(&json!("kill"), 1.0);
        t.note(&json!("fight"), -1.0);
        t.add_example(&json!({"kind": "kill", "score": 5}), 1.0, "c1.mp4");
        assert_eq!(t.model_info()["examples"], json!(1));
        let _ = std::fs::remove_file(&p);
    }
}
