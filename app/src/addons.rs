//! Optional helpers CLIPCO downloads once, when you turn them on (voice clipping, the vision model):
//! official files only, each checked against a pinned SHA-256 before anything is unpacked. The same
//! folders as the Python app, so what it downloaded is used as is.

use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Download one of `urls` (the first that works) to `dest`, checking its SHA-256.
pub fn download(urls: &[&str], sha256: &str, dest: &Path, progress: &dyn Fn(f64)) -> Result<(), String> {
    let mut err = String::from("download failed");
    for url in urls {
        match download_one(url, sha256, dest, progress) { Ok(()) => return Ok(()), Err(e) => { eprintln!("download from {url} failed: {e}"); err = e; } }
    }
    Err(err)
}

fn download_one(url: &str, sha256: &str, dest: &Path, progress: &dyn Fn(f64)) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(600)).user_agent("CLIPCO").build().map_err(|e| e.to_string())?;
    let mut r = client.get(url).send().map_err(|e| e.to_string())?;
    if !r.status().is_success() { return Err(format!("HTTP {}", r.status())); }
    let total = r.content_length().unwrap_or(0);
    let tmp = dest.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let (mut h, mut done, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 16]);
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        h.update(&buf[..n]);
        done += n as u64;
        if total > 0 { progress(done as f64 / total as f64); }
    }
    drop(f);
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != sha256 {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("download of {} didn't match its checksum", url.rsplit('/').next().unwrap_or(url)));
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

/// Unpack the members `keep` accepts into `dest` (minus `strip` at the front), refusing paths that leave it.
pub fn extract(zip_path: &Path, dest: &Path, keep: &dyn Fn(&str) -> bool, strip: &str) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        if entry.is_dir() || !keep(&name) { continue; }
        let rel = name.strip_prefix(strip).filter(|_| !strip.is_empty()).unwrap_or(&name);
        let Some(safe) = entry.enclosed_name() else { return Err(format!("unsafe path in archive: {name}")) };
        let rel = if strip.is_empty() { safe } else { PathBuf::from(rel) };
        if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) { return Err(format!("unsafe path in archive: {name}")); }
        let out = dest.join(rel);
        if let Some(p) = out.parent() { std::fs::create_dir_all(p).map_err(|e| e.to_string())?; }
        let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Download progress of one helper: missing | downloading | ready | error.
pub struct Setup { state: Mutex<(String, f64, String)> }

impl Setup {
    pub fn new(ready: bool) -> Self { Setup { state: Mutex::new((if ready { "ready" } else { "missing" }.into(), 0.0, String::new())) } }
    pub fn info(&self) -> Value { let s = self.state.lock(); json!({"status": s.0, "progress": (s.1 * 1000.0).round() / 1000.0, "error": s.2}) }
    pub fn progress(&self, p: f64) { self.state.lock().1 = p; }
    /// Start downloading in the background (once); `then` runs when it's ready.
    pub fn start(self: &std::sync::Arc<Self>, run: impl FnOnce(&Setup) -> Result<(), String> + Send + 'static, then: Option<Box<dyn FnOnce() + Send>>) {
        {
            let mut s = self.state.lock();
            if s.0 == "ready" { drop(s); if let Some(t) = then { t(); } return; }
            if s.0 == "downloading" { return; }
            *s = ("downloading".into(), 0.0, String::new());
        }
        let me = self.clone();
        std::thread::spawn(move || match run(&me) {
            Ok(()) => { *me.state.lock() = ("ready".into(), 1.0, String::new()); if let Some(t) = then { t(); } }
            Err(e) => { eprintln!("setup failed: {e}"); *me.state.lock() = ("error".into(), 0.0, e.chars().take(200).collect()); }
        });
    }
}
