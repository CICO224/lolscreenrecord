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
    Command::new(ffmpeg).args(args).creation_flags(NO_WINDOW | 0x4000).stdin(Stdio::null()).stderr(Stdio::null())
        .output().map(|o| o.stdout).unwrap_or_default()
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
    if v.is_empty() { return 0.0; }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

// -- tighter cuts --------------------------------------------------------------------------------
/// RMS loudness (dB) of the game sound every 0.1 s over [start, start + length].
pub fn loudness_curve(ffmpeg: &Path, path: &Path, start: f64, length: f64) -> Vec<f64> {
    let mut a: Vec<String> = ["-hide_banner", "-nostats", "-loglevel", "error"].iter().map(|s| s.to_string()).collect();
    if start > 0.0 { a.extend(["-ss".into(), format!("{:.3}", start.max(0.0))]); }
    a.extend(["-t".into(), format!("{length:.3}"), "-i".into(), path.to_string_lossy().into(), "-vn".into(), "-ac".into(), "1".into(), "-af".into(),
              "aresample=8000,asetnsamples=n=800:p=0,astats=metadata=1:reset=1,ametadata=print:key=lavfi.astats.Overall.RMS_level:file=-".into(),
              "-f".into(), "null".into(), "-".into()]);
    let out = String::from_utf8_lossy(&stdout_of(ffmpeg, &a)).into_owned();
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"RMS_level=(-?[\d.]+|-inf)").unwrap()).captures_iter(&out)
        .map(|c| if &c[1] == "-inf" { -90.0 } else { c[1].parse::<f64>().unwrap_or(-90.0).max(-90.0) }).collect()
}

/// How much louder the game got than usual in this stretch: its loudest second minus its median, in dB.
pub fn audio_lift(curve: &[f64]) -> Option<f64> {
    if curve.len() < 30 { return None; } // under 3 s: nothing to compare with
    let mut v = curve.to_vec(); v.sort_by(f64::total_cmp);
    let typical = v[v.len() / 2];
    let peak = curve.windows(10).map(|w| w.iter().sum::<f64>() / 10.0).fold(f64::MIN, f64::max);
    Some(((peak - typical).max(0.0) * 10.0).round() / 10.0)
}

/// Where the action is: the louder-than-usual stretch around the key second (quiet gaps up to 5 s are
/// fine), with a lead-in and a tail. Gentle: removes at most half of the build-up, keeps 6 s before and
/// 3 s after the key second, never shorter than `min_len`. Returns (start, end) inside [0, length].
pub fn tighten(curve: &[f64], key: f64, length: f64) -> (f64, f64) {
    let (before, after, min_len) = (4.0, 2.0, 8.0);
    if curve.len() < 20 { return (0.0, length); }
    let floor = median(curve.to_vec());
    let loud: Vec<bool> = curve.iter().map(|v| *v > floor + 3.0).collect();
    let n = curve.len() as i64;
    let k = ((key / STEP) as i64).clamp(0, n - 1);
    let gap = (5.0 / STEP) as i64;
    let reach = |step: i64| -> i64 {
        let (mut edge, mut quiet, mut i) = (k, 0, k);
        loop {
            let more = if step < 0 { 0 < i && i < n - 1 } else { i < n - 1 };
            if !more { break; }
            i += step;
            quiet = if loud[i as usize] { 0 } else { quiet + 1 };
            if quiet > gap { break; }
            if loud[i as usize] { edge = i; }
        }
        edge
    };
    let (lo, hi) = (reach(-1), reach(1));
    let mut a = (lo as f64 * STEP - before).min(key - 6.0).min(key * 0.5).max(0.0);
    let mut b = length.min(((hi + 1) as f64 * STEP + after).max(key + 3.0));
    if b - a < min_len {
        let grow = (min_len - (b - a)) / 2.0;
        a = (a - grow).max(0.0); b = (b + grow).min(length);
        if b - a < min_len { if a == 0.0 { b = length.min(min_len); } else { a = (length - min_len).max(0.0); b = length; } }
    }
    ((a * 100.0).round() / 100.0, (b * 100.0).round() / 100.0)
}

pub fn tighten_parts(ffmpeg: &Path, parts: &mut [Part]) {
    let n = parts.len();
    for (i, p) in parts.iter_mut().enumerate() {
        crate::progress::report(i as f64 / n as f64);
        if p.manual { continue; }
        let curve = loudness_curve(ffmpeg, &p.path, p.start, p.length);
        let (a, b) = tighten(&curve, p.key, p.length);
        if b - a < p.length - 0.3 {
            p.room_before += a; p.room_after += p.length - b;
            p.start += a; p.length = b - a; p.key -= a;
        }
    }
}

// -- dead screens ---------------------------------------------------------------------------------
/// (brightness, colour, change) of the middle of the screen, `rate` times a second.
fn screen_stats(ffmpeg: &Path, path: &Path, start: f64, length: f64, rate: u32) -> Vec<(f64, f64, f64)> {
    let mut a: Vec<String> = ["-hide_banner", "-nostats", "-loglevel", "error", "-threads", "2"].iter().map(|s| s.to_string()).collect();
    if start > 0.0 { a.extend(["-ss".into(), format!("{:.3}", start.max(0.0))]); }
    a.extend(["-t".into(), format!("{length:.3}"), "-i".into(), path.to_string_lossy().into(), "-an".into(), "-vf".into(),
              format!("fps={rate},crop=iw*0.46:ih*0.62:iw*0.27:ih*0.12,scale=240:-2,signalstats,metadata=print:file=-"), "-f".into(), "null".into(), "-".into()]);
    let out = String::from_utf8_lossy(&stdout_of(ffmpeg, &a)).into_owned();
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r"signalstats\.(YAVG|SATAVG|YDIF)=([\d.]+)").unwrap());
    let (mut rows, mut cur): (Vec<[f64; 3]>, Option<[f64; 3]>) = (vec![], None);
    for line in out.lines() {
        if line.contains("pts_time") { if let Some(c) = cur.take() { rows.push(c); } cur = Some([0.0; 3]); }
        if let Some(c) = re.captures(line) {
            let v = c[2].parse().unwrap_or(0.0);
            let slot = match &c[1] { "YAVG" => 0, "SATAVG" => 1, _ => 2 };
            cur.get_or_insert([0.0; 3])[slot] = v;
        }
    }
    if let Some(c) = cur { rows.push(c); }
    rows.into_iter().map(|r| (r[0], r[1], r[2])).collect()
}

fn dead_flags(stats: &[(f64, f64, f64)], normal: (f64, f64, f64)) -> Vec<bool> {
    let (y0, s0, d0) = normal;
    stats.iter().map(|(y, s, d)| {
        let dim = *y < 0.65 * y0 && *s < 0.8 * s0;   // dark and grey: death screen, shop
        let grey = *s < 0.55 * s0;                    // colour drained: augment pick, grey death
        let still = *d < 0.4 * d0 && *y < 0.8 * y0;   // a menu over a frozen picture
        dim || grey || still
    }).collect()
}

/// Trim each play to its longest stretch without a dead screen (keeping the key second when it can) and
/// move plays that are mostly dead time down the list. `dead`: when your HP was 0, in the parts' time base.
pub fn avoid_dead(parts: &mut [Part], ffmpeg: &Path, dead: &[(f64, f64)]) {
    let rate = 2u32;
    let n = parts.len();
    let stats: Vec<Vec<(f64, f64, f64)>> = parts.iter().enumerate().map(|(i, p)| {
        crate::progress::report(i as f64 / n as f64);
        screen_stats(ffmpeg, &p.path, p.start, p.length, rate)
    }).collect();
    let pool: Vec<&(f64, f64, f64)> = stats.iter().flatten().collect();
    if pool.len() < 10 { return; }
    let normal = (median(pool.iter().map(|s| s.0).collect()), median(pool.iter().map(|s| s.1).collect()), median(pool.iter().map(|s| s.2).collect()));
    for (i, p) in parts.iter_mut().enumerate() {
        let mut flags = dead_flags(&stats[i], normal);
        for (a, b) in dead {
            for (j, f) in flags.iter_mut().enumerate() { let t = p.start + j as f64 / rate as f64; if *a <= t && t < *b { *f = true; } }
        }
        if flags.is_empty() || !flags.iter().any(|f| *f) { continue; }
        let share = flags.iter().filter(|f| **f).count() as f64 / flags.len() as f64;
        p.info.insert("dead_share".into(), json!((share * 100.0).round() / 100.0));
        let mut runs = vec![];
        let mut j = 0;
        while j < flags.len() {
            if flags[j] { j += 1; continue; }
            let mut k = j;
            while k < flags.len() && !flags[k] { k += 1; }
            runs.push((j, k)); j = k;
        }
        if runs.is_empty() { p.score *= 0.2; continue; }
        let keyi = (p.key * rate as f64) as usize;
        let best = *runs.iter().max_by_key(|r| ((r.0 <= keyi && keyi < r.1) as usize) * 1000 + (r.1 - r.0)).unwrap();
        let (a, b) = (best.0 as f64 / rate as f64, p.length.min(best.1 as f64 / rate as f64));
        if b - a < 4.0 { p.score *= 0.3; continue; }
        if !(a <= p.key && p.key < b) { p.score *= 0.5; }
        p.room_before += a; p.room_after += p.length - b;
        p.start += a; p.length = b - a; p.key = (p.key - a).clamp(0.0, b - a);
        if share > 0.4 { p.score *= 0.7; }
    }
}

/// The best parts that fit in about `target` seconds (10% over is fine): your clips first, then the
/// highest scores; back in game order. 0 = no limit.
pub fn fit_length(parts: Vec<Part>, target: f64) -> Vec<Part> {
    if target <= 0.0 || parts.iter().map(|p| p.length).sum::<f64>() <= target * 1.1 { return parts; }
    let mut sorted = parts;
    sorted.sort_by(|a, b| (!a.manual).cmp(&!b.manual).then(b.score.total_cmp(&a.score)));
    let (mut chosen, mut total) = (vec![], 0.0);
    for p in sorted { if total + p.length <= target * 1.1 || chosen.is_empty() { total += p.length; chosen.push(p); } }
    chosen.sort_by(|a, b| a.at.total_cmp(&b.at));
    chosen
}

// -- beat sync ------------------------------------------------------------------------------------
const RATE: usize = 50; // waveform samples per second

/// The song's waveform as 50 peaks a second (0..1).
pub fn song_peaks(ffmpeg: &Path, path: &Path) -> Vec<f64> {
    let a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-i", &path.to_string_lossy(), "-vn", "-ac", "1", "-ar", "2000", "-f", "s16le", "-"]
        .iter().map(|s| s.to_string()).collect();
    let data = stdout_of(ffmpeg, &a);
    let samples: Vec<i16> = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    if samples.is_empty() { return vec![]; }
    let peaks: Vec<f64> = samples.chunks(2000 / RATE).map(|c| c.iter().map(|x| (*x as i32).abs()).max().unwrap_or(0) as f64).collect();
    let top = peaks.iter().cloned().fold(0.0, f64::max).max(1.0);
    peaks.into_iter().map(|p| p / top).collect()
}

/// Seconds where the song suddenly gets much louder (the drops), strongest first, at least 1.5 s apart.
pub fn song_drops(peaks: &[f64]) -> Vec<f64> {
    let (r, n, most, gap) = (RATE, peaks.len(), 40, 1.5);
    if n < 3 * r { return vec![]; }
    let mut acc = vec![0.0];
    for p in peaks { acc.push(acc.last().unwrap() + p * p); }
    let avg = |a: usize, b: usize| (acc[b] - acc[a]) / (b - a) as f64;
    let mut cand = vec![];
    let mut i = 2 * r;
    while i < n - r { let (before, after) = (avg(i - 2 * r, i), avg(i, i + r)); if after > 0.2 { cand.push((i as f64 / r as f64, after - before)); } i += 2; }
    cand.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut picked: Vec<f64> = vec![];
    for (t, sc) in cand {
        if sc <= 0.02 || picked.len() >= most { break; }
        if picked.iter().all(|p| (p - t).abs() > gap) { picked.push(t); }
    }
    picked
}

/// Cut the parts on the song's drops; returns (the drop the first part starts on, cuts on a drop).
pub fn beat_sync(parts: &mut [Part], drops: &[f64], card: f64) -> (f64, usize) {
    let mut drops = drops.to_vec();
    drops.sort_by(|a, b| a.total_cmp(b));
    if drops.len() < 2 || parts.is_empty() { return (0.0, 0); }
    let lims: Vec<(f64, f64)> = parts.iter().map(|p| {
        let lo = 3f64.max(p.length.min((p.key + 2.0) - (p.key - 3.0).max(0.0)));
        (lo, p.length + 12f64.min(p.room_after + p.room_before.min(4.0)))
    }).collect();
    let mut best: Option<(f64, f64, Vec<f64>, usize)> = None;
    for &d0 in &drops {
        let off = card - d0;
        let (mut t, mut hits, mut cost, mut lens) = (card, 0, 0.0, vec![]);
        for (p, (lo, hi)) in parts.iter().zip(&lims) {
            let mut pick: Option<f64> = None;
            for d in &drops {
                let v = d + off - t;
                if *lo - 1e-6 <= v && v <= *hi + 1e-6 && pick.map_or(true, |pk| (v - p.length).abs() < (pk - p.length).abs()) { pick = Some(v); }
            }
            match pick { None => lens.push(p.length), Some(v) => { hits += 1; cost += (v - p.length).abs(); lens.push(v); } }
            t += *lens.last().unwrap();
        }
        let score = hits as f64 * 10.0 - cost * 0.4;
        if best.as_ref().map_or(true, |b| score > b.0) { best = Some((score, d0, lens, hits)); }
    }
    let (_, d0, lens, hits) = best.unwrap();
    if hits == 0 { return (0.0, 0); }
    for (p, new) in parts.iter_mut().zip(lens) {
        let delta = new - p.length;
        if delta.abs() < 0.02 { continue; }
        if delta < 0.0 { // shorter: the build-up first (never the play itself)
            let cut = (-delta).min((p.key - 3.0).max(0.0));
            p.start += cut; p.key -= cut; p.length = new;
        } else { // longer: after the play first, then a little build-up
            let add_after = delta.min(p.room_after);
            let add_before = (delta - add_after).min(p.room_before);
            p.room_after -= add_after; p.room_before -= add_before;
            p.start -= add_before; p.key += add_before; p.length += add_after + add_before;
        }
    }
    (d0, hits)
}

// -- what you like --------------------------------------------------------------------------------
/// What you keep, favorite, share, trim, rename, file, rewatch (+) and delete or untick (-), one opinion per
/// clip, in %LOCALAPPDATA%\CLIPCO\taste.json. The per-kind "taste" and the keep model both learn from it.
pub struct Taste { path: PathBuf, data: Mutex<Map<String, Value>>, model: Mutex<Option<KeepModel>>, counts: Mutex<Option<Counts>> }

/// Per kind of play: how much you liked and disliked it (sum of the weights).
type Counts = std::collections::HashMap<String, (f64, f64)>;

fn kinds_of(v: &Value) -> Vec<String> {
    match v { Value::Array(a) => a.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
              Value::String(s) => vec![s.clone()], _ => vec![] }.into_iter().filter(|k| KINDS.contains(&k.as_str())).collect()
}

impl Taste {
    pub fn new(path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
            .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None }).unwrap_or_default();
        Taste { path, data: Mutex::new(data), model: Mutex::new(None), counts: Mutex::new(None) }
    }
    fn save(&self, d: &Map<String, Value>) {
        if let Some(p) = self.path.parent() { let _ = std::fs::create_dir_all(p); }
        let _ = std::fs::write(&self.path, Value::Object(d.clone()).to_string());
    }
    fn examples(&self) -> Vec<Value> { self.data.lock().get("_examples").and_then(Value::as_array).cloned().unwrap_or_default() }

    fn counts(&self) -> Counts {
        if let Some(c) = self.counts.lock().as_ref() { return c.clone(); }
        let mut c = Counts::new();
        for e in self.examples() {
            let (y, w) = (e["y"].as_f64().unwrap_or(0.0) > 0.0, e["w"].as_f64().unwrap_or(1.0).abs());
            for k in kinds_of(&e["s"]["kinds"]) { let s = c.entry(k).or_default(); if y { s.0 += w } else { s.1 += w } }
        }
        *self.counts.lock() = Some(c.clone());
        c
    }
    /// 0.6..1.6: how much more (or less) you like this kind of play than the others. Relative, so deleting a
    /// lot of everything doesn't push every kind down; a kind with no opinions yet stays at 1.
    pub fn factor(&self, kinds: &Value) -> f64 {
        let ks = kinds_of(kinds);
        let c = self.counts();
        if ks.is_empty() || !ks.iter().any(|k| c.contains_key(k)) { return 1.0; }
        let ratio = |k: &str| c.get(k).map_or(1.0, |(p, n)| (p + 3.0) / (n + 3.0));
        // the middle: the geometric mean over the kinds you've rated, plus one neutral "unknown" kind
        let lns: Vec<f64> = c.keys().map(|k| ratio(k).ln()).chain([0.0]).collect();
        let mid = (lns.iter().sum::<f64>() / lns.len() as f64).exp();
        let f = ks.iter().filter(|k| c.contains_key(*k)).map(|k| ratio(k)).fold(f64::MIN, f64::max);
        ((f / mid).sqrt().clamp(0.6, 1.6) * 100.0).round() / 100.0
    }
    pub fn summary(&self) -> Value {
        let mut keys: Vec<String> = self.counts().into_keys().collect();
        keys.sort();
        Value::Object(keys.into_iter().map(|k| { let f = self.factor(&json!(k)); (k, json!(f)) }).collect())
    }
    pub fn reset(&self) {
        let mut d = self.data.lock(); d.clear(); self.save(&d);
        *self.model.lock() = Some(KeepModel::default()); *self.counts.lock() = None;
    }

    /// Your opinion of a clip or a moment. One per clip: a delete or untick replaces anything before it,
    /// while a like only replaces a weaker like (watching a favorite again doesn't water it down).
    /// Returns false when nothing changed.
    pub fn add_example(&self, item: &Value, weight: f64, key: &str) -> bool {
        self.add_examples(&[(item.clone(), weight, key.to_string())]) > 0
    }
    pub fn add_examples(&self, items: &[(Value, f64, String)]) -> usize {
        let mut changed = 0;
        {
            let mut d = self.data.lock();
            let exs = d.entry("_examples").or_insert_with(|| json!([])).as_array_mut().unwrap();
            for (item, weight, key) in items {
                if *weight == 0.0 { continue; }
                let like = *weight > 0.0;
                let old = (!key.is_empty()).then(|| exs.iter().find(|e| e["key"] == key.as_str())).flatten();
                if like && old.map_or(false, |o| o["y"].as_i64().unwrap_or(0) > 0 && o["w"].as_f64().unwrap_or(0.0) >= *weight) { continue; }
                let vis = old.map(|o| o["s"]["vis"].clone()).filter(|v| !v.is_null());
                let mut s = summarize(item);
                if s.get("vis").is_none() { if let Some(v) = vis { s["vis"] = v; } }
                if !key.is_empty() { exs.retain(|e| e["key"] != key.as_str()); }
                exs.push(json!({"y": if like { 1 } else { 0 }, "w": weight.abs(), "s": s, "key": key, "t": crate::capture::now().round()}));
                changed += 1;
            }
            let n = exs.len(); if n > 1000 { exs.drain(..n - 1000); }
            if changed > 0 { let snapshot = d.clone(); self.save(&snapshot); }
        }
        if changed > 0 { self.retrain(); }
        changed
    }
    /// You took a like back (unliked or unfavorited): the clip has no opinion again. A dislike stays.
    pub fn forget_like(&self, key: &str) {
        {
            let mut d = self.data.lock();
            let Some(exs) = d.get_mut("_examples").and_then(Value::as_array_mut) else { return };
            let n = exs.len();
            exs.retain(|e| !(e["key"] == key && e["y"].as_i64().unwrap_or(0) > 0));
            if exs.len() == n { return; }
            let snapshot = d.clone(); self.save(&snapshot);
        }
        self.retrain();
    }
    /// Has this clip had an opinion yet? (any, or one seen by the vision model)
    pub fn has_example(&self, key: &str) -> bool { self.examples().iter().any(|e| e["key"] == key) }
    pub fn has_visual(&self, key: &str) -> bool { self.examples().iter().any(|e| e["key"] == key && current_vis(&e["s"])) }

    fn retrain(&self) {
        let exs = self.examples();
        *self.counts.lock() = None;
        let mut m = KeepModel::default(); m.train(&exs);
        *self.model.lock() = Some(m);
    }
    /// What a rated play looks like (from the vision model), for the keep model.
    pub fn add_visual(&self, key: &str, vis: Value) {
        {
            let mut d = self.data.lock();
            if let Some(exs) = d.get_mut("_examples").and_then(Value::as_array_mut) {
                for e in exs.iter_mut().filter(|e| e["key"] == key) { e["s"]["vis"] = vis.clone(); }
            }
            let snapshot = d.clone(); self.save(&snapshot);
        }
        self.retrain();
    }

    /// 0..1: how likely you are to keep a play like this (None until there are enough examples).
    pub fn keep_chance(&self, item: &Value) -> Option<f64> {
        if self.model.lock().is_none() { self.retrain(); }
        self.model.lock().as_ref().and_then(|m| m.predict(&summarize(item)))
    }
    pub fn model_info(&self) -> Value {
        let exs = self.examples();
        if self.model.lock().is_none() { self.retrain(); }
        let m = self.model.lock();
        json!({"examples": exs.len(), "liked": exs.iter().filter(|e| e["y"].as_i64().unwrap_or(0) > 0).count(),
               "trained": m.as_ref().map_or(false, |m| m.w.is_some()), "accuracy": m.as_ref().map_or(0.0, |m| m.accuracy),
               "baseline": m.as_ref().map_or(0.0, |m| m.baseline),
               "with_vision": exs.iter().filter(|e| current_vis(&e["s"])).count()})
    }
}

/// The few things the keep model learns from, for a clip or a moment.
pub fn summarize(item: &Value) -> Value {
    let kinds = if item["kinds"].is_array() { kinds_of(&item["kinds"]) } else { kinds_of(&item["kind"]) };
    let mut s = json!({"kinds": kinds, "score": item["score"].as_f64().unwrap_or(0.0),
        "tags": item["tags"].as_array().map(|a| a.iter().take(8).map(|t| json!(t.as_str().unwrap_or("").chars().take(40).collect::<String>())).collect::<Vec<_>>()).unwrap_or_default(),
        "length": item["length"].as_f64().or(item["duration"].as_f64()).unwrap_or(0.0),
        "minute": item["game_time"].as_f64().unwrap_or(0.0) / 60.0});
    if !item["vis"].is_null() { s["vis"] = item["vis"].clone(); }
    if item["sig"].is_object() { s["sig"] = item["sig"].clone(); }
    s
}

// k_* (6), score, multikill, shutdown, solo, outplay, steal, ace, length, minute, has_vis, motion, flash, color, looks_liked,
// then the play's signals: has_sig, close call, level gap, gold gap, time since your death, players in it,
// has_mic, mic lift, has_game_audio, game lift, then what CLIP saw: has_clip, busy, flashy, dead screen
const FEATURES: usize = 34;
const VISION_MODEL: &str = "clip-b32";

/// Was this play looked at by the current vision model? (Older fingerprints aren't comparable.)
fn current_vis(s: &Value) -> bool { s["vis"]["model"] == VISION_MODEL }

fn cos(a: &[f64], b: &[f64]) -> f64 {
    let d: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let n = a.iter().map(|x| x * x).sum::<f64>().sqrt() * b.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n == 0.0 { d } else { d / n }
}

fn emb(v: &Value) -> Option<Vec<f64>> {
    if !current_vis(v) { return None; }
    v["vis"]["emb"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect())
}

fn features(s: &Value, centroids: &(Option<Vec<f64>>, Option<Vec<f64>>)) -> Vec<f64> {
    let mut f = vec![0.0; FEATURES];
    for k in s["kinds"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(i) = KINDS.iter().position(|x| *x == k) { f[i] = 1.0; }
    }
    f[6] = s["score"].as_f64().unwrap_or(0.0).max(0.0).ln_1p() / 3.0;
    let tags = [("double", 7, 0.25), ("triple", 7, 0.5), ("quadra", 7, 0.75), ("penta", 7, 1.0), ("shutdown", 8, 1.0),
                ("solo", 9, 1.0), ("outplay", 10, 1.0), ("steal", 11, 1.0), ("ace", 12, 1.0)];
    for t in s["tags"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let low = t.to_lowercase();
        for (word, i, v) in tags { if low.contains(word) { f[i] = f[i].max(v); } }
    }
    f[13] = (s["length"].as_f64().unwrap_or(0.0) / 60.0).min(2.0);
    f[14] = (s["minute"].as_f64().unwrap_or(0.0) / 40.0).min(1.5);
    if let Some(vis) = s.get("vis").filter(|v| v.is_object()) {
        // no motion: the scoreboard or shop covered nearly all of it, so it counts as unseen (not as a dull play)
        if let Some(m) = vis["motion"].as_f64() {
            f[15] = 1.0; f[16] = m; f[17] = vis["flash"].as_f64().unwrap_or(0.0); f[18] = vis["color"].as_f64().unwrap_or(0.0);
        }
        if let Some(e) = emb(s) {
            f[19] = centroids.0.as_ref().map_or(0.0, |p| cos(&e, p)) - centroids.1.as_ref().map_or(0.0, |n| cos(&e, n));
        }
        if current_vis(s) && vis["busy"].is_number() {
            let sc = |k: &str| (vis[k].as_f64().unwrap_or(0.0) / 5.0).clamp(-1.5, 1.5);   // about +-5 is a clear call
            f[30] = 1.0; f[31] = sc("busy"); f[32] = sc("flashy"); f[33] = sc("dead");
        }
    }
    if let Some(sig) = s.get("sig").filter(|v| v.is_object()) {
        let num = |k: &str| sig[k].as_f64();
        f[20] = 1.0;
        f[21] = num("hp_min").map_or(0.0, |h| 1.0 - h.clamp(0.0, 1.0));                // how close you came to dying
        f[22] = num("lvl_diff").map_or(0.0, |d| (d / 3.0).clamp(-1.0, 1.0));            // beat someone stronger
        f[23] = num("gold_diff").map_or(0.0, |d| (d / 3000.0).clamp(-1.0, 1.0));
        f[24] = num("since_death").map_or(1.0, |t| (t / 600.0).min(1.0));                // just back from dying
        f[25] = (num("champs").unwrap_or(0.0) / 10.0).min(1.0);                           // how big the fight was
        if let Some(m) = num("mic") { f[26] = 1.0; f[27] = (m / 20.0).clamp(0.0, 1.5); } // you got loud
        if let Some(g) = num("game") { f[28] = 1.0; f[29] = (g / 20.0).clamp(0.0, 1.5); } // the game got loud
    }
    f
}

/// Logistic regression on your own examples: about 20 numbers, trained in milliseconds. Likes and dislikes
/// count equally in total (you delete far more than you favorite), and the accuracy it reports is on plays
/// it didn't learn from (5-fold cross-validation), next to what always guessing the commoner answer gets.
#[derive(Default)]
pub struct KeepModel { w: Option<Vec<f64>>, centroids: (Option<Vec<f64>>, Option<Vec<f64>>), accuracy: f64, baseline: f64 }

fn centroid(es: &[&Value]) -> Option<Vec<f64>> {
    let embs: Vec<Vec<f64>> = es.iter().filter_map(|e| emb(&e["s"])).collect();
    if embs.is_empty() { return None; }
    let n = embs[0].len();
    Some((0..n).map(|j| embs.iter().map(|e| e.get(j).copied().unwrap_or(0.0)).sum::<f64>() / embs.len() as f64).collect())
}

fn sigmoid(w: &[f64], x: &[f64]) -> f64 { 1.0 / (1.0 + (-w.iter().zip(x).map(|(a, b)| a * b).sum::<f64>().clamp(-30.0, 30.0)).exp()) }

/// Fit on these examples: (weights, centroids).
fn fit(examples: &[&Value]) -> (Vec<f64>, (Option<Vec<f64>>, Option<Vec<f64>>)) {
    let liked = |e: &&Value| e["y"].as_f64().unwrap_or(0.0) > 0.0;
    let pos: Vec<&Value> = examples.iter().copied().filter(liked).collect();
    let neg: Vec<&Value> = examples.iter().copied().filter(|e| !liked(e)).collect();
    let cents = (centroid(&pos), centroid(&neg));
    let x: Vec<Vec<f64>> = examples.iter().map(|e| { let mut f = features(&e["s"], &cents); f.push(1.0); f }).collect();
    let y: Vec<f64> = examples.iter().map(|e| if liked(e) { 1.0 } else { 0.0 }).collect();
    let raw = |e: &Value| e["w"].as_f64().unwrap_or(1.0).abs();
    let (pw, nw) = (pos.iter().map(|e| raw(e)).sum::<f64>().max(1e-9), neg.iter().map(|e| raw(e)).sum::<f64>().max(1e-9));
    let wt: Vec<f64> = examples.iter().map(|e| raw(e) / if liked(e) { pw } else { nw }).collect(); // each side sums to 1
    let mut w = vec![0.0; FEATURES + 1];
    for _ in 0..400 {
        let mut grad = vec![0.0; w.len()];
        for ((xi, yi), wi) in x.iter().zip(&y).zip(&wt) {
            let err = (sigmoid(&w, xi) - yi) * wi;
            for (g, xj) in grad.iter_mut().zip(xi) { *g += err * xj; }
        }
        for (wj, g) in w.iter_mut().zip(&grad) { *wj -= 0.5 * (g / 2.0 + 0.01 * *wj); }
    }
    (w, cents)
}

impl KeepModel {
    fn train(&mut self, examples: &[Value]) -> bool {
        let liked = |e: &Value| e["y"].as_f64().unwrap_or(0.0) > 0.0;
        let pos = examples.iter().filter(|e| liked(e)).count();
        let neg = examples.len() - pos;
        if examples.len() < 20 || pos < 5 || neg < 5 { self.w = None; return false; }
        // accuracy on unseen plays: each fifth is guessed by a model trained on the other four
        let (mut right, mut seen) = (0, 0);
        for fold in 0..5 {
            let train: Vec<&Value> = examples.iter().enumerate().filter(|(i, _)| i % 5 != fold).map(|(_, e)| e).collect();
            let (w, cents) = fit(&train);
            for e in examples.iter().enumerate().filter(|(i, _)| i % 5 == fold).map(|(_, e)| e) {
                let mut f = features(&e["s"], &cents); f.push(1.0);
                if (sigmoid(&w, &f) >= 0.5) == liked(e) { right += 1; }
                seen += 1;
            }
        }
        self.accuracy = (right as f64 / seen.max(1) as f64 * 100.0).round() / 100.0;
        self.baseline = (pos.max(neg) as f64 / examples.len() as f64 * 100.0).round() / 100.0;
        let all: Vec<&Value> = examples.iter().collect();
        let (w, cents) = fit(&all);
        self.w = Some(w); self.centroids = cents;
        true
    }
    fn predict(&self, s: &Value) -> Option<f64> {
        let w = self.w.as_ref()?;
        let mut f = features(s, &self.centroids); f.push(1.0);
        Some(sigmoid(w, &f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn part(len: f64, key: f64, score: f64, at: f64, manual: bool) -> Part {
        Part { path: "x".into(), start: 0.0, length: len, key, score, kind: "kill".into(), kinds: vec![], manual, at,
               room_before: 0.0, room_after: 10.0, info: Map::new() }
    }

    #[test]
    fn tighten_keeps_the_action() {
        let mut curve = vec![-40.0; 300]; // 30 s, a loud stretch from 18 s to 22 s
        for v in curve.iter_mut().take(220).skip(180) { *v = -20.0; }
        let (a, b) = tighten(&curve, 20.0, 30.0);
        assert!(a <= 14.0 && a >= 9.0, "{a}"); // 4 s lead-in, at most half the build-up
        assert!((b - 24.1).abs() < 0.2, "{b}");
    }

    #[test]
    fn length_target_keeps_your_clips_and_the_best() {
        let parts = vec![part(20.0, 10.0, 3.0, 1.0, false), part(20.0, 10.0, 9.0, 2.0, false), part(20.0, 10.0, 0.0, 3.0, true)];
        let out = fit_length(parts, 40.0);
        assert_eq!(out.iter().map(|p| p.at).collect::<Vec<_>>(), vec![2.0, 3.0]);
    }

    #[test]
    fn beat_sync_lands_cuts_on_drops() {
        let mut parts = vec![part(10.0, 6.0, 1.0, 0.0, false), part(10.0, 6.0, 1.0, 1.0, false)];
        let (_, hits) = beat_sync(&mut parts, &[5.0, 14.0, 25.0], 3.0);
        assert!(hits >= 1);
    }

    fn fresh(name: &str) -> Taste {
        let t = Taste::new(std::env::temp_dir().join(format!("clipco-taste-{name}-{}.json", std::process::id())));
        t.reset(); t
    }
    fn rate(t: &Taste, kind: &str, n: usize, w: f64, tag: &str) {
        let items: Vec<(Value, f64, String)> = (0..n).map(|i| (json!({"kind": kind, "score": 3.0, "tags": [tag], "duration": 30.0}), w, format!("{kind}{tag}{w}-{i}"))).collect();
        t.add_examples(&items);
    }

    #[test]
    fn taste_is_relative() {
        let t = fresh("rel");
        rate(&t, "kill", 6, 1.0, "");
        assert_eq!(t.factor(&json!(["kill"])), 1.32); // sqrt(3 / sqrt(3)): liked, against a neutral middle
        rate(&t, "death", 1, -1.0, "");
        assert_eq!(t.factor(&json!("death")), 0.76);
        assert_eq!(t.factor(&json!("kill")), 1.51);
        assert_eq!(t.factor(&json!("nothing")), 1.0);
        assert_eq!(t.factor(&json!("escape")), 1.0); // no opinions on it yet
    }

    #[test]
    fn deleting_everything_still_tells_kinds_apart() {
        // what one real library looked like: 88 deletes, no likes
        let t = fresh("del");
        for (k, n) in [("fight", 43), ("assist", 24), ("kill", 13), ("objective", 6), ("escape", 2)] { rate(&t, k, n, -1.0, ""); }
        let f = |k: &str| t.factor(&json!(k));
        assert!(f("fight") < f("assist") && f("assist") < f("kill") && f("kill") < f("objective") && f("objective") < f("escape"));
        assert!(f("escape") > 1.0 && f("kill") > 0.6, "{} {}", f("escape"), f("kill"));
    }

    #[test]
    fn one_opinion_per_clip() {
        let t = fresh("one");
        let clip = json!({"kind": "kill", "score": 3.0});
        assert!(t.add_example(&clip, 1.0, "a.mp4"));            // favorite
        assert!(!t.add_example(&clip, 0.3, "a.mp4"));           // watching it again doesn't water it down
        assert_eq!(t.counts().get("kill").copied(), Some((1.0, 0.0)));
        assert!(t.add_example(&clip, -1.0, "a.mp4"));           // deleted after all
        assert_eq!(t.counts().get("kill").copied(), Some((0.0, 1.0)));
        assert!(t.has_example("a.mp4") && !t.has_example("b.mp4"));
        // a like taken back: no opinion again (a dislike isn't touched)
        assert!(t.add_example(&clip, 1.0, "b.mp4"));             // liked
        t.forget_like("b.mp4");
        assert!(!t.has_example("b.mp4"));
        t.forget_like("a.mp4");
        assert_eq!(t.counts().get("kill").copied(), Some((0.0, 1.0)));
    }

    #[test]
    fn keep_model_learns_from_few_likes() {
        let t = fresh("km");
        rate(&t, "fight", 60, -1.0, "Teamfight traded 2-2");
        rate(&t, "kill", 8, 1.0, "Outplay on Zed");
        let info = t.model_info();
        assert_eq!(info["trained"], true);
        assert!(info["accuracy"].as_f64().unwrap() > info["baseline"].as_f64().unwrap(), "{info}");
        let like = t.keep_chance(&json!({"kind": "kill", "score": 3.0, "tags": ["Outplay on Ahri"], "duration": 30.0})).unwrap();
        let dislike = t.keep_chance(&json!({"kind": "fight", "score": 3.0, "tags": ["Teamfight traded 1-1"], "duration": 30.0})).unwrap();
        assert!(like > 0.5 && dislike < 0.5, "{like} {dislike}");
    }

    #[test]
    fn keep_model_hears_you_yell() {
        let t = fresh("mic");
        let items: Vec<(Value, f64, String)> = (0..40).map(|i| {
            let loud = i % 4 == 0;
            (json!({"kind": "fight", "score": 4.0, "tags": ["Teamfight won 3-2"], "duration": 30.0,
                    "sig": {"hp_min": 0.5, "champs": 6, "mic": if loud { 22.0 } else { 2.0 }, "game": 12.0}}), if loud { 1.0 } else { -1.0 }, format!("m{i}"))
        }).collect();
        t.add_examples(&items);
        let chance = |mic: f64| t.keep_chance(&json!({"kind": "fight", "score": 4.0, "tags": ["Teamfight won 3-2"], "duration": 30.0,
                                                      "sig": {"hp_min": 0.5, "champs": 6, "mic": mic, "game": 12.0}})).unwrap();
        assert!(chance(25.0) > 0.6 && chance(1.0) < 0.4, "{} {}", chance(25.0), chance(1.0));
        assert!(t.model_info()["accuracy"].as_f64().unwrap() >= 0.9);
    }

    #[test]
    fn scoreboard_and_old_fingerprints_dont_count() {
        let cent = (Some(vec![1.0, 0.0]), Some(vec![0.0, 1.0]));
        let play = |vis: Value| features(&summarize(&json!({"kind": "kill", "score": 3.0, "vis": vis})), &cent);
        // the scoreboard covered nearly all of it: as if unseen, not a dull play
        let covered = play(json!({"model": "clip-b32", "seen": 0.17, "emb": [1.0, 0.0], "color": 0.4, "busy": 3.0, "flashy": 1.0, "dead": 0.2}));
        let unseen = play(Value::Null);
        assert_eq!(covered[15..19], unseen[15..19]);
        assert!(covered[19] > 0.9 && covered[30] == 1.0);
        // MobileNet fingerprints (before 1.21.4) aren't comparable with CLIP's
        let old = play(json!({"emb": [1.0, 0.0], "motion": 0.4, "flash": 0.1, "color": 0.4}));
        assert_eq!((old[15], old[19], old[30]), (1.0, 0.0, 0.0));
        let t = fresh("oldvis");
        t.add_examples(&[(json!({"kind": "kill", "score": 3.0}), 1.0, "k".into())]);
        t.add_visual("k", json!({"emb": [1.0, 0.0], "motion": 0.4}));
        assert!(!t.has_visual("k"), "an old fingerprint is looked at again with CLIP");
        t.add_visual("k", json!({"model": "clip-b32", "emb": [1.0, 0.0], "motion": 0.4}));
        assert!(t.has_visual("k"));
    }
}
