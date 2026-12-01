"""Tiny localhost HTTP API + static UI for the app window."""

from __future__ import annotations

import ctypes
import json
import logging
import mimetypes
import os
import subprocess
import threading
import time
from ctypes import wintypes
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote, urlparse

from .engine import Engine
from .ffmpeg import NO_WINDOW

log = logging.getLogger(__name__)
UI_DIR = Path(__file__).resolve().parent / "ui"
PORT = int(os.environ.get("LOLREC_PORT", "47321"))  # override only for testing


def _explorer_windows() -> list[tuple[int, str]]:
    """Visible File Explorer windows as (hwnd, title)."""
    user32 = ctypes.windll.user32
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def collect(hwnd, _):
        cls = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(hwnd, cls, 64)
        if cls.value == "CabinetWClass" and user32.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(512)
            user32.GetWindowTextW(hwnd, title, 512)
            found.append((hwnd, title.value))
        return True

    user32.EnumWindows(collect, 0)
    return found


def _force_foreground(hwnd: int) -> None:
    """Bring a window to the front. Windows only lets the foreground process
    do that, so briefly attach to the foreground thread's input first."""
    user32, kernel32 = ctypes.windll.user32, ctypes.windll.kernel32
    user32.GetForegroundWindow.restype = wintypes.HWND
    if user32.IsIconic(hwnd):
        user32.ShowWindow(hwnd, 9)  # SW_RESTORE
    fg_thread = user32.GetWindowThreadProcessId(user32.GetForegroundWindow(), None)
    me = kernel32.GetCurrentThreadId()
    attached = bool(fg_thread and fg_thread != me and user32.AttachThreadInput(me, fg_thread, True))
    try:
        user32.BringWindowToTop(hwnd)
        user32.SetForegroundWindow(hwnd)
    finally:
        if attached:
            user32.AttachThreadInput(me, fg_thread, False)


def reveal(folder: Path, file: Path | None = None) -> None:
    """Open the folder in Explorer (selecting `file`) and bring it to the front."""
    before = {h for h, _ in _explorer_windows()}
    subprocess.Popen(["explorer", "/select,", str(file)] if file else ["explorer", str(folder)])

    def shows_folder(title: str) -> bool:
        # Windows 11 titles it "<folder> - File Explorer" (or the full path).
        base = title.split(" - ")[0].strip()
        return base in (folder.name, str(folder))

    def raise_when_ready():
        deadline = time.time() + 5
        while time.time() < deadline:
            wins = [h for h, t in _explorer_windows() if shows_folder(t)]
            new = [h for h in wins if h not in before]
            if new or (wins and time.time() > deadline - 4):  # reused window
                _force_foreground((new or wins)[0])
                return
            time.sleep(0.1)

    threading.Thread(target=raise_when_ready, daemon=True).start()


def pick_folder(initial: str) -> str | None:
    """Native folder picker (runs in a separate PowerShell so we stay dependency-free)."""
    script = (
        "Add-Type -AssemblyName System.Windows.Forms;"
        "$d = New-Object System.Windows.Forms.FolderBrowserDialog;"
        "$d.Description = 'Choose where LoL Recorder saves videos';"
        "$d.UseDescriptionForTitle = $true;"
        f"$d.SelectedPath = '{initial.replace(chr(39), chr(39) * 2)}';"
        "$f = New-Object System.Windows.Forms.Form -Property @{TopMost=$true};"
        "if ($d.ShowDialog($f) -eq 'OK') { [Console]::Out.Write($d.SelectedPath) }")
    r = subprocess.run(["powershell", "-NoProfile", "-STA", "-Command", script],
                       capture_output=True, text=True, creationflags=NO_WINDOW)
    return r.stdout.strip() or None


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

        def _deny(self):
            self._json({"error": "forbidden"}, 403)

        def _host_ok(self) -> bool:
            return self.headers.get("Host") in allowed_hosts  # blocks DNS rebinding

        def _file(self, path: Path, cache: bool = False):
            try:
                size = path.stat().st_size
                f = open(path, "rb")
            except OSError:
                return self._json({"error": "not found"}, 404)
            ctype = mimetypes.guess_type(path.name)[0] or "application/octet-stream"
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
        def do_GET(self):
            if not self._host_ok():
                return self._deny()
            path = unquote(urlparse(self.path).path)
            if path in ("/", "/index.html"):
                return self._file(UI_DIR / "index.html")
            if path.startswith("/ui/"):
                p = (UI_DIR / Path(path[4:]).name)
                return self._file(p, cache=True)
            if path == "/api/ping":
                return self._json({"app": "lolrec"})
            if path == "/api/state":
                return self._json(engine.state())
            if path == "/api/clips":
                return self._json(engine.library.items())
            if path == "/api/settings":
                return self._json({"settings": engine.settings.data, "options": engine.options()})
            if path.startswith("/media/"):
                p = engine.library.path(path[7:])
                return self._file(p) if p else self._json({"error": "not found"}, 404)
            if path.startswith("/thumb/"):
                p = engine.library.thumbs / Path(path[7:]).name
                return self._file(p, cache=True)
            self._json({"error": "not found"}, 404)

        def do_POST(self):
            # Custom header => browsers must preflight cross-site requests,
            # which we never approve, so other websites can't drive the app.
            if not self._host_ok() or self.headers.get("X-LolRec") != "1":
                return self._deny()
            length = int(self.headers.get("Content-Length") or 0)
            try:
                body = json.loads(self.rfile.read(length) or b"{}")
            except ValueError:
                body = {}
            path = urlparse(self.path).path

            if path == "/api/settings":
                applied = engine.apply_settings(body)
                return self._json({"applied": applied, "settings": engine.settings.data,
                                   "options": engine.options()})
            if path == "/api/clip/save":
                return self._json({"ok": engine.save_manual()})
            if path == "/api/clip/delete":
                engine.library.delete(str(body.get("id", "")))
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
                chosen = pick_folder(str(engine.settings.output_dir))
                if chosen:
                    engine.apply_settings({"output_dir": chosen})
                return self._json({"settings": engine.settings.data})
            if path == "/api/quit":
                self._json({"ok": True})
                threading.Thread(target=on_quit, daemon=True).start()
                return
            self._json({"error": "not found"}, 404)

    return Handler


def serve(engine: Engine, on_quit) -> ThreadingHTTPServer:
    server = ThreadingHTTPServer(("127.0.0.1", PORT), make_handler(engine, on_quit))
    server.daemon_threads = True
    return server
