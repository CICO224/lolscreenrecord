"""Tiny localhost HTTP API + static UI for the app window."""

from __future__ import annotations

import json
import logging
import math
import mimetypes
import os
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlparse

from .engine import Engine
from .ffmpeg import NO_WINDOW
from . import __version__, updater
import re
from .riot import opgg_url
from .settings import APP_NAME
from .winutil import pick_file, pick_folder, reveal

log = logging.getLogger(__name__)
UI_TYPES = {".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
            ".html": "text/html; charset=utf-8", ".svg": "image/svg+xml"}
UI_DIR = Path(__file__).resolve().parent / "ui"
PORT = int(os.environ.get("LOLREC_PORT", "47321"))  # override only for testing


def _batch(value) -> tuple[int, int] | None:
    """[i, n] for video i of n in a one-by-one export, else None."""
    if (isinstance(value, list) and len(value) == 2 and all(type(x) is int for x in value)
            and 1 <= value[0] <= value[1] <= 500):
        return value[0], value[1]
    return None


def make_handler(engine: Engine, on_quit):
    allowed_hosts = {f"127.0.0.1:{PORT}", f"localhost:{PORT}"}

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        # -- helpers -----------------------------------------------------------
        def _json(self, data, status=200):
            body = json.dumps(data).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

        def _page(self):
            """index.html with the chosen theme/accent applied up front (no flash)."""
            html = (UI_DIR / "index.html").read_text(encoding="utf-8")
            look = engine.settings
            attrs = ""
            if look["appearance"] in ("light", "dark"):
                attrs += f' data-theme="{look["appearance"]}"'
            accent = look["accent"]
            if re.fullmatch(r"#[0-9a-fA-F]{6}", accent):
                r, g, b = (int(accent[i:i + 2], 16) for i in (1, 3, 5))
                dark_text = 0.2126 * r + 0.7152 * g + 0.0722 * b > 165
                attrs += (f' data-accent="custom" style="--accent:{accent};'
                          f'--on-accent:{"#1d1d1f" if dark_text else "#ffffff"}"')
            elif accent != "blue":
                attrs += f' data-accent="{accent}"'
            style = look["ui_style"] or look["window_controls"]
            attrs += f' data-style="{"windows" if style == "windows" else "mac"}"'
            if look["window_controls"] == "windows":
                attrs += ' class="winctl"'
            html = html.replace('<html lang="en">', f'<html lang="en"{attrs}>', 1)
            # version every /ui/ asset URL so windows never show a stale icon after updates
            html = re.sub(r"""(["'(])/ui/([\w.-]+)""", lambda m: f"{m[1]}/ui/{m[2]}?v={__version__}", html)
            body = html.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-cache")
            self.end_headers()
            self.wfile.write(body)

        def _deny(self):
            self._json({"error": "forbidden"}, 403)

        def _host_ok(self) -> bool:
            if self.headers.get("Host") not in allowed_hosts:  # blocks DNS rebinding
                return False
            # Browsers label requests made by other websites; refuse them all, so no
            # web page can read clips, embed them, or call the API.
            return self.headers.get("Sec-Fetch-Site", "none") in ("same-origin", "none")

        def _file(self, path: Path, cache: bool = False):
            try:
                size = path.stat().st_size
                f = open(path, "rb")
            except OSError:
                return self._json({"error": "not found"}, 404)
            # The UI's own scripts and styles get exact types (Windows' registry can map .js
            # to text/plain), always UTF-8; everything else goes by extension.
            ctype = UI_TYPES.get(path.suffix.lower()) or mimetypes.guess_type(path.name)[0] or "application/octet-stream"
            start, end = 0, size - 1
            rng = self.headers.get("Range")
            with f:
                if rng and rng.startswith("bytes="):
                    a, _, b = rng[6:].split(",")[0].partition("-")
                    try:
                        if a:
                            start = int(a)
                            end = min(int(b), size - 1) if b else size - 1
                        else:
                            start = max(0, size - int(b))
                    except ValueError:
                        pass
                    if start > end:
                        self.send_response(416)
                        self.send_header("Content-Range", f"bytes */{size}")
                        self.send_header("Content-Length", "0")
                        self.end_headers()
                        return
                    self.send_response(206)
                    self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
                else:
                    self.send_response(200)
                self.send_header("Content-Type", ctype)
                self.send_header("Accept-Ranges", "bytes")
                self.send_header("Content-Length", str(end - start + 1))
                self.send_header("Cache-Control", "max-age=86400" if cache else "no-cache")
                self.end_headers()
                f.seek(start)
                remaining = end - start + 1
                try:
                    while remaining > 0:
                        chunk = f.read(min(256 * 1024, remaining))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        remaining -= len(chunk)
                except (ConnectionError, OSError):
                    pass

        # -- routes ------------------------------------------------------------
        # A bad request must never take the server down or leave the page hanging:
        # anything unexpected is logged and answered with a plain error.
        def do_GET(self):
            self._safely(self._do_get)

        def do_POST(self):
            self._safely(self._do_post)

        def _safely(self, fn):
            try:
                fn()
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass  # the page went away mid-answer
            except Exception:  # noqa: BLE001
                log.exception("request %s %s failed", self.command, self.path[:200])
                try:
                    self._json({"error": "server error"}, 500)
                except OSError:
                    pass

        def _do_get(self):
            if not self._host_ok():
                return self._deny()
            path = unquote(urlparse(self.path).path)
            if path in ("/", "/index.html"):
                return self._page()
            if path.startswith("/ui/"):
                p = (UI_DIR / Path(path[4:]).name)
                return self._file(p)  # no-cache: always revalidate (assets are tiny)
            if path == "/api/ping":
                return self._json({"app": "lolrec"})
            if path == "/api/state":
                return self._json(engine.state())
            if path == "/api/folders":
                return self._json(engine.library.folders())
            if path == "/api/music":
                return self._json(engine.music())
            if path == "/api/clips":
                return self._json(engine.library.items())
            if path == "/api/games":
                return self._json(engine.library.games())
            if path == "/api/review":  # /api/review?game=<key>: kills and objectives for the timeline
                game = (parse_qs(urlparse(self.path).query).get("game") or [""])[0]
                return self._json(engine.review(game))
            if path == "/api/storage":
                return self._json(engine.storage())
            if path == "/api/settings":
                return self._json({"settings": engine.settings.data, "options": engine.options()})
            if path.startswith("/media/"):
                p = engine.library.path(path[7:])
                return self._file(p) if p else self._json({"error": "not found"}, 404)
            if path.startswith("/music/"):  # preview a highlight-video track
                p = engine.music_path(path[7:])
                return self._file(p) if p else self._json({"error": "not found"}, 404)
            if path.startswith("/skins/"):  # /skins/<champion>: skins for the title-card picker
                return self._json(engine.ddragon.skins(path[7:]))
            if path.startswith("/splash/"):  # /splash/<champion>/<skin>.jpg
                parts = path.split("/")
                try:
                    p = engine.ddragon.splash(parts[2], int(parts[3].removesuffix(".jpg"))) if len(parts) == 4 else None
                except ValueError:
                    p = None
                return self._file(p, cache=True) if p else self._json({"error": "not found"}, 404)
            if path.startswith("/thumb/"):
                p = engine.library.thumbs / Path(path[7:]).name
                return self._file(p, cache=True)
            if path.startswith("/frame/"):  # /frame/<game key>/<seconds>.jpg (editor stills)
                parts = path.split("/")
                try:
                    p = engine.frame(parts[2], float(parts[3].removesuffix(".jpg"))) if len(parts) == 4 else None
                except ValueError:
                    p = None
                return self._file(p, cache=True) if p else self._json({"error": "not found"}, 404)
            if path.startswith("/ddragon/"):  # /ddragon/champion/Ahri, /ddragon/item/3157
                parts = path.split("/")
                p = engine.ddragon.icon(parts[2], parts[3]) if len(parts) == 4 else None
                return self._file(p, cache=True) if p else self._json({"error": "not found"}, 404)
            self._json({"error": "not found"}, 404)

        def _do_post(self):
            # Custom header => browsers must preflight cross-site requests,
            # which we never approve, so other websites can't drive the app.
            if not self._host_ok() or self.headers.get("X-LolRec") != "1":
                return self._deny()
            try:
                length = int(self.headers.get("Content-Length") or 0)
            except ValueError:
                length = -1
            if not 0 <= length <= 1_000_000:  # API bodies are tiny; refuse anything else
                return self._json({"error": "bad request"}, 413)
            try:
                body = json.loads(self.rfile.read(length) or b"{}")
            except ValueError:
                body = {}
            if not isinstance(body, dict):
                body = {}
            path = urlparse(self.path).path

            if path == "/api/settings":
                applied = engine.apply_settings(body)
                return self._json({"applied": applied, "settings": engine.settings.data,
                                   "options": engine.options()})
            if path == "/api/open-link":  # fixed project links only
                from . import UPDATE_REPO
                base = f"https://github.com/{UPDATE_REPO or 'CICO224/lolscreenrecord'}"
                url = {"repo": base, "releases": f"{base}/releases", "issues": f"{base}/issues",
                       "license": f"{base}/blob/main/LICENSE"}.get(str(body.get("which", "")))
                if url:
                    os.startfile(url)  # noqa: S606
                return self._json({"ok": bool(url)})
            if path == "/api/game/keep":
                return self._json({"ok": engine.keep_game(str(body.get("game", "")), bool(body.get("keep")))})
            if path == "/api/moments":
                moments = body.get("moments") if isinstance(body.get("moments"), list) else []
                return self._json({"ok": engine.update_moments(str(body.get("game", "")), moments)})
            if path == "/api/highlights":
                ranges = body.get("ranges") if isinstance(body.get("ranges"), list) else []
                return self._json({"ok": engine.export_highlights(
                    str(body.get("game", "")), ranges, bool(body.get("intro")), str(body.get("title") or ""),
                    body.get("music") if isinstance(body.get("music"), dict) else None,
                    float(body["vertical"]) if isinstance(body.get("vertical"), (int, float))
                    and math.isfinite(body["vertical"]) else None,
                    str(body.get("mode") or ""), bool(body.get("rank")), _batch(body.get("batch")))})
            if path == "/api/hotkey/pause":
                engine.pause_hotkey(bool(body.get("paused")))
                return self._json({"ok": True})
            if path == "/api/rank":
                return self._json({"rank": engine.rank(str(body.get("game", "")))})
            if path == "/api/loudness":
                ranges = body.get("ranges") if isinstance(body.get("ranges"), list) else []
                return self._json({"db": engine.loudness(str(body.get("game", "")), ranges)})
            if path == "/api/music/add":
                chosen = pick_file("Choose a song for your highlight videos",
                                   [("Music", "*.mp3;*.m4a;*.aac;*.wav;*.ogg;*.opus;*.flac")], owner_title=APP_NAME)
                added = engine.add_music(chosen) if chosen else None
                return self._json({"ok": bool(added), "id": added, "cancelled": not chosen, "music": engine.music()})
            if path == "/api/music/remove":
                return self._json({"ok": engine.remove_music(str(body.get("id", ""))), "music": engine.music()})
            if path == "/api/open-profile":
                # the URL is built here (op.gg only); the page can't open arbitrary links
                url = opgg_url(str(body.get("region") or engine.region()), str(body.get("name", "")),
                               str(body.get("tag", "")))
                if url:
                    os.startfile(url)  # noqa: S606 -- default browser
                return self._json({"ok": bool(url)})
            if path == "/api/folders":
                ok = engine.library.edit_folder(str(body.get("action", "")), str(body.get("name", "")),
                                                str(body.get("new", "")))
                return self._json({"ok": ok, "folders": engine.library.folders()})
            if path == "/api/game/skin":
                try:
                    skin = max(0, int(body.get("skin", 0)))
                except (TypeError, ValueError):
                    return self._json({"ok": False})
                key = str(body.get("game", ""))
                ok = any(g.get("key") == key for g in engine.library.games_all())
                if ok:
                    engine.library.set_game(key, skin_id=skin, skin_chosen=True)
                return self._json({"ok": ok})
            if path == "/api/clip/folder":
                ids = [str(i) for i in body.get("ids", []) if isinstance(i, str)][:500]
                return self._json({"ok": engine.library.set_folder(ids, str(body.get("folder") or ""))})
            if path == "/api/clip/edit":
                key = engine.clip_project(str(body.get("id", "")))
                return self._json({"ok": bool(key), "game": key})
            if path == "/api/clip/favorite":
                engine.set_favorite(str(body.get("id", "")), bool(body.get("fav")))
                return self._json({"ok": True})
            if path == "/api/clip/trim":
                try:
                    ok = engine.trim_clip(str(body.get("id", "")), float(body["start"]), float(body["end"]))
                except (KeyError, TypeError, ValueError):
                    ok = False
                return self._json({"ok": ok})
            if path == "/api/clip/export":
                try:
                    focus = float(body.get("focus", 0.5))
                except (TypeError, ValueError):
                    focus = 0.5
                return self._json({"ok": engine.export_clip(str(body.get("id", "")),
                                                            str(body.get("preset", "")), focus)})
            if path == "/api/clip/upload":
                return self._json({"ok": engine.upload_clip(str(body.get("id", "")))})
            if path == "/api/reel":
                ids = [str(i) for i in body.get("ids", []) if isinstance(i, str)]
                return self._json({"ok": engine.custom_reel(str(body.get("game") or ""), ids,
                                                            bool(body.get("intro")))})
            if path == "/api/storage/clean":
                return self._json({"removed": engine.clean(str(body.get("what", "")))})
            if path == "/api/update/check":
                return self._json({"update": engine.check_update(),
                                   "enabled": bool(updater.feed_url())})
            if path == "/api/update/install":
                return self._json({"ok": engine.install_update(on_quit)})
            if path == "/api/navigate":
                engine.navigate(str(body.get("page", "")))
                return self._json({"ok": True})
            if path == "/api/smart/make":  # the Smart clipper's video for a past game, on demand
                return self._json({"ok": engine.smart_video_now(str(body.get("game", "")))})
            if path == "/api/weekly":
                return self._json({"ok": engine.make_weekly()})
            if path == "/api/taste/reset":
                engine.taste.reset()
                return self._json({"ok": True})
            if path == "/api/clip/save":
                return self._json({"ok": engine.save_manual()})
            if path == "/api/clip/delete":
                engine.delete_clip(str(body.get("id", "")))
                return self._json({"ok": True})
            if path == "/api/clip/rename":
                engine.library.rename(str(body.get("id", "")), str(body.get("title", "")))
                return self._json({"ok": True})
            if path == "/api/reveal":
                p = engine.library.path(str(body.get("id", ""))) if body.get("id") else None
                engine.settings.output_dir.mkdir(parents=True, exist_ok=True)
                reveal(engine.settings.output_dir, p)
                return self._json({"ok": True})
            if path == "/api/pick-folder":
                chosen = pick_folder(str(engine.settings.output_dir),
                                     "Choose where CLIPCO saves your clips", owner_title=APP_NAME)
                return self._json({"chosen": chosen, "current": str(engine.settings.output_dir)})
            if path == "/api/output-folder":
                ok = engine.change_output(str(body.get("path", "")), bool(body.get("move")))
                return self._json({"ok": ok, "settings": engine.settings.data})
            if path == "/api/quit":
                self._json({"ok": True})
                threading.Thread(target=on_quit, daemon=True).start()
                return
            self._json({"error": "not found"}, 404)

    return Handler


def serve(engine: Engine, on_quit) -> ThreadingHTTPServer:
    class Server(ThreadingHTTPServer):
        def handle_error(self, request, client_address):
            import sys
            if not isinstance(sys.exc_info()[1], ConnectionError):  # window closed mid-request
                log.exception("request from %s failed", client_address)

    server = Server(("127.0.0.1", PORT), make_handler(engine, on_quit))
    server.daemon_threads = True
    return server
