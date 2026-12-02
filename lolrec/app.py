"""Desktop app entry point.

One lightweight background process (~20 MB) with a tray icon. The UI is a
chromeless Microsoft Edge app window pointed at the local server; closing it
frees all UI memory while the app keeps running in the tray. Launching the
app again just brings the window back.
"""

from __future__ import annotations

import argparse
import json
import logging
import logging.handlers
import os
import subprocess
import sys
import threading
import urllib.request
from pathlib import Path

from .engine import Engine
from .settings import APP_NAME, DATA_DIR, Settings
from .server import PORT, UI_DIR, serve
from .winutil import force_foreground, reveal, set_app_id, single_instance_mutex, top_windows

URL = f"http://127.0.0.1:{PORT}/"
APP_ID = "Clipco.App"
MUTEX = "ClipcoSingleInstance"  # also used by the installer (AppMutex)


def app_icon() -> Path:
    if getattr(sys, "frozen", False):
        return Path(sys.executable).with_name("icon.ico")
    return Path(__file__).resolve().parent.parent / "assets" / "icon.ico"


def find_edge() -> str | None:
    candidates = [
        Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / r"Microsoft\Edge\Application\msedge.exe",
        Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / r"Microsoft\Edge\Application\msedge.exe",
        Path(os.environ.get("LOCALAPPDATA", "")) / r"Microsoft\Edge\Application\msedge.exe",
    ]
    return next((str(p) for p in candidates if p.exists()), None)


def existing_window() -> int | None:
    for hwnd, cls, title in top_windows():
        # CLIPCO's own window (WinForms) or the Edge fallback window
        if title == APP_NAME and (cls.startswith("WindowsForms") or cls == "Chrome_WidgetWin_1"):
            return hwnd
    return None


def _window_command(page: str) -> list[str] | None:
    """Command that opens CLIPCO's own frameless window, or None to use Edge."""
    if getattr(sys, "frozen", False):
        return [sys.executable, "--window", page]
    from . import window
    if window.available():
        exe = Path(sys.executable)
        pyw = exe.with_name("pythonw.exe")
        return [str(pyw if pyw.exists() else exe), "-m", "lolrec", "--window", page]
    return None


def open_window(page: str = "") -> None:
    """Focus the app window if it's open, otherwise open it."""
    hwnd = existing_window()
    if hwnd:
        if page:
            try:
                req = urllib.request.Request(URL + "api/navigate", data=json.dumps({"page": page}).encode(),
                                             headers={"X-LolRec": "1", "Content-Type": "application/json"})
                urllib.request.urlopen(req, timeout=2).close()
            except OSError:
                pass
        force_foreground(hwnd)
        return
    url = URL + (f"#{page}" if page else "")
    cmd = _window_command(page)
    if cmd:
        subprocess.Popen(cmd, cwd=str(Path(__file__).resolve().parent.parent),
                         creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        return
    edge = find_edge()
    if not edge:
        import webbrowser
        webbrowser.open(url)
        return
    profile = DATA_DIR / "window"
    subprocess.Popen([
        edge, f"--app={url}", f"--user-data-dir={profile}", "--window-size=1120,760",
        "--no-first-run", "--no-default-browser-check", "--disable-extensions",
        "--disable-sync", "--disable-background-networking", "--disable-component-update",
        "--disable-default-apps", "--disable-features=Translate,msEdgeSidebarV2,msUndersideButton,"
        "EdgeCollections,msShoppingExp,msEdgeShoppingUI,HubsSidebar",
    ], creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))


def already_running() -> bool:
    try:
        with urllib.request.urlopen(URL + "api/ping", timeout=1) as r:
            return json.load(r).get("app") == "lolrec"
    except (OSError, ValueError):
        return False


def setup_logging() -> None:
    DATA_DIR.mkdir(parents=True, exist_ok=True)
    handler = logging.handlers.RotatingFileHandler(DATA_DIR / "app.log", maxBytes=1_000_000,
                                                   backupCount=1, encoding="utf-8")
    logging.basicConfig(level=logging.INFO, handlers=[handler],
                        format="%(asctime)s %(levelname)s %(name)s: %(message)s")


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog=APP_NAME)
    parser.add_argument("--background", action="store_true",
                        help="start in the tray without opening the window (used at login)")
    parser.add_argument("--no-tray", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--window", nargs="?", const="", default=None, help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    set_app_id(APP_ID)
    if args.window is not None:  # the UI process: just the window, talking to the main process
        from . import window
        try:
            st = Settings()
            look = st["appearance"]
            if not st["window_gpu"]:  # Settings › General › Graphics acceleration off: draw on the CPU
                os.environ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--disable-gpu --disable-gpu-compositing"
        except Exception:  # noqa: BLE001
            look = "auto"
        window.run(URL + (f"#{args.window}" if args.window else ""), DATA_DIR / "webview", look,
                   **window.test_position())
        return
    if already_running():
        if not args.background:
            open_window()
        return

    _mutex = single_instance_mutex(MUTEX)  # noqa: F841 -- held for the process lifetime
    setup_logging()
    logging.info("starting %s", APP_NAME)
    engine = Engine(Settings())
    tray = None

    def quit_app():
        logging.info("quitting")
        try:
            hwnd = existing_window()  # the window runs in its own process: close it too
            if hwnd:
                import ctypes
                ctypes.windll.user32.PostMessageW(hwnd, 0x0010, 0, 0)  # WM_CLOSE
            engine.shutdown()
            if tray:
                tray.stop()
        finally:
            os._exit(0)

    server = serve(engine, quit_app)
    threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 1.0},
                     daemon=True, name="http").start()
    engine.start()
    if not args.background:
        open_window()

    if args.no_tray:
        threading.Event().wait()
        return
    from .tray import Tray
    tray = Tray(UI_DIR, app_icon(), engine, {
        "open": open_window,
        "folder": lambda: (engine.settings.output_dir.mkdir(parents=True, exist_ok=True),
                           reveal(engine.settings.output_dir)),
        "quit": quit_app,
    })
    engine.notify_hook = tray.notify
    engine.quit_hook = quit_app
    try:
        tray.run()  # message loop on the main thread
    except KeyboardInterrupt:
        pass
    quit_app()


if __name__ == "__main__":
    main(sys.argv[1:])
