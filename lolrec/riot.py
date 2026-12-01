"""Region detection and op.gg profile links."""

from __future__ import annotations

import json
import os
import re
from pathlib import Path
from urllib.parse import quote

# League platform id (from the client config) -> op.gg region slug
PLATFORMS = {
    "NA1": "na", "NA": "na", "EUW1": "euw", "EUW": "euw", "EUN1": "eune", "EUNE": "eune",
    "KR": "kr", "JP1": "jp", "JP": "jp", "BR1": "br", "BR": "br", "LA1": "lan", "LAN": "lan",
    "LA2": "las", "LAS": "las", "OC1": "oce", "OCE": "oce", "TR1": "tr", "TR": "tr", "RU": "ru",
    "PH2": "ph", "SG2": "sg", "TH2": "th", "TW2": "tw", "VN2": "vn", "ME1": "me",
}
REGION_NAMES = {
    "na": "North America", "euw": "Europe West", "eune": "Europe Nordic & East", "kr": "Korea",
    "jp": "Japan", "br": "Brazil", "lan": "Latin America North", "las": "Latin America South",
    "oce": "Oceania", "tr": "Türkiye", "ru": "Russia", "ph": "Philippines", "sg": "Singapore, Malaysia & Indonesia",
    "th": "Thailand", "tw": "Taiwan, Hong Kong & Macao", "vn": "Vietnam", "me": "Middle East",
}


def _league_dirs() -> list[Path]:
    dirs = []
    installs = Path(os.environ.get("ProgramData", r"C:\ProgramData")) / "Riot Games" / "RiotClientInstalls.json"
    try:
        data = json.loads(installs.read_text(encoding="utf-8"))
        dirs += [Path(p) for p in (data.get("associated_client") or {}) if "league" in p.lower()]
    except (OSError, ValueError):
        pass
    dirs += [Path(d) / "Riot Games" / "League of Legends" for d in ("C:\\", "D:\\", "E:\\")]
    return dirs


def detect_region() -> str | None:
    """op.gg region slug for this PC's League account (from the client config)."""
    for d in _league_dirs():
        cfg = d / "Config" / "LeagueClientSettings.yaml"
        try:
            text = cfg.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        m = re.search(r'^\s*region:\s*"?([A-Za-z0-9]+)"?', text, re.M)
        if m and m[1].upper() in PLATFORMS:
            return PLATFORMS[m[1].upper()]
    return None


def opgg_url(region: str, name: str, tag: str) -> str | None:
    """https://op.gg/lol/summoners/<region>/<name>-<tag>, or None if incomplete."""
    if region not in REGION_NAMES or not name or not tag:
        return None
    return f"https://op.gg/lol/summoners/{region}/{quote(name, safe='')}-{quote(tag, safe='')}"
