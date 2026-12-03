"""Automatic updates from GitHub Releases.

Looks at the latest release of UPDATE_REPO (or, on the beta channel, the newest pre-release too)
for an asset named Cicora-Setup-<version>.exe. If it's newer than this build, the app offers
to install it: the installer is downloaded, run silently, and Cicora
restarts itself afterwards (see installer/Cicora.iss, /UPDATE=1).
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


def feed_url(channel: str = "stable") -> str | None:
    """Stable: the latest release. Beta: the newest few, pre-releases (betas) included."""
    override = os.environ.get("CLIPCO_UPDATE_URL")
    if override:
        return override
    if not UPDATE_REPO:
        return None
    base = f"https://api.github.com/repos/{UPDATE_REPO}/releases"
    return f"{base}?per_page=15" if channel == "beta" else f"{base}/latest"


def _ver(v: str) -> tuple:
    """Comparable version: "1.20.0-beta.2" < "1.20.0-beta.3" < "1.20.0" < "1.20.1"."""
    m = re.match(r"v?(\d+)\.(\d+)\.(\d+)(?:-beta\.?(\d+))?", str(v).strip())
    if not m:
        return tuple(int(x) for x in re.findall(r"\d+", str(v))[:3]) + (1, 0)
    a, b, c, beta = m.groups()
    return int(a), int(b), int(c), 0 if beta else 1, int(beta or 0)


def is_beta(v: str = __version__) -> bool:
    return "-beta" in str(v)


SETUP_NAMES = (r"Cicora-Setup-[\d.]+(?:-beta\.\d+)?\.exe",
               r"CLIPCO-Setup-[\d.]+(?:-beta\.\d+)?\.exe")  # releases also carry a CLIPCO copy for 1.18 and older


def check(channel: str = "stable") -> dict | None:
    """{'version', 'url', 'notes', 'beta'} if a newer version is published on this channel, else None."""
    url = feed_url(channel)
    if not url:
        return None
    req = urllib.request.Request(url, headers={"User-Agent": "Cicora",
                                               "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        data = json.load(r)
    releases = [x for x in (data if isinstance(data, list) else [data]) if isinstance(x, dict) and not x.get("draft")]
    if channel != "beta":
        releases = [x for x in releases if not x.get("prerelease")]
    for rel in sorted(releases, key=lambda x: _ver(str(x.get("tag_name", ""))), reverse=True):
        latest = str(rel.get("tag_name", "")).lstrip("v")
        if not latest or _ver(latest) <= _ver(__version__):
            return None
        assets = rel.get("assets", [])
        asset = next((a for pat in SETUP_NAMES for a in assets if re.fullmatch(pat, a.get("name", ""))), None)
        if not asset:
            continue  # still building: try the next one down
        digest = str(asset.get("digest") or "")  # GitHub publishes "sha256:<hex>" for release assets
        return {"version": latest, "url": asset["browser_download_url"], "beta": is_beta(latest),
                "sha256": digest.split(":", 1)[1].lower() if digest.startswith("sha256:") else None,
                "notes": (rel.get("body") or "")[:600]}
    return None


TRUSTED_HOSTS = ("github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com")


def _trusted(url: str) -> bool:
    from urllib.parse import urlparse
    u = urlparse(url)
    return u.scheme == "https" and u.hostname in TRUSTED_HOSTS


def download_and_launch(info: dict, folder: Path, progress=None) -> None:
    """Download the installer and start it; the caller then quits the app.
    `progress(done_bytes, total_bytes_or_None)` is called as it downloads."""
    import hashlib
    if not _trusted(info["url"]) and not os.environ.get("CLIPCO_UPDATE_URL"):
        raise ValueError(f"refusing to download an update from {info['url']}")
    folder.mkdir(parents=True, exist_ok=True)
    target = folder / f"Cicora-Setup-{info['version']}.exe"
    req = urllib.request.Request(info["url"], headers={"User-Agent": "Cicora"})
    h = hashlib.sha256()
    with urllib.request.urlopen(req, timeout=600) as r, open(target, "wb") as f:
        if not _trusted(r.geturl()) and not os.environ.get("CLIPCO_UPDATE_URL"):  # after redirects
            raise ValueError(f"update redirected to an untrusted host: {r.geturl()}")
        try:
            total = int(r.headers.get("Content-Length") or 0) or None
        except ValueError:
            total = None
        done = 0
        if progress:
            progress(0, total)
        while chunk := r.read(1 << 18):
            f.write(chunk)
            h.update(chunk)
            done += len(chunk)
            if progress:
                progress(done, total)
    if info.get("sha256") and h.hexdigest() != info["sha256"]:
        target.unlink(missing_ok=True)
        raise ValueError("the downloaded update doesn't match its published checksum")
    subprocess.Popen([str(target), "/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"],
                     creationflags=getattr(subprocess, "DETACHED_PROCESS", 0))
