//! The League game's Live Client Data API (https://127.0.0.1:2999, only while you're in a match):
//! the events feed, your health, the players and the game clock.

use serde_json::Value;
use std::time::Duration;

pub struct LiveClient {
    base: String,
    http: reqwest::blocking::Client,
}

/// Compare player names, tolerating Riot ID tags ("Name#EUW" vs "Name").
pub fn same_player(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => {
            a.split('#').next().unwrap_or("").to_lowercase() == b.split('#').next().unwrap_or("").to_lowercase()
        }
        _ => false,
    }
}

pub fn name_key(name: &str) -> String {
    name.split('#').next().unwrap_or("").to_lowercase()
}

impl LiveClient {
    pub fn new() -> Self {
        let base = std::env::var("LOLREC_API_URL").unwrap_or_else(|_| "https://127.0.0.1:2999/liveclientdata".into());
        let http = reqwest::blocking::Client::builder()
            .danger_accept_invalid_certs(true) // the game's own self-signed certificate, localhost only
            .timeout(Duration::from_secs(1))
            .build()
            .unwrap_or_else(|e| {
                eprintln!("live http client: {e}");
                reqwest::blocking::Client::new()
            });
        LiveClient {
            base: base.trim_end_matches('/').into(),
            http,
        }
    }

    fn get(&self, path: &str) -> Option<Value> {
        let r = self.http.get(format!("{}/{}", self.base, path)).send().ok()?;
        if !r.status().is_success() {
            return None;
        } // 404 while the game is still loading
        r.json().ok()
    }

    pub fn events(&self) -> Option<Vec<Value>> {
        let v = self.get("eventdata")?;
        Some(v.get("Events").and_then(Value::as_array).cloned().unwrap_or_default())
    }
    pub fn active_player_name(&self) -> Option<String> {
        self.get("activeplayername")?.as_str().map(String::from)
    }
    pub fn game_mode(&self) -> Option<String> {
        self.get("gamestats")?.get("gameMode")?.as_str().map(String::from)
    }
    pub fn game_time(&self) -> Option<f64> {
        self.get("gamestats")?.get("gameTime")?.as_f64()
    }
    pub fn players(&self) -> Vec<Value> {
        self.get("playerlist")
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }
    /// Your HP as 0..1 (0 = dead).
    pub fn health_ratio(&self) -> Option<f64> {
        let s = self.get("activeplayer")?;
        let s = s.get("championStats")?;
        let (cur, max) = (s.get("currentHealth")?.as_f64()?, s.get("maxHealth")?.as_f64()?);
        (max > 0.0).then(|| (cur / max).max(0.0))
    }
}

/// What the watcher reports: a game appeared (with what already happened), an event, or it ended.
pub enum Feed {
    Connected {
        player: Option<String>,
        backlog: Vec<Value>,
    },
    Event(Value),
    Disconnected,
}

/// Poll forever and report new events. Events from before CLIPCO connected come only as the backlog,
/// so starting mid-game doesn't replay (or clip) old kills.
pub fn watch(client: &LiveClient, mut on: impl FnMut(Feed)) -> ! {
    let (mut in_game, mut last_id) = (false, -1i64);
    loop {
        let Some(events) = client.events() else {
            if in_game {
                in_game = false;
                last_id = -1;
                on(Feed::Disconnected);
            }
            std::thread::sleep(Duration::from_secs(3));
            continue;
        };
        let id = |e: &Value| e.get("EventID").and_then(Value::as_i64).unwrap_or(-1);
        let max_id = events.iter().map(id).max().unwrap_or(-1);
        if !in_game {
            in_game = true;
            last_id = max_id;
            on(Feed::Connected {
                player: client.active_player_name(),
                backlog: events.clone(),
            });
        } else if max_id < last_id {
            last_id = -1; // a new game started without a gap we noticed
        }
        for e in events {
            if id(&e) > last_id {
                last_id = id(&e);
                on(Feed::Event(e));
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}
