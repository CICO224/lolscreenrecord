//! The people who support CLIPCO on Trakteer, shown in Settings › About. The list is `supporters.json` in
//! the GitHub repo, so a name added there shows up in every copy of CLIPCO without a new release. CLIPCO
//! reads it from GitHub at most every 6 hours and keeps the last copy; the copy built into the app is the
//! fallback when it can't. Names are plain text only.

use serde_json::{json, Value};
use std::time::Duration;

use crate::settings::data_dir;

pub const DONATE_URL: &str = "https://trakteer.id/richson_limec";
const LIST_URL: &str =
    "https://raw.githubusercontent.com/CICO224/lolscreenrecord/feature/lol-recorder-app/supporters.json";
const BUILT_IN: &str = include_str!("../../supporters.json");
const MAX_NAMES: usize = 1000;
const MAX_LEN: usize = 40;

/// Just the names, cleaned: text only, no control characters, at most 40 characters, no duplicates.
pub fn parse(text: &str) -> Option<Vec<String>> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let mut out: Vec<String> = vec![];
    for n in v.get("supporters")?.as_array()? {
        let name = match n {
            Value::String(s) => s.as_str(),
            Value::Object(o) => o.get("name").and_then(Value::as_str).unwrap_or(""),
            _ => "",
        };
        let clean: String = name
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let clean: String = clean.chars().take(MAX_LEN).collect();
        if !clean.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&clean)) {
            out.push(clean);
        }
        if out.len() >= MAX_NAMES {
            break;
        }
    }
    Some(out)
}

fn cache() -> std::path::PathBuf {
    data_dir().join("supporters.json")
}

/// The list to show: the copy from GitHub (refreshed if it's over 6 hours old), else the built-in one.
pub fn list() -> Value {
    let fresh = std::fs::metadata(cache())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map_or(false, |age| age < Duration::from_secs(6 * 3600));
    if !fresh {
        let got = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("CLIPCO")
            .build()
            .ok()
            .and_then(|c| c.get(LIST_URL).send().ok())
            .filter(|r| r.status().is_success())
            .and_then(|r| r.text().ok())
            .filter(|t| t.len() < 200_000 && parse(t).is_some());
        if let Some(t) = got {
            let _ = std::fs::write(cache(), t);
        }
    }
    let names = std::fs::read_to_string(cache())
        .ok()
        .and_then(|t| parse(&t))
        .or_else(|| parse(BUILT_IN))
        .unwrap_or_default();
    json!({"supporters": names, "url": DONATE_URL})
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_plain_and_bounded() {
        let names = super::parse(
            r#"{"supporters": ["Ana", {"name": "  Budi   Santoso "}, "ana", 5, null, "<b>x</b>\u0007",
            "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz", ""]}"#,
        )
        .unwrap();
        assert_eq!(
            names,
            vec![
                "Ana",
                "Budi Santoso",
                "<b>x</b>",
                "abcdefghijklmnopqrstuvwxyzabcdefghijklmn"
            ]
        );
        assert!(super::parse("not json").is_none());
        assert!(super::parse(super::BUILT_IN).is_some()); // the file in the repo is valid
    }
}
