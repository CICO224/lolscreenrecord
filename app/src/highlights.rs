//! Highlight detection, ported rule for rule from the Python app.
//! The Detector turns game events (and your health) into scored Moments; the Collector groups
//! moments close together into one window (a whole teamfight) and hands it on when it's done.
//!
//! Scoring: your kill 3 (+1 solo, +3 shutdown, +3 outplay at low HP), multikill +3/+6/+10/+15,
//! objective you took 4 (+2 Baron), steal +6, teamfight you were in +2, your team's ace +4,
//! close escape 3, victory 3.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use crate::live::{name_key, same_player};

pub fn threshold(level: &str) -> f64 {
    match level {
        "best" => 6.0,
        "everything" => 0.5,
        _ => 3.0,
    }
}

#[derive(Clone, Debug)]
pub struct Moment {
    pub at: f64,
    pub score: f64,
    pub tags: Vec<(i32, String, &'static str)>, // (priority, text, kind)
    pub involved: bool,                         // you took part: may open a window
    pub force: bool,                            // kept regardless of score (assists/deaths switches)
    pub side: Option<&'static str>,             // "ours" / "theirs" for champion kills
    pub champ_kill: bool,
    pub used: bool,
    pub mine: bool, // a kill you got, assisted or died in
}

impl Moment {
    fn new(at: f64, score: f64, tags: Vec<(i32, String, &'static str)>) -> Self {
        Moment {
            at,
            score,
            tags,
            involved: true,
            force: false,
            side: None,
            champ_kill: false,
            used: false,
            mine: false,
        }
    }
}

/// The plays switches the Detector reads (clip_kills, clip_fights, ...).
pub type Opts = HashMap<String, bool>;

pub struct Detector {
    me: Option<String>,
    opt: Opts,
    players: HashMap<String, (String, String)>, // name -> (champion, team)
    pub my_team: Option<String>,
    streak: HashMap<String, i64>,
    hp: VecDeque<(f64, f64)>,
    burst_at: Option<f64>,
    last_escape: f64,
}

impl Detector {
    pub fn new(me: Option<String>, players: &[Value], opt: Opts) -> Self {
        let mut map = HashMap::new();
        for p in players {
            let info = (
                p["championName"].as_str().unwrap_or("?").to_string(),
                p["team"].as_str().unwrap_or("").to_string(),
            );
            for k in ["riotId", "riotIdGameName", "summonerName"] {
                if let Some(n) = p[k].as_str().filter(|n| !n.is_empty()) {
                    map.insert(name_key(n), info.clone());
                }
            }
        }
        let my_team = me.as_deref().and_then(|m| map.get(&name_key(m))).map(|i| i.1.clone());
        Detector {
            me,
            opt,
            players: map,
            my_team,
            streak: HashMap::new(),
            hp: VecDeque::new(),
            burst_at: None,
            last_escape: 0.0,
        }
    }

    fn on(&self, k: &str) -> bool {
        self.opt.get(k).copied().unwrap_or(false)
    }
    fn info(&self, name: Option<&str>) -> Option<&(String, String)> {
        self.players.get(&name_key(name?))
    }
    pub fn champ(&self, name: Option<&str>) -> String {
        if let Some(i) = self.info(name) {
            return i.0.clone();
        }
        match name {
            None | Some("") => "?".into(),
            Some(n) if n.contains("Turret") => "Turret".into(),
            Some(n) if n.starts_with("Minion") => "Minion".into(),
            Some(n) => n.split('#').next().unwrap_or(n).into(),
        }
    }
    fn team(&self, name: Option<&str>) -> Option<String> {
        self.info(name).map(|i| i.1.clone())
    }
    fn is_me(&self, name: Option<&str>) -> bool {
        same_player(name, self.me.as_deref())
    }
    fn low_hp_recently(&self, now: f64) -> bool {
        self.hp.iter().any(|(t, r)| now - t <= 3.0 && *r > 0.0 && *r < 0.25)
    }

    /// Replay events from before CLIPCO connected, to know the current kill streaks.
    pub fn prime(&mut self, backlog: &[Value]) {
        for ev in backlog {
            if ev["EventName"] == "ChampionKill" {
                self.count_kill(ev["KillerName"].as_str(), ev["VictimName"].as_str());
            }
        }
    }

    fn count_kill(&mut self, killer: Option<&str>, victim: Option<&str>) -> i64 {
        let vk = name_key(victim.unwrap_or(""));
        let was = self.streak.insert(vk, 0).unwrap_or(0);
        if self.info(killer).is_some() {
            *self.streak.entry(name_key(killer.unwrap_or(""))).or_insert(0) += 1;
        }
        was
    }

    pub fn on_event(&mut self, ev: &Value, now: f64) -> Option<Moment> {
        let name = ev["EventName"].as_str().unwrap_or("");
        let killer = ev["KillerName"].as_str();
        let assists: Vec<&str> = ev["Assisters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        match name {
            "ChampionKill" => return Some(self.champion_kill(ev, now)),
            "Multikill" if self.is_me(killer) && self.on("clip_kills") => {
                let n = ev["KillStreak"].as_i64().unwrap_or(2);
                let (score, label) = match n {
                    2 => (3.0, "Double kill"),
                    3 => (6.0, "Triple kill"),
                    4 => (10.0, "Quadra kill"),
                    5 => (15.0, "Penta kill"),
                    _ => (15.0, ""),
                };
                let label = if label.is_empty() {
                    format!("{n}x kill")
                } else {
                    label.into()
                };
                let mut m = Moment::new(now, score, vec![(80 + n as i32, label, "kill")]);
                m.mine = true;
                return Some(m);
            }
            "Ace" => {
                let ours = self.my_team.is_some() && ev["AcingTeam"].as_str() == self.my_team.as_deref();
                if ours && self.on("clip_fights") {
                    let mut m = Moment::new(now, 4.0, vec![(60, "Ace".into(), "fight")]);
                    m.involved = false;
                    return Some(m);
                }
                return None;
            }
            "TurretKilled" | "InhibKilled" => {
                if self.on("clip_objectives") && (self.is_me(killer) || assists.iter().any(|a| self.is_me(Some(a)))) {
                    let tower = name == "TurretKilled";
                    return Some(Moment::new(
                        now,
                        if tower { 1.5 } else { 2.0 },
                        vec![(
                            20,
                            if tower {
                                "Tower destroyed"
                            } else {
                                "Inhibitor destroyed"
                            }
                            .into(),
                            "objective",
                        )],
                    ));
                }
                return None;
            }
            "GameEnd" => {
                if self.on("clip_objectives") && ev["Result"].as_str().unwrap_or("").eq_ignore_ascii_case("win") {
                    return Some(Moment::new(now, 3.0, vec![(55, "Victory".into(), "objective")]));
                }
                return None;
            }
            _ => {}
        }
        let label = match name {
            "DragonKill" => "Dragon".to_string(),
            "BaronKill" => "Baron".into(),
            "HeraldKill" => "Rift Herald".into(),
            "HordeKill" => "Void Grubs".into(),
            "AtakhanKill" => "Atakhan".into(),
            n if n.ends_with("Kill") && killer.is_some() && n != "FirstBlood" => n.trim_end_matches("Kill").to_string(),
            _ => return None,
        };
        self.objective(ev, now, &label)
    }

    fn champion_kill(&mut self, ev: &Value, now: f64) -> Moment {
        let (killer, victim) = (ev["KillerName"].as_str(), ev["VictimName"].as_str());
        let assists: Vec<&str> = ev["Assisters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let victim_streak = self.count_kill(killer, victim);
        let v = self.champ(victim);
        let victim_team = self.team(victim);
        let killer_team = self.team(killer).or_else(|| {
            victim_team
                .as_ref()
                .map(|t| if t == "ORDER" { "CHAOS".into() } else { "ORDER".into() })
        });
        let side = self.my_team.as_ref().map(|m| {
            if killer_team.as_ref() == Some(m) {
                "ours"
            } else {
                "theirs"
            }
        });
        let me_assist = assists.iter().any(|a| self.is_me(Some(a)));
        let mine = self.is_me(killer) || self.is_me(victim) || me_assist;
        let base = |score: f64, tags: Vec<(i32, String, &'static str)>| {
            let mut m = Moment::new(now, score, tags);
            m.side = side;
            m.champ_kill = true;
            m.mine = mine;
            m
        };
        if self.is_me(killer) && self.on("clip_kills") {
            let mut m = base(3.0, vec![(10, format!("Kill on {v}"), "kill")]);
            if victim_streak >= 3 {
                m.score += 3.0;
                m.tags.push((70, format!("Shutdown on {v}"), "kill"));
            }
            if self.low_hp_recently(now) {
                m.score += 3.0;
                m.tags.push((75, format!("Outplay on {v}"), "kill"));
            }
            if assists.is_empty() {
                m.score += 1.0;
                m.tags.push((40, format!("Solo kill on {v}"), "kill"));
            }
            return m;
        }
        if me_assist {
            if self.on("clip_assists") {
                let mut m = base(2.0, vec![(5, "Assist".into(), "assist")]);
                m.force = true;
                return m;
            }
            let mut m = base(1.0, vec![]);
            m.involved = self.on("clip_fights");
            return m;
        }
        if self.is_me(victim) && self.on("clip_deaths") {
            let mut m = base(2.0, vec![(3, "Death".into(), "death")]);
            m.force = true;
            return m;
        }
        let mut m = base(1.0, vec![]);
        m.involved = false;
        m // not you: context for teamfights
    }

    fn objective(&self, ev: &Value, now: f64, label: &str) -> Option<Moment> {
        if !self.on("clip_objectives") {
            return None;
        }
        let killer = ev["KillerName"].as_str();
        let mine = self.is_me(killer)
            || ev["Assisters"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|a| self.is_me(a.as_str()));
        let ours = self.my_team.is_some() && self.team(killer) == self.my_team;
        let stolen = ev["Stolen"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")) || ev["Stolen"] == true;
        let big = label == "Baron" || label == "Atakhan";
        if mine {
            let mut m = Moment::new(
                now,
                4.0 + if big { 2.0 } else { 0.0 } - if label == "Void Grubs" { 2.0 } else { 0.0 },
                vec![(if big { 50 } else { 30 }, format!("{label} secured"), "objective")],
            );
            if stolen {
                m.score += 6.0;
                m.tags
                    .push((if big { 90 } else { 85 }, format!("{label} steal"), "objective"));
            }
            return Some(m);
        }
        if ours && stolen {
            let mut m = Moment::new(now, 4.0, vec![(85, format!("{label} steal"), "objective")]);
            m.involved = false;
            return Some(m);
        }
        None
    }

    /// Close escape: a burst from over 40% to under 15% HP, then 4 seconds alive.
    pub fn on_health(&mut self, ratio: Option<f64>, now: f64) -> Option<Moment> {
        let r = ratio?;
        self.hp.push_back((now, r));
        while self.hp.len() > 40 {
            self.hp.pop_front();
        }
        if r <= 0.0 {
            self.burst_at = None;
            return None;
        }
        if !self.on("clip_escapes") {
            return None;
        }
        if self.burst_at.is_none()
            && r < 0.15
            && now - self.last_escape > 30.0
            && self.hp.iter().any(|(t, x)| now - t <= 4.0 && *x >= 0.4)
        {
            self.burst_at = Some(now);
        }
        if let Some(at) = self.burst_at {
            if now - at >= 4.0 {
                self.burst_at = None;
                self.last_escape = now;
                return Some(Moment::new(at, 3.0, vec![(35, "Close escape".into(), "escape")]));
            }
        }
        None
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HighlightMeta {
    pub title: String,
    pub kind: String,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub force: bool,
    pub key_at: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// -- grouping moments into windows -------------------------------------------------------------
struct Window {
    moments: Vec<Moment>,
    first: f64,
    last: f64,
}

pub type SaveFn = Box<dyn Fn(f64, f64, HighlightMeta) + Send + Sync>;

struct State {
    recent: VecDeque<Moment>,
    win: Option<Window>,
    win_due: Option<Instant>,
    pending: Vec<(Instant, Window)>, // closed windows, saved after the usual gap
}

pub struct Collector {
    save: SaveFn,
    pre: f64,
    post: f64,
    threshold: f64,
    max_seconds: f64,
    merge_gap: f64,
    fights: bool,
    st: Mutex<State>,
}

const SAME_PLAY: f64 = 4.0;

impl Collector {
    pub fn new(save: SaveFn, pre: f64, post: f64, threshold: f64, max_seconds: f64, fights: bool) -> Arc<Self> {
        let c = Arc::new(Collector {
            save,
            pre,
            post,
            threshold,
            max_seconds,
            merge_gap: 10f64.max(post),
            fights,
            st: Mutex::new(State {
                recent: VecDeque::new(),
                win: None,
                win_due: None,
                pending: vec![],
            }),
        });
        let weak: Weak<Collector> = Arc::downgrade(&c);
        std::thread::spawn(move || loop {
            // finishes windows whose time has come
            std::thread::sleep(Duration::from_millis(250));
            match weak.upgrade() {
                Some(c) => c.tick(),
                None => break,
            }
        });
        c
    }

    fn gap(&self) -> Duration {
        Duration::from_secs_f64(self.merge_gap)
    }

    pub fn add(&self, mut m: Moment) {
        let mut st = self.st.lock();
        while st.recent.front().is_some_and(|f| m.at - f.at > 15.0) {
            st.recent.pop_front();
        }
        let is_death = !m.tags.is_empty() && m.tags.iter().all(|t| t.2 == "death");
        if is_death {
            // your death is always its own moment: close what was open, nobody joins it
            self.close_open(&mut st);
            m.used = true;
            st.recent.push_back(m.clone());
            let w = Window {
                first: m.at,
                last: m.at,
                moments: vec![m],
            };
            st.pending.push((Instant::now() + self.gap(), w));
            return;
        }
        if st.win.as_ref().is_some_and(|w| self.separate(w, &m)) {
            self.close_open(&mut st);
        }
        if st.win.is_none() {
            if !m.involved {
                st.recent.push_back(m);
                return;
            }
            let mut w = Window {
                moments: vec![],
                first: m.at,
                last: m.at,
            };
            for c in st.recent.iter_mut() {
                // the fight may have started before you joined
                if !c.used && m.at - c.at <= 10.0 {
                    c.used = true;
                    absorb(&mut w, c.clone());
                }
            }
            st.win = Some(w);
        }
        m.used = true;
        st.recent.push_back(m.clone());
        if let Some(w) = st.win.as_mut() {
            absorb(w, m);
        }
        st.win_due = Some(Instant::now() + self.gap());
    }

    fn close_open(&self, st: &mut State) {
        if let Some(w) = st.win.take() {
            st.win_due = None;
            st.pending.push((Instant::now() + self.gap(), w));
        }
    }

    /// A different play from the open window (a kill, then a death 10 s later)? Context and anything
    /// inside an ongoing teamfight still joins it.
    fn separate(&self, w: &Window, m: &Moment) -> bool {
        if !m.involved || m.tags.is_empty() || m.at - w.last <= SAME_PLAY {
            return false;
        }
        if self.fights && w.moments.iter().filter(|x| x.champ_kill).count() >= 3 {
            return false;
        }
        let kinds: Vec<&str> = w
            .moments
            .iter()
            .filter(|x| x.involved)
            .flat_map(|x| x.tags.iter().map(|t| t.2))
            .collect();
        !kinds.is_empty() && m.tags.first().is_some_and(|t| !kinds.contains(&t.2))
    }

    fn tick(&self) {
        let now = Instant::now();
        let mut due = vec![];
        {
            let mut st = self.st.lock();
            if st.win_due.is_some_and(|d| d <= now) {
                st.win_due = None;
                if let Some(w) = st.win.take() {
                    due.push(w);
                }
            }
            let (ready, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut st.pending)
                .into_iter()
                .partition(|(d, _)| *d <= now);
            st.pending = wait;
            due.extend(ready.into_iter().map(|(_, w)| w));
        }
        due.sort_by(|a, b| a.first.total_cmp(&b.first));
        for w in due {
            self.finish(w);
        }
    }

    fn summarize(&self, w: &Window) -> HighlightMeta {
        let ms = &w.moments;
        let mut score: f64 = ms.iter().map(|m| m.score).sum();
        let mut tags: Vec<(i32, String, &str)> = ms.iter().flat_map(|m| m.tags.clone()).collect();
        let kills: Vec<&Moment> = ms.iter().filter(|m| m.champ_kill).collect();
        let ours = kills.iter().filter(|m| m.side == Some("ours")).count();
        let theirs = kills.iter().filter(|m| m.side == Some("theirs")).count();
        let fought = ms.iter().any(|m| m.mine); // kills elsewhere on the map don't make it your teamfight
        if !fought {
            tags.retain(|t| t.2 != "fight");
        }
        if self.fights && fought && kills.len() >= 4 {
            score += 2.0;
            let result = if ours > theirs {
                "won"
            } else if theirs > ours {
                "lost"
            } else {
                "traded"
            };
            tags.push((65, format!("Teamfight {result} {ours}–{theirs}"), "fight"));
        }
        tags.sort_by_key(|b| std::cmp::Reverse(b.0));
        let (mut title, kind) = tags
            .first()
            .map_or(("Highlight".to_string(), "kill"), |t| (t.1.clone(), t.2));
        if let Some(extra) = tags
            .iter()
            .skip(1)
            .find(|t| t.0 >= 40 && t.1 != title && !title.contains(t.1.split(" on ").next().unwrap_or("")))
        {
            title = format!("{title} · {}", extra.1);
        }
        let best = ms
            .iter()
            .max_by(|a, b| a.score.total_cmp(&b.score))
            .map_or(w.first, |m| m.at);
        let mut kinds: Vec<&str> = tags.iter().map(|t| t.2).collect();
        kinds.extend(
            ms.iter()
                .filter_map(|m| m.tags.first())
                .map(|t| t.2)
                .filter(|k| fought || *k != "fight"),
        );
        kinds.sort();
        kinds.dedup();
        let mut seen = vec![];
        for t in &tags {
            if !seen.contains(&t.1) {
                seen.push(t.1.clone());
            }
        }
        HighlightMeta {
            title,
            kind: kind.into(),
            kinds: kinds.into_iter().map(String::from).collect(),
            score: Some((score * 10.0).round() / 10.0),
            tags: seen,
            force: ms.iter().any(|m| m.force),
            key_at: best,
            extra: Map::new(),
        }
    }

    fn finish(&self, w: Window) {
        let meta = self.summarize(&w);
        if meta.score.unwrap_or(0.0) < self.threshold && !meta.force {
            return;
        }
        let end = w.last + self.post;
        let start = (w.first - self.pre).max(end - self.max_seconds);
        (self.save)(start, end, meta);
    }

    /// Save whatever is open or waiting now (the game ended).
    pub fn flush(&self) {
        let mut all = vec![];
        {
            let mut st = self.st.lock();
            all.extend(std::mem::take(&mut st.pending).into_iter().map(|(_, w)| w));
            if let Some(w) = st.win.take() {
                all.push(w);
            }
            st.win_due = None;
        }
        all.sort_by(|a, b| a.first.total_cmp(&b.first));
        for w in all {
            self.finish(w);
        }
    }
}

fn absorb(w: &mut Window, m: Moment) {
    w.first = w.first.min(m.at);
    w.last = w.last.max(m.at);
    w.moments.push(m);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn opts() -> Opts {
        ["clip_kills", "clip_fights", "clip_objectives", "clip_escapes"]
            .iter()
            .map(|k| (k.to_string(), true))
            .collect()
    }
    fn players() -> Vec<Value> {
        vec![
            json!({"riotId": "Me#EUW", "championName": "Ahri", "team": "ORDER"}),
            json!({"riotId": "Foe#EUW", "championName": "Zed", "team": "CHAOS"}),
        ]
    }

    #[test]
    fn kills_score_like_the_python_app() {
        let mut d = Detector::new(Some("Me".into()), &players(), opts());
        let m = d
            .on_event(
                &json!({"EventName": "ChampionKill", "KillerName": "Me", "VictimName": "Foe", "Assisters": []}),
                10.0,
            )
            .unwrap();
        assert_eq!(m.score, 4.0); // kill 3 + solo 1
        assert_eq!(m.tags[0].1, "Kill on Zed");
        let s = d
            .on_event(
                &json!({"EventName": "BaronKill", "KillerName": "Me", "Stolen": "True"}),
                20.0,
            )
            .unwrap();
        assert_eq!(s.score, 12.0); // 4 + 2 baron + 6 steal
    }

    #[test]
    fn escape_needs_a_burst_and_survival() {
        let mut d = Detector::new(Some("Me".into()), &players(), opts());
        assert!(d.on_health(Some(0.8), 1000.0).is_none());
        assert!(d.on_health(Some(0.1), 1001.0).is_none());
        assert!(d.on_health(Some(0.12), 1005.5).is_some());
    }

    #[test]
    fn collector_groups_a_fight_into_one_window() {
        let saved = Arc::new(Mutex::new(vec![]));
        let s2 = saved.clone();
        let c = Collector::new(
            Box::new(move |a, b, m| s2.lock().push((a, b, m))),
            15.0,
            5.0,
            0.5,
            170.0,
            true,
        );
        let mut d = Detector::new(Some("Me".into()), &players(), opts());
        for (t, killer, victim) in [(100.0, "Me", "Foe"), (103.0, "Foe", "Me")] {
            let m = d
                .on_event(
                    &json!({"EventName": "ChampionKill", "KillerName": killer, "VictimName": victim, "Assisters": []}),
                    t,
                )
                .unwrap();
            c.add(m);
        }
        c.flush();
        let s = saved.lock();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].2.title, "Solo kill on Zed");
        assert_eq!((s[0].0, s[0].1), (85.0, 108.0));
    }

    fn all_players() -> Vec<Value> {
        vec![
            json!({"riotId": "Me#EUW", "riotIdGameName": "Me", "championName": "Ahri", "team": "ORDER"}),
            json!({"riotId": "Ally#EUW", "riotIdGameName": "Ally", "championName": "Leona", "team": "ORDER"}),
            json!({"riotId": "Ally2#EUW", "riotIdGameName": "Ally2", "championName": "Jinx", "team": "ORDER"}),
            json!({"riotId": "Zed#KR", "riotIdGameName": "Zed", "championName": "Zed", "team": "CHAOS"}),
            json!({"riotId": "Bob#EUW", "riotIdGameName": "Bob", "championName": "Kai'Sa", "team": "CHAOS"}),
            json!({"riotId": "Carl#EUW", "riotIdGameName": "Carl", "championName": "Thresh", "team": "CHAOS"}),
        ]
    }

    fn kill(killer: &str, victim: &str, assisters: &[&str]) -> Value {
        json!({"EventName": "ChampionKill", "KillerName": killer, "VictimName": victim, "Assisters": assisters})
    }

    struct Scenario {
        det: Detector,
        col: Arc<Collector>,
        saved: Arc<Mutex<Vec<(f64, f64, HighlightMeta)>>>,
        t: f64,
    }

    impl Scenario {
        fn new(sensitivity: &str, clip_deaths: bool) -> Self {
            let mut o = opts();
            o.insert("clip_deaths".into(), clip_deaths);
            let fights = *o.get("clip_fights").unwrap_or(&true);
            let det = Detector::new(Some("Me#EUW".into()), &all_players(), o);
            let saved = Arc::new(Mutex::new(vec![]));
            let s2 = saved.clone();
            let col = Collector::new(
                Box::new(move |a, b, m| s2.lock().push((a, b, m))),
                15.0,
                0.2,
                threshold(sensitivity),
                170.0,
                fights,
            );
            Scenario {
                det,
                col,
                saved,
                t: 1000.0,
            }
        }
        fn ev(&mut self, ev: Value, dt: f64) -> Option<Moment> {
            self.t += dt;
            let m = self.det.on_event(&ev, self.t);
            if let Some(ref m) = m {
                self.col.add(m.clone());
            }
            m
        }
        fn hp(&mut self, ratio: f64, dt: f64) {
            self.t += dt;
            if let Some(m) = self.det.on_health(Some(ratio), self.t) {
                self.col.add(m);
            }
        }
        fn done(&self) -> Vec<HighlightMeta> {
            self.col.flush();
            self.saved.lock().iter().map(|(_, _, m)| m.clone()).collect()
        }
    }

    #[test]
    fn solo_kill() {
        let mut s = Scenario::new("balanced", false);
        s.ev(kill("Me", "Zed", &[]), 1.0);
        let titles: Vec<_> = s.done().into_iter().map(|c| c.title).collect();
        assert_eq!(titles, vec!["Solo kill on Zed"]);
    }

    #[test]
    fn plain_kill_filtered_in_best_mode() {
        let mut s = Scenario::new("best", false);
        s.ev(kill("Me", "Zed", &["Ally"]), 1.0);
        assert!(s.done().is_empty());
    }

    #[test]
    fn unrelated_fight_ignored() {
        let mut s = Scenario::new("everything", false);
        s.ev(kill("Ally", "Zed", &[]), 1.0);
        s.ev(kill("Bob", "Ally2", &[]), 1.0);
        assert!(s.done().is_empty());
    }

    #[test]
    fn teamfight_with_ace() {
        let mut s = Scenario::new("best", false);
        s.ev(kill("Bob", "Ally2", &[]), 0.0);
        s.ev(kill("Ally", "Carl", &["Me"]), 0.05);
        s.ev(kill("Me", "Bob", &["Ally"]), 0.05);
        s.ev(kill("Me", "Zed", &[]), 0.05);
        s.ev(
            json!({"EventName": "Multikill", "KillerName": "Me", "KillStreak": 2}),
            0.0,
        );
        s.ev(json!({"EventName": "Ace", "Acer": "Me", "AcingTeam": "ORDER"}), 0.05);
        let clips = s.done();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].title, "Double kill · Teamfight won 3–1");
        assert!(clips[0].tags.contains(&"Ace".to_string()));
        assert!(clips[0].score.unwrap() >= 15.0);
    }

    #[test]
    fn fight_you_were_not_in_is_not_a_teamfight() {
        let mut s = Scenario::new("everything", false);
        s.ev(json!({"EventName": "TurretKilled", "KillerName": "Me"}), 0.0);
        s.ev(kill("Ally", "Carl", &["Ally2"]), 0.05);
        s.ev(kill("Bob", "Ally2", &[]), 0.05);
        s.ev(kill("Ally", "Zed", &[]), 0.05);
        s.ev(kill("Ally", "Bob", &[]), 0.05);
        s.ev(json!({"EventName": "Ace", "Acer": "Ally", "AcingTeam": "ORDER"}), 0.05);
        let clips = s.done();
        assert_eq!(clips.len(), 1);
        assert!(!clips[0].kinds.contains(&"fight".to_string()));
        assert!(!clips[0].tags.iter().any(|t| t.contains("Teamfight") || t == "Ace"));
    }

    #[test]
    fn kill_then_later_death_are_separate_clips() {
        let mut s = Scenario::new("everything", true);
        s.ev(kill("Me", "Zed", &[]), 1.0);
        s.ev(json!({"EventName": "Ace", "Acer": "Me", "AcingTeam": "ORDER"}), 0.0);
        s.ev(kill("Bob", "Me", &[]), 10.0);
        s.col.flush();
        let mut clips = s.saved.lock().clone();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        let kinds: Vec<_> = clips.iter().map(|c| c.2.kinds.clone()).collect();
        assert_eq!(
            kinds,
            vec![vec!["fight".to_string(), "kill".to_string()], vec!["death".to_string()]]
        );
        assert!(clips[0].0 < clips[1].0);
    }

    #[test]
    fn death_in_a_teamfight_is_its_own_moment() {
        let mut s = Scenario::new("everything", true);
        s.ev(kill("Bob", "Ally2", &[]), 0.0);
        s.ev(kill("Ally", "Carl", &["Me"]), 0.5);
        s.ev(kill("Zed", "Me", &[]), 0.5);
        s.ev(kill("Ally", "Zed", &[]), 0.5);
        s.ev(kill("Ally", "Bob", &["Ally2"]), 0.5);
        s.col.flush();
        let mut clips = s.saved.lock().clone();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        let kinds: Vec<_> = clips.iter().map(|c| c.2.kinds.clone()).collect();
        assert!(kinds.contains(&vec!["death".to_string()]));
        assert!(!kinds
            .iter()
            .any(|k| k != &vec!["death".to_string()] && k.contains(&"death".to_string())));
    }

    #[test]
    fn shutdown_uses_backlog_streak() {
        let mut s = Scenario::new("best", false);
        s.det.prime(&[
            kill("Zed", "Ally", &[]),
            kill("Zed", "Ally2", &[]),
            kill("Zed", "Ally", &[]),
        ]);
        s.ev(kill("Me", "Zed", &["Ally"]), 1.0);
        assert_eq!(s.done()[0].title, "Shutdown on Zed");
    }

    #[test]
    fn outplay_at_low_hp() {
        let mut s = Scenario::new("best", false);
        s.hp(0.9, 0.5);
        s.hp(0.12, 0.5);
        s.ev(kill("Me", "Zed", &["Ally"]), 0.5);
        assert!(s.done()[0].title.starts_with("Outplay on Zed"));
    }

    #[test]
    fn close_escape() {
        let mut s = Scenario::new("balanced", false);
        s.hp(0.8, 0.5);
        s.hp(0.1, 0.5);
        for _ in 0..9 {
            s.hp(0.1, 0.5);
        }
        let titles: Vec<_> = s.done().into_iter().map(|c| c.title).collect();
        assert_eq!(titles, vec!["Close escape"]);
    }

    #[test]
    fn no_escape_when_you_die() {
        let mut s = Scenario::new("balanced", false);
        s.hp(0.8, 0.5);
        s.hp(0.1, 0.5);
        s.hp(0.0, 0.5);
        for _ in 0..9 {
            s.hp(1.0, 0.5);
        }
        assert!(s.done().is_empty());
    }

    #[test]
    fn next_window_does_not_reuse_moments() {
        let mut s = Scenario::new("balanced", false);
        s.ev(kill("Me", "Zed", &[]), 0.0);
        s.ev(
            json!({"EventName": "Multikill", "KillerName": "Me", "KillStreak": 2}),
            0.0,
        );
        s.col.flush();
        s.hp(0.8, 1.0);
        s.hp(0.1, 0.5);
        for _ in 0..9 {
            s.hp(0.1, 0.5);
        }
        let titles: Vec<_> = s.done().into_iter().map(|c| c.title).collect();
        assert_eq!(titles, vec!["Double kill · Solo kill on Zed", "Close escape"]);
    }

    #[test]
    fn dragon_steal() {
        let mut s = Scenario::new("best", false);
        s.ev(
            json!({"EventName": "DragonKill", "KillerName": "Me", "Stolen": "True", "Assisters": []}),
            1.0,
        );
        assert_eq!(s.done()[0].title, "Dragon steal");
    }

    #[test]
    fn death_only_with_toggle() {
        let mut s_off = Scenario::new("balanced", false);
        assert!(!s_off.ev(kill("Zed", "Me", &[]), 1.0).unwrap().involved);
        let mut s_on = Scenario::new("balanced", true);
        s_on.ev(kill("Zed", "Me", &[]), 1.0);
        assert_eq!(s_on.done()[0].kind, "death");
    }

    #[test]
    fn highlight_meta_round_trip() {
        let raw = r#"{"title":"Double kill · Teamfight won 3–1","kind":"kill","kinds":["fight","kill"],"score":15.5,"tags":["Double kill","Teamfight won 3–1","Ace"],"force":false,"key_at":1000.15}"#;
        let parsed: HighlightMeta = serde_json::from_str(raw).unwrap();
        assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::from_str::<Value>(raw).unwrap()
        );

        let old = r#"{"title":"Saved moment","kind":"manual","score":null,"key_at":42.5,"legacy_note":"from python"}"#;
        let parsed_old: HighlightMeta = serde_json::from_str(old).unwrap();
        assert_eq!(parsed_old.score, None);
        assert!(parsed_old.kinds.is_empty());
        assert!(!parsed_old.force);
        assert_eq!(parsed_old.extra.get("legacy_note"), Some(&json!("from python")));
        let out = serde_json::to_value(&parsed_old).unwrap();
        assert_eq!(out["score"], Value::Null);
        assert_eq!(out["legacy_note"], json!("from python"));
    }
}
