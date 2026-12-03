"""Read-only access to the League client on this PC (the "LCU" API).

The client writes a lockfile with a local port and password while it runs.
Cicora only reads two things from it: which queue the current game is in
(Ranked Solo/Duo, ARAM, ...) and the recent match history, to label matches
recorded before it knew their queue. Nothing is sent anywhere else.
"""

from __future__ import annotations

import base64
import json
import logging
import ssl
import urllib.request

from .riot import _league_dirs

log = logging.getLogger(__name__)

# queue id -> (label, filter group)
QUEUES = {
    420: ("Ranked Solo/Duo", "solo"), 440: ("Ranked Flex", "flex"),
    400: ("Normal Draft", "normal"), 430: ("Normal Blind", "normal"), 490: ("Quickplay", "normal"),
    480: ("Swiftplay", "normal"), 450: ("ARAM", "aram"), 100: ("ARAM", "aram"), 720: ("ARAM Clash", "aram"),
    1700: ("Arena", "arena"), 1710: ("Arena", "arena"), 700: ("Clash", "other"), 900: ("ARURF", "other"),
    1900: ("URF", "other"), 1020: ("One for All", "other"), 2400: ("ARAM Mayhem", "aram"),
    0: ("Custom", "other"), 3100: ("Custom", "other"),
    830: ("Co-op vs AI", "other"), 840: ("Co-op vs AI", "other"), 850: ("Co-op vs AI", "other"),
    870: ("Co-op vs AI", "other"), 880: ("Co-op vs AI", "other"), 890: ("Co-op vs AI", "other"),
}


def queue_info(queue_id) -> dict:
    try:
        qid = int(queue_id)
    except (TypeError, ValueError):
        return {}
    label, group = QUEUES.get(qid, (None, "other"))
    return {"queue": qid, "queue_name": label, "queue_group": group}


def _credentials() -> tuple[int, str] | None:
    for d in _league_dirs():
        try:
            parts = (d / "lockfile").read_text(encoding="utf-8").strip().split(":")
            return int(parts[2]), parts[3]
        except (OSError, IndexError, ValueError):
            continue
    return None


def _get(path: str, timeout: float = 3.0):
    cred = _credentials()
    if not cred:
        return None
    port, password = cred
    ctx = ssl.create_default_context()
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE  # the client's own self-signed cert, on 127.0.0.1 only
    auth = base64.b64encode(f"riot:{password}".encode()).decode()
    req = urllib.request.Request(f"https://127.0.0.1:{port}{path}", headers={"Authorization": f"Basic {auth}"})
    try:
        with urllib.request.urlopen(req, timeout=timeout, context=ctx) as r:
            return json.load(r)
    except (OSError, ValueError) as exc:
        log.info("league client %s: %s", path, exc)
        return None


def current_queue() -> dict:
    """Queue of the game being played, e.g. {'queue': 420, 'queue_name': 'Ranked Solo/Duo', ...}."""
    s = _get("/lol-gameflow/v1/session")
    q = ((s or {}).get("gameData") or {}).get("queue") or {}
    return queue_info(q.get("id")) if q.get("id") is not None else {}


RANK_QUEUES = {"solo": "RANKED_SOLO_5x5", "flex": "RANKED_FLEX_SR"}


def current_rank(group: str) -> dict | None:
    """This account's rank in a ranked queue right now: {'tier': 'Gold', 'division': 'II', 'lp': 45}."""
    q = RANK_QUEUES.get(group)
    stats = _get("/lol-ranked/v1/current-ranked-stats") if q else None
    r = ((stats or {}).get("queueMap") or {}).get(q) or {}
    tier = str(r.get("tier") or "").strip().upper()
    if not tier or tier in ("NONE", "UNRANKED"):
        return None
    div = str(r.get("division") or "").strip().upper()
    return {"tier": tier.title(), "division": "" if div in ("NA", "NONE") else div,
            "lp": int(r.get("leaguePoints") or 0)}


def rank_text(rank: dict | None) -> str:
    """'GOLD II · 45 LP' (apex tiers have no division)."""
    if not isinstance(rank, dict) or not rank.get("tier"):
        return ""
    tier = " ".join(x for x in (str(rank["tier"]).upper(), str(rank.get("division") or "")) if x)
    return f"{tier}  ·  {int(rank.get('lp') or 0)} LP"


def recent_games(count: int = 50) -> list[dict]:
    """This account's recent games: start time (s), queue, mode, win."""
    h = _get(f"/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex={count - 1}")
    out = []
    for g in ((h or {}).get("games") or {}).get("games") or []:
        try:
            p = (g.get("participants") or [{}])[0]
            out.append({"start": g["gameCreation"] / 1000, "duration": g.get("gameDuration"),
                        "mode": g.get("gameMode"), **queue_info(g.get("queueId")),
                        "win": (p.get("stats") or {}).get("win")})
        except (KeyError, TypeError):
            continue
    return out


def match_history(games: dict, history: list[dict], window: float = 900) -> dict:
    """{game key: fields to add} for recorded games found in the client's history.
    A recording starts a little after the client creates the game, so the closest
    history entry within `window` seconds is the same match."""
    found = {}
    for key, g in games.items():
        if not isinstance(g, dict) or g.get("queue") is not None or g.get("edit_of"):
            continue
        started = g.get("started")
        if not started:
            continue
        best = min(history, key=lambda h: abs(h["start"] - started), default=None)
        if best and abs(best["start"] - started) <= window:
            info = {k: best[k] for k in ("queue", "queue_name", "queue_group") if best.get(k) is not None}
            if best.get("mode") and not g.get("mode"):
                info["mode"] = best["mode"]
            if info:
                found[key] = info
    return found
