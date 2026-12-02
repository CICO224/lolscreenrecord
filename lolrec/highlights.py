"""Smart highlight detection.

The Detector turns game events (and your health, polled from the Live Client
API) into scored Moments. The Collector groups moments that happen close
together into one window, e.g. a whole teamfight, then saves the window as a
clip if it's exciting enough for the chosen sensitivity.

Rough scoring:
    your kill 3 (+1 solo, +3 shutdown, +3 outplay at low HP)
    multikill +3 / +6 / +10 / +15
    objective you took 4 (+2 Baron), steal +6
    teamfight (4+ champion deaths, and you got, assisted or died in one of them) +2
    ace for your team +4 (only in a fight you were in), close escape 3, victory 3
"""

from __future__ import annotations

import collections
import threading
import time
from dataclasses import dataclass, field

from .api import same_player

# Minimum window score per sensitivity.
THRESHOLDS = {"best": 6.0, "balanced": 3.0, "everything": 0.5}

STREAK = {2: "Double kill", 3: "Triple kill", 4: "Quadra kill", 5: "Penta kill"}
STREAK_SCORE = {2: 3, 3: 6, 4: 10, 5: 15}
OBJECTIVES = {"DragonKill": "Dragon", "BaronKill": "Baron", "HeraldKill": "Rift Herald",
              "HordeKill": "Void Grubs", "AtakhanKill": "Atakhan"}


@dataclass
class Moment:
    at: float
    score: float = 0.0
    tags: list = field(default_factory=list)  # (priority, text, kind)
    involved: bool = True   # you took part -> may open a clip window
    force: bool = False     # save regardless of score (assists/deaths toggles)
    side: str | None = None  # "ours"/"theirs" for champion kills
    champ_kill: bool = False
    victim: str | None = None
    used: bool = False      # already part of a clip window
    mine: bool = False      # a kill you got, assisted or died in (you were in that fight)


class Detector:
    def __init__(self, me: str | None, players: list, options: dict):
        self.me = me
        self.opt = options
        self.players: dict[str, tuple[str, str]] = {}
        for p in players or []:
            info = (p.get("championName") or "?", p.get("team") or "")
            for key in ("riotId", "riotIdGameName", "summonerName"):
                if p.get(key):
                    self.players[p[key].split("#")[0].casefold()] = info
        self.my_team = self.team(me)
        self.streak: collections.Counter = collections.Counter()
        self.hp: collections.deque = collections.deque(maxlen=40)
        self._burst_at: float | None = None
        self._last_escape = 0.0

    # -- lookups ---------------------------------------------------------------
    def _info(self, name):
        return self.players.get((name or "").split("#")[0].casefold())

    def champ(self, name: str | None) -> str:
        info = self._info(name)
        if info:
            return info[0]
        if not name:
            return "?"
        if "Turret" in name:
            return "Turret"
        if name.startswith("Minion"):
            return "Minion"
        return name.split("#")[0]

    def team(self, name: str | None) -> str | None:
        info = self._info(name)
        return info[1] if info else None

    def is_me(self, name) -> bool:
        return same_player(name, self.me)

    def low_hp_recently(self, now: float, window: float = 3.0, below: float = 0.25) -> bool:
        return any(0 < r < below for t, r in self.hp if now - t <= window)

    # -- events ----------------------------------------------------------------
    def prime(self, backlog: list[dict]) -> None:
        """Replay events from before we connected to know current kill streaks."""
        for ev in backlog:
            if ev.get("EventName") == "ChampionKill":
                self._count_kill(ev.get("KillerName"), ev.get("VictimName"))

    def _count_kill(self, killer, victim) -> int:
        victim_streak = self.streak[self._key(victim)]
        self.streak[self._key(victim)] = 0
        if self._info(killer):
            self.streak[self._key(killer)] += 1
        return victim_streak

    @staticmethod
    def _key(name) -> str:
        return (name or "").split("#")[0].casefold()

    def on_event(self, ev: dict, now: float) -> Moment | None:
        name = ev.get("EventName")
        o = self.opt
        if name == "ChampionKill":
            return self._champion_kill(ev, now)

        if name == "Multikill" and self.is_me(ev.get("KillerName")) and o["clip_kills"]:
            n = int(ev.get("KillStreak") or 2)
            return Moment(now, STREAK_SCORE.get(n, 15), [(80 + n, STREAK.get(n, f"{n}x kill"), "kill")], mine=True)

        if name == "Ace":
            ours = self.my_team and ev.get("AcingTeam") == self.my_team
            if ours and o["clip_fights"]:
                return Moment(now, 4, [(60, "Ace", "fight")], involved=False)
            return None

        if name in OBJECTIVES or (name or "").endswith("Kill") and ev.get("KillerName") and name not in (
                "ChampionKill", "FirstBlood"):
            return self._objective(ev, now, OBJECTIVES.get(name, name[:-4]))

        if name in ("TurretKilled", "InhibKilled") and o["clip_objectives"]:
            if self.is_me(ev.get("KillerName")) or any(self.is_me(a) for a in ev.get("Assisters") or []):
                label = "Tower destroyed" if name == "TurretKilled" else "Inhibitor destroyed"
                return Moment(now, 1.5 if name == "TurretKilled" else 2, [(20, label, "objective")])
            return None

        if name == "GameEnd" and o["clip_objectives"] and str(ev.get("Result", "")).lower() == "win":
            return Moment(now, 3, [(55, "Victory", "objective")])
        return None

    def _champion_kill(self, ev: dict, now: float) -> Moment:
        o = self.opt
        killer, victim = ev.get("KillerName"), ev.get("VictimName")
        assisters = ev.get("Assisters") or []
        victim_streak = self._count_kill(killer, victim)
        v = self.champ(victim)

        killer_team = self.team(killer)
        victim_team = self.team(victim)
        if killer_team is None and victim_team:  # killed by turret/minion
            killer_team = "CHAOS" if victim_team == "ORDER" else "ORDER"
        side = None
        if self.my_team:
            side = "ours" if killer_team == self.my_team else "theirs"

        mine = self.is_me(killer) or self.is_me(victim) or any(self.is_me(a) for a in assisters)
        base = dict(at=now, side=side, champ_kill=True, victim=v, mine=mine)
        if self.is_me(killer) and o["clip_kills"]:
            m = Moment(score=3, tags=[(10, f"Kill on {v}", "kill")], **base)
            if victim_streak >= 3:
                m.score += 3
                m.tags.append((70, f"Shutdown on {v}", "kill"))
            if self.low_hp_recently(now):
                m.score += 3
                m.tags.append((75, f"Outplay on {v}", "kill"))
            if not assisters:
                m.score += 1
                m.tags.append((40, f"Solo kill on {v}", "kill"))
            return m
        if any(self.is_me(a) for a in assisters):
            if o.get("clip_assists"):
                return Moment(score=2, tags=[(5, "Assist", "assist")], force=True, **base)
            return Moment(score=1, involved=o["clip_fights"], **base)
        if self.is_me(victim) and o.get("clip_deaths"):
            return Moment(score=2, tags=[(3, "Death", "death")], force=True, **base)
        # Not you: context for teamfight detection.
        return Moment(score=1, involved=False, **base)

    def _objective(self, ev: dict, now: float, label: str) -> Moment | None:
        if not self.opt["clip_objectives"]:
            return None
        killer = ev.get("KillerName")
        mine = self.is_me(killer) or any(self.is_me(a) for a in ev.get("Assisters") or [])
        ours = self.my_team is not None and self.team(killer) == self.my_team
        stolen = str(ev.get("Stolen", "")).lower() == "true"
        big = label in ("Baron", "Atakhan")
        if mine:
            m = Moment(now, 4 + (2 if big else 0) - (2 if label == "Void Grubs" else 0),
                       [(50 if big else 30, f"{label} secured", "objective")])
            if stolen:
                m.score += 6
                m.tags.append((90 if big else 85, f"{label} steal", "objective"))
            return m
        if ours and stolen:
            return Moment(now, 4, [(85, f"{label} steal", "objective")], involved=False)
        return None

    # -- health -----------------------------------------------------------------
    def on_health(self, ratio: float | None, now: float) -> Moment | None:
        """Close escape: burst from >40% to <15% HP, then survive 4 seconds."""
        if ratio is None:
            return None
        self.hp.append((now, ratio))
        if ratio <= 0:
            self._burst_at = None
            return None
        if not self.opt["clip_escapes"]:
            return None
        if (self._burst_at is None and ratio < 0.15 and now - self._last_escape > 30
                and any(r >= 0.4 for t, r in self.hp if now - t <= 4)):
            self._burst_at = now
        if self._burst_at and now - self._burst_at >= 4:
            at, self._burst_at = self._burst_at, None
            self._last_escape = now
            return Moment(at, 3, [(35, "Close escape", "escape")])
        return None


class Collector:
    """Groups moments into windows and saves the good ones.

    A window opens on a moment you were involved in, pulls in teamfight
    context from the previous few seconds, and stays open while more action
    follows within `merge_gap` seconds. The saved clip covers
    [first moment - pre, last moment + post].
    """

    def __init__(self, save_fn, pre: float, post: float, threshold: float,
                 max_seconds: float, merge_gap: float = 10.0, fights: bool = True):
        self.save_fn = save_fn  # save_fn(start_ts, end_ts, meta)
        self.pre, self.post = pre, post
        self.threshold = threshold
        self.max_seconds = max_seconds
        self.merge_gap = max(merge_gap, post)
        self.fights = fights
        self._recent: collections.deque = collections.deque()
        self._win: dict | None = None
        self._timer: threading.Timer | None = None
        self._pending: dict[int, tuple] = {}  # closed windows waiting to be saved
        self._lock = threading.Lock()

    def add(self, m: Moment) -> None:
        with self._lock:
            self._recent.append(m)
            while self._recent and m.at - self._recent[0].at > 15:
                self._recent.popleft()
            if self._is_death(m):
                # Your death is always its own moment: close what was open (the fight
                # stays a clip of its own) and give the death a window nobody joins.
                self._close_open()
                m.used = True
                self._later({"moments": [m], "first": m.at, "last": m.at})
                return
            if self._win and self._separate(m):
                self._close_open()  # a new, unrelated play: its own clip
            if not self._win:
                if not m.involved:
                    return
                self._win = {"moments": [], "first": m.at, "last": m.at}
                for c in self._recent:  # the fight may have started before you joined
                    if c is not m and not c.used and m.at - c.at <= 10:
                        self._absorb(c)
            self._absorb(m)
            self._arm()

    @staticmethod
    def _is_death(m: Moment) -> bool:
        return bool(m.tags) and all(t[2] == "death" for t in m.tags)

    def _close_open(self) -> None:
        """Finish the open window (caller holds the lock), after the usual gap so
        the seconds after its last moment are recorded too."""
        if self._win:
            w, self._win = self._win, None
            if self._timer:
                self._timer.cancel()
                self._timer = None
            self._later(w)

    def _later(self, w: dict) -> None:
        t = threading.Timer(self.merge_gap, self._finish_pending, args=(w,))
        t.daemon = True
        self._pending[id(w)] = (t, w)
        t.start()

    def _finish_pending(self, w: dict) -> None:
        with self._lock:
            if self._pending.pop(id(w), None) is None:
                return  # already flushed
        self._finish(w)

    SAME_PLAY = 4.0  # seconds: closer than this is always one play

    def _separate(self, m: Moment) -> bool:
        """True if `m` is a different play from the open window, e.g. you get a
        kill and die 10 s later. Context (aces, other kills) and anything inside
        an ongoing teamfight still joins the window."""
        w = self._win
        if not m.involved or not m.tags or m.at - w["last"] <= self.SAME_PLAY:
            return False
        if self.fights and sum(1 for x in w["moments"] if x.champ_kill) >= 3:
            return False
        kinds = {t[2] for x in w["moments"] if x.involved for t in x.tags}
        return bool(kinds) and m.tags[0][2] not in kinds

    def _absorb(self, m: Moment) -> None:
        w = self._win
        m.used = True
        w["moments"].append(m)
        w["first"] = min(w["first"], m.at)
        w["last"] = max(w["last"], m.at)

    def _arm(self) -> None:
        if self._timer:
            self._timer.cancel()
        self._timer = threading.Timer(self.merge_gap, self._fire)
        self._timer.daemon = True
        self._timer.start()

    def summarize(self, w: dict) -> dict:
        ms = w["moments"]
        score = sum(m.score for m in ms)
        tags = [t for m in ms for t in m.tags]
        kills = [m for m in ms if m.champ_kill]
        ours = sum(1 for m in kills if m.side == "ours")
        theirs = sum(1 for m in kills if m.side == "theirs")
        # a fight only counts as yours if you killed, assisted or died in it; kills elsewhere
        # on the map that happen near your play don't make it a teamfight (and no ace either)
        fought = any(m.mine for m in ms)
        if not fought:
            tags = [t for t in tags if t[2] != "fight"]
        if self.fights and fought and len(kills) >= 4:
            score += 2
            result = "won" if ours > theirs else "lost" if theirs > ours else "traded"
            tags.append((65, f"Teamfight {result} {ours}–{theirs}", "fight"))
        tags.sort(key=lambda t: -t[0])
        title, kind = (tags[0][1], tags[0][2]) if tags else ("Highlight", "kill")
        extra = next((t[1] for t in tags[1:] if t[0] >= 40 and t[1] != title
                      and t[1].split(" on ")[0] not in title), None)
        if extra:
            title += " · " + extra
        best = max(ms, key=lambda m: m.score)
        kinds = sorted({t[2] for t in tags} | {m.tags[0][2] for m in ms if m.tags and (fought or m.tags[0][2] != "fight")})
        return {"title": title, "kind": kind, "kinds": kinds, "score": round(score, 1),
                "tags": list(dict.fromkeys(t[1] for t in tags)),
                "force": any(m.force for m in ms), "key_at": best.at}

    def _fire(self) -> None:
        with self._lock:
            w, self._win, self._timer = self._win, None, None
        if w:
            self._finish(w)

    def _finish(self, w: dict) -> None:
        meta = self.summarize(w)
        if meta["score"] < self.threshold and not meta["force"]:
            return
        end = w["last"] + self.post
        start = max(w["first"] - self.pre, end - self.max_seconds)
        self.save_fn(start, end, meta)

    def flush(self) -> None:
        """Save a pending window now (game ended)."""
        with self._lock:
            w, self._win = self._win, None
            if self._timer:
                self._timer.cancel()
                self._timer = None
            pending = sorted(self._pending.values(), key=lambda p: p[1]["first"])
            self._pending.clear()
        for t, pw in pending:
            t.cancel()
            self._finish(pw)
        if w:
            self._finish(w)
