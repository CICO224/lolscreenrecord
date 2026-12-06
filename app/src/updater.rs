//! Automatic updates from GitHub Releases, as in the Python app: the newest release on your channel
//! (Beta includes pre-releases) with a CLIPCO-Setup-<version>.exe, downloaded only from GitHub, checked
//! against GitHub's published SHA-256, then run silently; it restarts CLIPCO afterwards.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use crate::settings::VERSION;

pub fn feed_url(channel: &str) -> String {
    if let Ok(o) = std::env::var("CLIPCO_UPDATE_URL") { return o; }
    let base = format!("https://api.github.com/repos/{}/releases", crate::UPDATE_REPO);
    if channel == "beta" { format!("{base}?per_page=15") } else { format!("{base}/latest") }
}

/// Comparable version: 1.20.0-beta.2 < 1.20.0-beta.3 < 1.20.0 < 1.20.1.
pub fn ver(v: &str) -> (u64, u64, u64, u8, u64) {
    let re = regex::Regex::new(r"^v?(\d+)\.(\d+)\.(\d+)(?:-beta\.?(\d+))?$").unwrap();
    match re.captures(v.trim()) {
        Some(c) => (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0), c[3].parse().unwrap_or(0),
                    if c.get(4).is_some() { 0 } else { 1 }, c.get(4).map_or(0, |b| b.as_str().parse().unwrap_or(0))),
        None => (0, 0, 0, 1, 0),
    }
}

pub fn is_beta(v: &str) -> bool { v.contains("-beta") }

/// {version, url, notes, beta, sha256} if a newer version is published on this channel.
pub fn check(channel: &str) -> Result<Option<Value>, String> {
    let r = reqwest::blocking::Client::builder().timeout(Duration::from_secs(10)).user_agent("CLIPCO").build().map_err(|e| e.to_string())?
        .get(feed_url(channel)).header("Accept", "application/vnd.github+json").send().map_err(|e| e.to_string())?;
    let data: Value = r.json().map_err(|e| e.to_string())?;
    let mut rels: Vec<Value> = match data { Value::Array(a) => a, v => vec![v] }.into_iter()
        .filter(|x| x.is_object() && x["draft"] != true && (channel == "beta" || x["prerelease"] != true)).collect();
    rels.sort_by(|a, b| ver(b["tag_name"].as_str().unwrap_or("")).cmp(&ver(a["tag_name"].as_str().unwrap_or(""))));
    let names = regex::Regex::new(r"^(CLIPCO|Cicora)-Setup-[\d.]+(-beta\.\d+)?\.exe$").unwrap();
    for rel in rels {
        let latest = rel["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
        if latest.is_empty() || ver(&latest) <= ver(VERSION) { return Ok(None); }
        let Some(asset) = rel["assets"].as_array().into_iter().flatten().find(|a| names.is_match(a["name"].as_str().unwrap_or(""))) else { continue }; // still building
        let digest = asset["digest"].as_str().unwrap_or("");
        return Ok(Some(json!({"version": latest, "url": asset["browser_download_url"], "beta": is_beta(&latest),
            "sha256": digest.strip_prefix("sha256:").map(|d| d.to_lowercase()), "notes": rel["body"].as_str().unwrap_or("").chars().take(600).collect::<String>()})));
    }
    Ok(None)
}

fn trusted(url: &reqwest::Url) -> bool {
    url.scheme() == "https" && matches!(url.host_str(), Some("github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"))
}

/// Download the installer and start it (the caller then quits). `progress(done, total)` as it goes.
pub fn download_and_launch(info: &Value, folder: &Path, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), String> {
    let url = reqwest::Url::parse(info["url"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
    let any_host = std::env::var("CLIPCO_UPDATE_URL").is_ok();
    if !trusted(&url) && !any_host { return Err(format!("refusing to download an update from {url}")); }
    let want = info["sha256"].as_str().map(|s| s.to_ascii_lowercase());
    let valid_sha = want.as_deref().map_or(false, |s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    if !valid_sha && !any_host { return Err("update is missing a valid SHA-256 checksum".into()); }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let target = folder.join(format!("CLIPCO-Setup-{}.exe", info["version"].as_str().unwrap_or("new")));
    let mut r = reqwest::blocking::Client::builder().timeout(Duration::from_secs(600)).user_agent("CLIPCO").build().map_err(|e| e.to_string())?
        .get(url).send().map_err(|e| e.to_string())?;
    if !trusted(r.url()) && !any_host { return Err(format!("update redirected to an untrusted host: {}", r.url())); }
    let total = r.content_length();
    let mut f = std::fs::File::create(&target).map_err(|e| e.to_string())?;
    let (mut h, mut done, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 18]);
    progress(0, total);
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        h.update(&buf[..n]); done += n as u64; progress(done, total);
    }
    drop(f);
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if let Some(want) = want {
        if got != want { let _ = std::fs::remove_file(&target); return Err("the downloaded update doesn't match its published checksum".into()); }
    }
    use std::os::windows::process::CommandExt;
    std::process::Command::new(&target).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"])
        .creation_flags(0x0000_0008 /* DETACHED_PROCESS */).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_order_like_the_python_app() {
        use super::ver;
        assert!(ver("1.20.0-beta.2") < ver("1.20.0-beta.3"));
        assert!(ver("1.20.0-beta.10") > ver("1.20.0-beta.9"));
        assert!(ver("1.20.0-beta.9") < ver("1.20.0"));
        assert!(ver("v1.20.0") < ver("1.20.1"));
        assert_eq!(ver("1.2.3junk"), (0, 0, 0, 1, 0));
    }
}
