"""Champion and item icons from Riot's public Data Dragon CDN, cached on disk."""

from __future__ import annotations

import json
import logging
import re
import threading
import time
import urllib.request
from pathlib import Path

log = logging.getLogger(__name__)
CDN = "https://ddragon.leagueoflegends.com"


class DataDragon:
    def __init__(self, cache_dir: Path):
        self.cache = cache_dir
        self._version: str | None = None
        self._version_at = 0.0
        self._names: dict[str, str] = {}  # "kai'sa" -> "Kaisa"
        self._by_key: dict[str, str] = {}  # "145" -> "Kai'Sa"
        self._lock = threading.Lock()

    def _fetch(self, url: str, timeout: float = 6) -> bytes | None:
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "CLIPCO"})
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.read()
        except OSError as exc:
            log.info("ddragon fetch failed %s: %s", url, exc)
            return None

    def version(self) -> str | None:
        with self._lock:
            if self._version and time.time() - self._version_at < 86400:
                return self._version
            data = self._fetch(f"{CDN}/api/versions.json")
            if data:
                try:
                    self._version = json.loads(data)[0]
                    self._version_at = time.time()
                except (ValueError, IndexError):
                    pass
            if not self._version:  # offline: reuse whatever we cached before
                cached = sorted(p.name for p in self.cache.glob("*") if p.is_dir())
                self._version = cached[-1] if cached else None
            return self._version

    def champion_id(self, name: str) -> str | None:
        """Display name ("Kai'Sa", "Wukong") -> Data Dragon id ("Kaisa", "MonkeyKing")."""
        if not name:
            return None
        ver = self.version()
        if ver and not self._names:
            path = self.cache / ver / "champion.json"
            raw = path.read_bytes() if path.exists() else self._fetch(f"{CDN}/cdn/{ver}/data/en_US/champion.json")
            if raw:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(raw)
                try:
                    for cid, c in json.loads(raw)["data"].items():
                        self._names[c["name"].casefold()] = cid
                        self._names[cid.casefold()] = cid
                        self._by_key[str(c["key"])] = c["name"]
                except (ValueError, KeyError):
                    pass
        return self._names.get(name.casefold()) or re.sub(r"[^A-Za-z0-9]", "", name)

    def champion_name(self, key) -> str | None:
        """Champion number (the League client's championId, e.g. 145) -> display name ("Kai'Sa")."""
        if not self._by_key:
            self.champion_id("Ahri")  # loads champion.json
        return self._by_key.get(str(key))

    def _rune_paths(self, ver: str) -> dict[str, str]:
        """Rune/tree id -> icon path, from runesReforged.json."""
        if getattr(self, "_runes", None) is None:
            path = self.cache / ver / "runesReforged.json"
            raw = path.read_bytes() if path.exists() else self._fetch(f"{CDN}/cdn/{ver}/data/en_US/runesReforged.json")
            self._runes = {}
            if raw:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(raw)
                try:
                    for tree in json.loads(raw):
                        self._runes[str(tree["id"])] = tree["icon"]
                        for slot in tree["slots"]:
                            for rune in slot["runes"]:
                                self._runes[str(rune["id"])] = rune["icon"]
                except (ValueError, KeyError):
                    pass
        return self._runes

    def _skins(self, ver: str, cid: str) -> dict[int, str]:
        """Skin number -> name, chromas included ("K/DA Ahri (Ruby)")."""
        path = self.cache / ver / "champion" / f"{cid}.json"
        raw = path.read_bytes() if path.exists() else self._fetch(f"{CDN}/cdn/{ver}/data/en_US/champion/{cid}.json")
        if not raw:
            return {}
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(raw)
        try:
            return {int(s["num"]): str(s["name"]) for s in json.loads(raw)["data"][cid]["skins"]}
        except (ValueError, KeyError, TypeError):
            return {}

    def _base_skin(self, ver: str, cid: str, skin: int) -> int:
        """A chroma has no splash art of its own: map it to the skin it recolors."""
        skins = self._skins(ver, cid)
        m = re.fullmatch(r"(.+) \([^)]*\)", skins.get(skin, ""))
        if m:
            base = next((n for n, name in skins.items() if name == m[1]), None)
            if base is not None:
                return base
        return skin

    def skins(self, champion: str) -> list[dict]:
        """A champion's skins that have their own splash art (no chromas)."""
        ver = self.version()
        cid = self.champion_id(champion or "") if ver else None
        if not cid or not re.fullmatch(r"[A-Za-z0-9]+", cid):
            return []
        skins = self._skins(ver, cid)
        names = set(skins.values())
        out = []
        for num, name in sorted(skins.items()):
            m = re.fullmatch(r"(.+) \([^)]*\)", name)
            if m and m[1] in names:
                continue  # a chroma of another skin
            out.append({"num": num, "name": "Default" if num == 0 else name})
        return out

    def splash(self, champion: str, skin: int | None = 0) -> Path | None:
        """Local JPG of a champion's splash art for a skin (for title cards).
        Chromas and unknown skins fall back to their base skin, then the default."""
        ver = self.version()
        if not ver:
            return None
        cid = self.champion_id(champion or "")
        if not cid or not re.fullmatch(r"[A-Za-z0-9]+", cid):
            return None
        try:
            skin = max(0, int(skin or 0))
        except (TypeError, ValueError):
            skin = 0
        tries = [self._base_skin(ver, cid, skin), 0] if skin else [0]
        for num in dict.fromkeys(tries):
            path = self.cache / "splash" / f"{cid}_{num}.jpg"
            if path.exists():
                return path
            data = self._fetch(f"{CDN}/cdn/img/champion/splash/{cid}_{num}.jpg", timeout=15)
            if data and data.startswith(b"\xff\xd8"):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
                return path
        return None

    def icon(self, kind: str, key: str) -> Path | None:
        """Local PNG for kind 'champion' (id or name), 'item' (id), 'spell'
        (e.g. SummonerFlash) or 'rune' (keystone or tree id)."""
        ver = self.version()
        if not ver:
            return None
        if kind == "champion":
            key = self.champion_id(key) or ""
        elif kind in ("item", "rune") and not key.isdigit():
            return None
        elif kind not in ("item", "spell", "rune"):
            return None
        if not re.fullmatch(r"[A-Za-z0-9]+", key):
            return None
        path = self.cache / ver / kind / f"{key}.png"
        if path.exists():
            return path
        if kind == "rune":
            rel = self._rune_paths(ver).get(key)
            data = self._fetch(f"{CDN}/cdn/img/{rel}") if rel else None
        else:
            data = self._fetch(f"{CDN}/cdn/{ver}/img/{kind}/{key}.png")
            if not data and kind == "item" and len(key) > 4:
                # mode variants (ARAM/Arena) use prefixed ids, e.g. 223069 -> 3069
                data = self._fetch(f"{CDN}/cdn/{ver}/img/item/{int(key) % 10000}.png")
        if not data:
            return None
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return path
