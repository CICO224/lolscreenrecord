"""Automatic updates from GitHub Releases.

Looks at the latest release of UPDATE_REPO for an asset named
Cicora-Setup-<version>.exe. If it's newer than this build, the app offers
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
    req = urllib.request.Request(url, headers={"User-Agent": "Cicora",
                                               "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        rel = json.load(r)
    latest = str(rel.get("tag_name", "")).lstrip("v")
    if not latest or _ver(latest) <= _ver(__version__):
        return None
    assets = rel.get("assets", [])  # releases also carry a CLIPCO-Setup copy for 1.18 and older
    asset = next((a for a in assets if re.fullmatch(r"Cicora-Setup-[\d.]+\.exe", a.get("name", ""))), None) \
        or next((a for a in assets if re.fullmatch(r"CLIPCO-Setup-[\d.]+\.exe", a.get("name", ""))), None)
    if not asset:
        return None
    digest = str(asset.get("digest") or "")  # GitHub publishes "sha256:<hex>" for release assets
    return {"version": latest, "url": asset["browser_download_url"],
            "sha256": digest.split(":", 1)[1].lower() if digest.startswith("sha256:") else None,
            "notes": (rel.get("body") or "")[:600]}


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
