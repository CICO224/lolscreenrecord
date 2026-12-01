"""Step 1: read live events from the League of Legends Live Client Data API.

The game client serves this API on https://127.0.0.1:2999 while you are in a
match (not in the lobby/client). It uses a self-signed Riot certificate, so we
skip TLS verification -- it's localhost only.
"""

from __future__ import annotations

import json
import os
import ssl
import time
import urllib.error
import urllib.request
from typing import Iterator

DEFAULT_BASE_URL = os.environ.get("LOLREC_API_URL", "https://127.0.0.1:2999/liveclientdata")

_SSL_CTX = ssl.create_default_context()
_SSL_CTX.check_hostname = False
_SSL_CTX.verify_mode = ssl.CERT_NONE

# Synthetic events emitted by watch_events() so callers can react to the game
# appearing/disappearing (used to start/stop recording).
CONNECTED = "_Connected"
DISCONNECTED = "_Disconnected"


class LiveClient:
    def __init__(self, base_url: str = DEFAULT_BASE_URL, timeout: float = 1.0):
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout

    def _get(self, path: str):
        """Return parsed JSON, or None if no game is running / data not ready."""
        url = f"{self.base_url}/{path.lstrip('/')}"
        ctx = _SSL_CTX if url.startswith("https") else None
        try:
            with urllib.request.urlopen(url, timeout=self.timeout, context=ctx) as resp:
                return json.load(resp)
        except (urllib.error.URLError, TimeoutError, ConnectionError, json.JSONDecodeError):
            # URLError covers refused connections and HTTP 404 (returned while
            # the game is still loading).
            return None

    def events(self) -> list[dict] | None:
        data = self._get("eventdata")
        if not isinstance(data, dict):
            return None
        return data.get("Events", [])

    def active_player_name(self) -> str | None:
        name = self._get("activeplayername")
        return name if isinstance(name, str) else None

    def game_mode(self) -> str | None:
        """CLASSIC (Summoner's Rift), ARAM, CHERRY (Arena), URF, ..."""
        stats = self._get("gamestats")
        return stats.get("gameMode") if isinstance(stats, dict) else None

    def game_time(self) -> float | None:
        """Seconds on the in-game clock."""
        stats = self._get("gamestats")
        try:
            return float(stats["gameTime"])
        except (TypeError, KeyError, ValueError):
            return None

    def players(self) -> list[dict]:
        players = self._get("playerlist")
        return players if isinstance(players, list) else []

    def health_ratio(self) -> float | None:
        """Your current HP as 0..1 (0 = dead), or None if unavailable."""
        data = self._get("activeplayer")
        try:
            stats = data["championStats"]
            return max(0.0, stats["currentHealth"] / stats["maxHealth"])
        except (TypeError, KeyError, ZeroDivisionError):
            return None

    def champions(self) -> dict[str, str]:
        """Map every known player name form (Riot ID, game name, summoner name)
        to their champion, so kill events can be shown with champions."""
        players = self._get("playerlist")
        mapping: dict[str, str] = {}
        if isinstance(players, list):
            for p in players:
                champ = p.get("championName")
                for key in ("riotId", "riotIdGameName", "summonerName"):
                    if p.get(key) and champ:
                        mapping[p[key].split("#")[0].casefold()] = champ
        return mapping


def same_player(a: str | None, b: str | None) -> bool:
    """Compare player names, tolerating Riot ID tags ("Name#EUW" vs "Name")."""
    if not a or not b:
        return False
    return a.split("#")[0].casefold() == b.split("#")[0].casefold()


def watch_events(client: LiveClient, poll_interval: float = 0.5,
                 idle_interval: float = 2.0) -> Iterator[dict]:
    """Yield new game events forever.

    Events that already happened when we first connect are skipped, so
    starting the script mid-game doesn't replay (or clip) old kills.
    Also yields {"EventName": CONNECTED, "ActivePlayer": ...} and
    {"EventName": DISCONNECTED} when a game starts/ends.
    """
    in_game = False
    last_id = -1

    while True:
        events = client.events()

        if events is None:
            if in_game:
                in_game = False
                last_id = -1
                yield {"EventName": DISCONNECTED}
            time.sleep(idle_interval)
            continue

        if not in_game:
            in_game = True
            last_id = max((e.get("EventID", -1) for e in events), default=-1)
            yield {
                "EventName": CONNECTED,
                "ActivePlayer": client.active_player_name(),
                "SkippedEvents": len(events),
                "Backlog": events,
            }
        else:
            max_id = max((e.get("EventID", -1) for e in events), default=-1)
            if max_id < last_id:  # a new game started without a gap we noticed
                last_id = -1

        for event in events:
            if event.get("EventID", -1) > last_id:
                last_id = event["EventID"]
                yield event

        time.sleep(poll_interval)


def describe(event: dict, me: str | None = None) -> str | None:
    """Human-readable line for kill-related events, None for everything else."""
    name = event.get("EventName")
    t = event.get("EventTime", 0.0)
    stamp = f"[{int(t) // 60:02d}:{int(t) % 60:02d}]"

    def tag(player: str | None) -> str:
        return f"{player} (you)" if same_player(player, me) else str(player)

    if name == "ChampionKill":
        line = f"{stamp} {tag(event.get('KillerName'))} killed {tag(event.get('VictimName'))}"
        assisters = event.get("Assisters") or []
        if assisters:
            line += f"  (assists: {', '.join(tag(a) for a in assisters)})"
        return line
    if name == "Multikill":
        streak = {2: "DOUBLE", 3: "TRIPLE", 4: "QUADRA", 5: "PENTA"}.get(
            event.get("KillStreak"), str(event.get("KillStreak")))
        return f"{stamp} {tag(event.get('KillerName'))} got a {streak} KILL"
    if name == "FirstBlood":
        return f"{stamp} First blood: {tag(event.get('Recipient'))}"
    if name == "Ace":
        return f"{stamp} ACE by {tag(event.get('Acer'))} ({event.get('AcingTeam')})"
    return None
