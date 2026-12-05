//! Read-only access to the League client on this PC (its local "LCU" API) and the region: which queue a
//! game was (Ranked Solo/Duo, ARAM...), your rank, the match history (to label recorded games and give
//! older ones Review's events) and op.gg links. Nothing is sent anywhere else.

use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::time::Duration;

pub fn queue_info(id: i64) -> Value {
    let (label, group) = match id {
        420 => ("Ranked Solo/Duo", "solo"),
        440 => ("Ranked Flex", "flex"),
        400 => ("Normal Draft", "normal"),
        430 => ("Normal Blind", "normal"),
        490 => ("Quickplay", "normal"),
        480 => ("Swiftplay", "normal"),
        450 | 100 => ("ARAM", "aram"),
        720 => ("ARAM Clash", "aram"),
        1700 | 1710 => ("Arena", "arena"),
        700 => ("Clash", "other"),
        900 => ("ARURF", "other"),
        1900 => ("URF", "other"),
        1020 => ("One for All", "other"),
        2400 => ("ARAM Mayhem", "aram"),
        0 | 3100 => ("Custom", "other"),
        830 | 840 | 850 | 870 | 880 | 890 => ("Co-op vs AI", "other"),
        _ => return json!({"queue": id, "queue_name": null, "queue_group": "other"}),
    };
    json!({"queue": id, "queue_name": label, "queue_group": group})
}

/// Which "Game modes to record" switch (Settings › Recording) a game falls under, from its queue (the
/// League client) or, when the client didn't answer, the game's own mode name. Unknown → None (recorded).
pub fn record_group(queue: Option<i64>, game_mode: Option<&str>) -> Option<&'static str> {
    let mode = game_mode.unwrap_or("").to_ascii_uppercase();
    if mode == "PRACTICETOOL" || mode == "TUTORIAL" {
        return Some("custom");
    }
    if let Some(id) = queue.filter(|&q| q >= 0) {
        return Some(match id {
            420 => "solo",
            440 => "flex",
            400 | 430 | 490 | 480 => "normal",
            450 | 100 | 720 | 2400 => "aram",
            1700 | 1710 => "arena",
            0 | 3100 | 830 | 840 | 850 | 870 | 880 | 890 => "custom",
            _ => "other",
        });
    }
    Some(match mode.as_str() {
        "ARAM" => "aram",
        "CHERRY" => "arena",
        "" | "CLASSIC" => return None, // unknown, or Summoner's Rift: ranked, normal or custom can't be told apart
        _ => "other",
    })
}

pub const RECORD_GROUPS: [(&str, &str); 7] = [
    ("solo", "Ranked Solo/Duo"),
    ("flex", "Ranked Flex"),
    ("normal", "Normal games"),
    ("aram", "ARAM"),
    ("arena", "Arena"),
    ("custom", "Custom games, Practice Tool and Co-op vs AI"),
    ("other", "Other modes"),
];

pub fn league_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![];
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    if let Some(v) = std::fs::read_to_string(PathBuf::from(pd).join(r"Riot Games\RiotClientInstalls.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    {
        if let Some(m) = v["associated_client"].as_object() {
            dirs.extend(
                m.keys()
                    .filter(|p| p.to_lowercase().contains("league"))
                    .map(PathBuf::from),
            );
        }
    }
    dirs.extend(
        ["C:\\", "D:\\", "E:\\"]
            .iter()
            .map(|d| PathBuf::from(d).join(r"Riot Games\League of Legends")),
    );
    dirs
}

/// op.gg region slug for this PC's League account (from the client's config).
pub fn detect_region() -> Option<String> {
    let re = regex::Regex::new(r#"(?m)^\s*region:\s*"?([A-Za-z0-9]+)"?"#).ok()?;
    for d in league_dirs() {
        let Ok(text) = std::fs::read_to_string(d.join(r"Config\LeagueClientSettings.yaml")) else {
            continue;
        };
        if let Some(c) = re.captures(&text) {
            let slug = match c[1].to_uppercase().as_str() {
                "NA1" | "NA" => "na",
                "EUW1" | "EUW" => "euw",
                "EUN1" | "EUNE" => "eune",
                "KR" => "kr",
                "JP1" | "JP" => "jp",
                "BR1" | "BR" => "br",
                "LA1" | "LAN" => "lan",
                "LA2" | "LAS" => "las",
                "OC1" | "OCE" => "oce",
                "TR1" | "TR" => "tr",
                "RU" => "ru",
                "PH2" => "ph",
                "SG2" => "sg",
                "TH2" => "th",
                "TW2" => "tw",
                "VN2" => "vn",
                "ME1" => "me",
                _ => continue,
            };
            return Some(slug.into());
        }
    }
    None
}

pub fn opgg_url(region: &str, name: &str, tag: &str) -> Option<String> {
    if !crate::core::REGIONS.iter().any(|(k, _)| *k == region) || name.is_empty() || tag.is_empty() {
        return None;
    }
    let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string();
    Some(format!(
        "https://op.gg/lol/summoners/{region}/{}-{}",
        enc(name),
        enc(tag)
    ))
}

fn credentials() -> Option<(u16, String)> {
    league_dirs().into_iter().find_map(|d| {
        let s = std::fs::read_to_string(d.join("lockfile")).ok()?;
        let parts: Vec<&str> = s.trim().split(':').collect();
        Some((parts.get(2)?.parse().ok()?, parts.get(3)?.to_string()))
    })
}

fn get(path: &str, secs: u64) -> Option<Value> {
    let (port, password) = credentials()?;
    let client = reqwest::blocking::Client::builder()
        .danger_accept_invalid_certs(true) // the client's own self-signed certificate, on 127.0.0.1 only
        .timeout(Duration::from_secs(secs))
        .build()
        .ok()?;
    let r = client
        .get(format!("https://127.0.0.1:{port}{path}"))
        .basic_auth("riot", Some(password))
        .send()
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.json().ok()
}

/// The queue of the game being played.
pub fn current_queue() -> Option<Value> {
    let id = get("/lol-gameflow/v1/session", 3)?["gameData"]["queue"]["id"].as_i64()?;
    Some(queue_info(id))
}

/// This account's rank in a ranked queue right now: {"tier": "Gold", "division": "II", "lp": 45}.
pub fn current_rank(group: &str) -> Option<Value> {
    if group != "solo" && group != "flex" {
        return None;
    }
    let stats = get("/lol-ranked/v1/current-ranked-stats", 3)?;
    parse_rank(&stats, group)
}

fn parse_rank(stats: &Value, group: &str) -> Option<Value> {
    let q = match group {
        "solo" => "RANKED_SOLO_5x5",
        "flex" => "RANKED_FLEX_SR",
        _ => return None,
    };
    let r = &stats["queueMap"][q];
    let tier = r["tier"].as_str().unwrap_or("").trim().to_uppercase();
    if tier.is_empty() || tier == "NONE" || tier == "UNRANKED" {
        return None;
    }
    let div = r["division"].as_str().unwrap_or("").trim().to_uppercase();
    let lower = tier.to_lowercase();
    let mut chars = lower.chars();
    let first = chars.next()?;
    let t = format!("{}{}", first.to_uppercase(), chars.as_str());
    Some(
        json!({"tier": t, "division": if div == "NA" || div == "NONE" { "".into() } else { div }, "lp": r["leaguePoints"].as_i64().unwrap_or(0)}),
    )
}

/// "GOLD II  ·  45 LP" (apex tiers have no division).
pub fn rank_text(rank: Option<&Value>) -> String {
    let Some(r) = rank.filter(|r| r["tier"].as_str().is_some_and(|t| !t.is_empty())) else {
        return String::new();
    };
    let tier = [
        r["tier"].as_str().unwrap_or("").to_uppercase(),
        r["division"].as_str().unwrap_or("").to_string(),
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    format!("{tier}  ·  {} LP", r["lp"].as_i64().unwrap_or(0))
}

/// This account's recent games: start time (s), id, queue, mode.
pub fn recent_games() -> Vec<Value> {
    let Some(h) = get(
        "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=49",
        3,
    ) else {
        return vec![];
    };
    h["games"]["games"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let mut v = queue_info(g["queueId"].as_i64()?);
            v["start"] = json!(g["gameCreation"].as_f64()? / 1000.0);
            v["id"] = g["gameId"].clone();
            v["mode"] = g["gameMode"].clone();
            Some(v)
        })
        .collect()
}

/// {game key: fields to add} for recorded games found in the client's history (closest start, 15 min).
pub fn match_history(games: &[Value], history: &[Value]) -> Vec<(String, Map<String, Value>)> {
    let mut out = vec![];
    for g in games {
        let known = !g["queue"].is_null() && !g["game_id"].is_null();
        if known || !g["edit_of"].is_null() {
            continue;
        }
        let Some(started) = g["started"].as_f64() else { continue };
        let Some(best) = history.iter().min_by(|a, b| {
            (a["start"].as_f64().unwrap_or(0.0) - started)
                .abs()
                .total_cmp(&(b["start"].as_f64().unwrap_or(0.0) - started).abs())
        }) else {
            continue;
        };
        if (best["start"].as_f64().unwrap_or(0.0) - started).abs() > 900.0 {
            continue;
        }
        let mut info = Map::new();
        if g["queue"].is_null() {
            for k in ["queue", "queue_name", "queue_group"] {
                if !best[k].is_null() {
                    info.insert(k.into(), best[k].clone());
                }
            }
        }
        if g["game_id"].is_null() && !best["id"].is_null() {
            info.insert("game_id".into(), best["id"].clone());
        }
        if g["mode"].is_null() && !best["mode"].is_null() {
            info.insert("mode".into(), best["mode"].clone());
        }
        if !info.is_empty() {
            out.push((g["key"].as_str().unwrap_or("").to_string(), info));
        }
    }
    out
}

/// A finished game's kills and objectives from the client's match history, in the same shape as the
/// events CLIPCO logs during a game.
pub fn game_timeline(game_id: i64, champion_name: impl Fn(&str) -> Option<String>, me: Option<&str>) -> Option<Value> {
    let info = get(&format!("/lol-match-history/v1/games/{game_id}"), 3)?;
    let tl = get(&format!("/lol-match-history/v1/game-timelines/{game_id}"), 8)?;
    parse_timeline(&info, &tl, champion_name, me)
}

fn parse_timeline(
    info: &Value,
    tl: &Value,
    champion_name: impl Fn(&str) -> Option<String>,
    me: Option<&str>,
) -> Option<Value> {
    if tl["frames"].as_array().is_none_or(|f| f.is_empty()) {
        return None;
    }
    let team_of = |t: i64| match t {
        100 => Some("ORDER"),
        200 => Some("CHAOS"),
        _ => None,
    };
    let other = |t: Option<&str>| t.map(|t| if t == "ORDER" { "CHAOS" } else { "ORDER" });
    let mut names = std::collections::HashMap::new();
    for i in info["participantIdentities"].as_array().into_iter().flatten() {
        let p = &i["player"];
        names.insert(
            i["participantId"].as_i64().unwrap_or(0),
            p["gameName"]
                .as_str()
                .or(p["summonerName"].as_str())
                .unwrap_or("")
                .to_string(),
        );
    }
    let (mut champs, mut teams, mut mine) = (std::collections::HashMap::new(), std::collections::HashMap::new(), None);
    for p in info["participants"].as_array().into_iter().flatten() {
        let pid = p["participantId"].as_i64().unwrap_or(0);
        champs.insert(
            pid,
            champion_name(&p["championId"].to_string()).unwrap_or_else(|| "?".into()),
        );
        teams.insert(pid, team_of(p["teamId"].as_i64().unwrap_or(0)));
        if let Some(me) = me {
            if names
                .get(&pid)
                .is_some_and(|n| n.to_lowercase() == me.split('#').next().unwrap_or(me).to_lowercase())
            {
                mine = Some(pid);
            }
        }
    }
    let champ = |id: Option<i64>| id.and_then(|i| champs.get(&i).cloned());
    let team = |id: Option<i64>| id.and_then(|i| teams.get(&i).copied().flatten());
    let mut events = vec![];
    for frame in tl["frames"].as_array().into_iter().flatten() {
        for ev in frame["events"].as_array().into_iter().flatten() {
            let t = (ev["timestamp"].as_f64().unwrap_or(0.0) / 100.0).round() / 10.0;
            let killer = ev["killerId"].as_i64();
            let e = match ev["type"].as_str().unwrap_or("") {
                "CHAMPION_KILL" => {
                    let victim = ev["victimId"].as_i64();
                    let assists: Vec<i64> = ev["assistingParticipantIds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_i64)
                        .collect();
                    let mut e = json!({"t": t, "type": "kill", "team": team(killer).or(other(team(victim))),
                        "killer": champ(killer).unwrap_or_else(|| if killer.unwrap_or(0) == 0 { "Minion".into() } else { "?".into() }),
                        "victim": champ(victim).unwrap_or_else(|| "?".into()), "vteam": team(victim)});
                    if !assists.is_empty() {
                        e["assists"] = json!(assists
                            .iter()
                            .map(|a| champ(Some(*a)).unwrap_or_else(|| "?".into()))
                            .collect::<Vec<_>>());
                    }
                    if let Some(m) = mine {
                        e["me"] = if killer == Some(m) {
                            json!("kill")
                        } else if victim == Some(m) {
                            json!("death")
                        } else if assists.contains(&m) {
                            json!("assist")
                        } else {
                            Value::Null
                        };
                    }
                    e
                }
                "ELITE_MONSTER_KILL" => {
                    let typ = match ev["monsterType"].as_str().unwrap_or("") {
                        "DRAGON" => "dragon",
                        "BARON_NASHOR" => "baron",
                        "RIFTHERALD" => "herald",
                        "HORDE" => "grubs",
                        "ATAKHAN" => "atakhan",
                        _ => continue,
                    };
                    let mut e = json!({"t": t, "type": typ, "team": ev["killerTeamId"].as_i64().and_then(team_of).or(team(killer)), "killer": champ(killer).unwrap_or_else(|| "?".into())});
                    if let Some(sub) = ev["monsterSubType"].as_str().filter(|s| !s.is_empty()) {
                        let s = sub.replace("_DRAGON", "").to_lowercase();
                        e["sub"] = json!(s
                            .split('_')
                            .map(|w| {
                                let mut c = w.chars();
                                c.next()
                                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join("_"));
                    }
                    if mine.is_some() && killer == mine {
                        e["me"] = json!("kill");
                    }
                    e
                }
                "BUILDING_KILL" => {
                    let typ = if ev["buildingType"].as_str().unwrap_or("").contains("INHIBITOR") {
                        "inhib"
                    } else {
                        "tower"
                    };
                    let mut e = json!({"t": t, "type": typ, "team": other(team_of(ev["teamId"].as_i64().unwrap_or(0))).or(team(killer))});
                    if let Some(c) = champ(killer) {
                        e["killer"] = json!(c);
                    }
                    e
                }
                _ => continue,
            };
            events.push(e);
        }
    }
    Some(json!({"events": events, "me_team": mine.and_then(|m| teams.get(&m).copied().flatten())}))
}

#[cfg(test)]
mod tests {
    #[test]
    fn game_mode_switches() {
        use super::record_group as g;
        assert_eq!(g(Some(420), Some("CLASSIC")), Some("solo"));
        assert_eq!(g(Some(440), None), Some("flex"));
        assert_eq!(g(Some(490), Some("CLASSIC")), Some("normal"));
        assert_eq!(g(Some(450), Some("ARAM")), Some("aram"));
        assert_eq!(g(Some(1700), Some("CHERRY")), Some("arena"));
        assert_eq!(g(Some(0), Some("CLASSIC")), Some("custom"));
        assert_eq!(g(Some(-1), Some("PRACTICETOOL")), Some("custom"));
        assert_eq!(g(Some(1900), Some("URF")), Some("other"));
        // without the League client: only modes the game itself names
        assert_eq!(g(None, Some("ARAM")), Some("aram"));
        assert_eq!(g(None, Some("CLASSIC")), None);
        assert_eq!(g(None, None), None);
    }

    #[test]
    fn ranks_and_queues() {
        assert_eq!(
            super::rank_text(Some(&serde_json::json!({"tier": "Gold", "division": "II", "lp": 45}))),
            "GOLD II  ·  45 LP"
        );
        assert_eq!(
            super::rank_text(Some(&serde_json::json!({"tier": "Master", "division": "", "lp": 120}))),
            "MASTER  ·  120 LP"
        );
        assert_eq!(super::rank_text(None), "");
        assert_eq!(super::queue_info(420)["queue_name"], "Ranked Solo/Duo");
    }

    #[test]
    fn parse_rank_reads_tier_division_and_lp() {
        use super::{parse_rank, rank_text};
        use serde_json::json;
        let stats = |entry: serde_json::Value| json!({"queueMap": {"RANKED_SOLO_5x5": entry}});
        let r = parse_rank(
            &stats(json!({"tier": "GOLD", "division": "II", "leaguePoints": 45})),
            "solo",
        )
        .unwrap();
        assert_eq!(r, json!({"tier": "Gold", "division": "II", "lp": 45}));
        assert_eq!(rank_text(Some(&r)), "GOLD II  ·  45 LP");

        let apex = parse_rank(
            &stats(json!({"tier": "MASTER", "division": "NA", "leaguePoints": 120})),
            "solo",
        )
        .unwrap();
        assert_eq!(rank_text(Some(&apex)), "MASTER  ·  120 LP");

        assert!(parse_rank(&stats(json!({"tier": "NONE", "division": "NA"})), "solo").is_none());
        assert!(parse_rank(&stats(json!({"tier": "GOLD", "division": "I"})), "flex").is_none());
        assert!(parse_rank(&stats(json!({"tier": "GOLD"})), "aram").is_none());
    }

    #[test]
    fn opgg_urls_encode_and_validate() {
        use super::opgg_url;
        assert_eq!(
            opgg_url("sg", "Some Player", "TAG1").as_deref(),
            Some("https://op.gg/lol/summoners/sg/Some%20Player-TAG1")
        );
        assert_eq!(
            opgg_url("euw", "a/b?c", "#1").as_deref(),
            Some("https://op.gg/lol/summoners/euw/a%2Fb%3Fc-%231")
        );
        assert!(opgg_url("javascript:", "a", "b").is_none());
    }

    #[test]
    fn converts_match_history_timeline() {
        use serde_json::json;
        let info = json!({
            "participantIdentities": [
                {"participantId": 1, "player": {"gameName": "Me"}},
                {"participantId": 6, "player": {"gameName": "Foe"}}
            ],
            "participants": [
                {"participantId": 1, "teamId": 100, "championId": 103},
                {"participantId": 6, "teamId": 200, "championId": 238}
            ]
        });
        let tl = json!({"frames": [
            {"events": [
                {"type": "CHAMPION_KILL", "timestamp": 61000, "killerId": 1, "victimId": 6, "assistingParticipantIds": []},
                {"type": "CHAMPION_KILL", "timestamp": 70000, "killerId": 6, "victimId": 1, "assistingParticipantIds": []},
                {"type": "ITEM_PURCHASED", "timestamp": 1000}
            ]},
            {"events": [
                {"type": "ELITE_MONSTER_KILL", "timestamp": 600000, "killerId": 6, "killerTeamId": 200, "monsterType": "DRAGON", "monsterSubType": "FIRE_DRAGON"},
                {"type": "BUILDING_KILL", "timestamp": 700000, "killerId": 1, "teamId": 200, "buildingType": "TOWER_BUILDING"},
                {"type": "BUILDING_KILL", "timestamp": 900000, "killerId": 0, "teamId": 100, "buildingType": "INHIBITOR_BUILDING"}
            ]}
        ]});
        let champ = |k: &str| match k {
            "103" => Some("Ahri".into()),
            "238" => Some("Zed".into()),
            _ => None,
        };
        let r = super::parse_timeline(&info, &tl, champ, Some("Me#EUW")).unwrap();
        assert_eq!(r["me_team"], "ORDER");
        let ev = r["events"].as_array().unwrap();
        let summary: Vec<_> = ev
            .iter()
            .map(|x| {
                (
                    x["type"].as_str().unwrap(),
                    x["t"].as_f64().unwrap(),
                    x["team"].as_str(),
                    x["me"].as_str(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("kill", 61.0, Some("ORDER"), Some("kill")),
                ("kill", 70.0, Some("CHAOS"), Some("death")),
                ("dragon", 600.0, Some("CHAOS"), None),
                ("tower", 700.0, Some("ORDER"), None),
                ("inhib", 900.0, Some("CHAOS"), None),
            ]
        );
        assert_eq!(ev[2]["sub"], "Fire");
    }

    #[test]
    fn history_gives_the_game_id() {
        use serde_json::json;
        let games = vec![json!({"key": "k", "started": 1000.0, "queue": 420})];
        let history = vec![json!({"start": 990.0, "id": 77, "queue": 420})];
        let found = super::match_history(&games, &history);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "k");
        assert_eq!(found[0].1.get("game_id"), Some(&json!(77)));
    }

    #[test]
    fn parse_rank_handles_non_ascii_tier() {
        use serde_json::json;
        let stats =
            json!({"queueMap": {"RANKED_SOLO_5x5": {"tier": "émeraude", "division": "II", "leaguePoints": 50}}});
        let r = super::parse_rank(&stats, "solo").unwrap();
        assert_eq!(r["tier"], json!("Émeraude"));
        assert_eq!(r["division"], json!("II"));
        assert_eq!(r["lp"], json!(50));
    }
}
