"""Automatic updates from GitHub Releases.

Looks at the latest release of UPDATE_REPO for an asset named
CLIPCO-Setup-<version>.exe. If it's newer than this build, the app offers
to install it: the installer is downloaded, run silently, and CLIPCO
restarts itself afterwards (see installer/CLIPCO.iss, /UPDATE=1).
"""

from __future__ import annotations

import json
import logging
import os
import re
import subprocess
import urllib.request
from pathlib import Path

from . import UPDATE_REPO, __version__

log = logging.getLogger(__name__)


def feed_url() -> str | None:
    override = os.environ.get("CLIPCO_UPDATE_URL")
    if override:
        return override
    return f"https://api.github.com/repos/{UPDATE_REPO}/releases/latest" if UPDATE_REPO else None


def _ver(v: str) -> tuple:
    return tuple(int(x) for x in re.findall(r"\d+", v)[:3])


def check() -> dict | None:
    """{'version', 'url', 'notes'} if a newer version is published, else None."""
    url = feed_url()
    if not url:
        return None
    req = urllib.request.Request(url, headers={"User-Agent": "CLIPCO",
                                               "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        rel = json.load(r)
    latest = str(rel.get("tag_name", "")).lstrip("v")
    if not latest or _ver(latest) <= _ver(__version__):
        return None
    asset = next((a for a in rel.get("assets", [])
                  if re.fullmatch(r"CLIPCO-Setup-[\d.]+\.exe", a.get("name", ""))), None)
    if not asset:
        return None
    return {"version": latest, "url": asset["browser_download_url"],
            "notes": (rel.get("body") or "")[:600]}


def download_and_launch(info: dict, folder: Path) -> None:
    """Download the installer and start it; the caller then quits the app."""
    folder.mkdir(parents=True, exist_ok=True)
    target = folder / f"CLIPCO-Setup-{info['version']}.exe"
    req = urllib.request.Request(info["url"], headers={"User-Agent": "CLIPCO"})
    with urllib.request.urlopen(req, timeout=600) as r, open(target, "wb") as f:
        while chunk := r.read(1 << 20):
            f.write(chunk)
    subprocess.Popen([str(target), "/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"],
                     creationflags=getattr(subprocess, "DETACHED_PROCESS", 0))
