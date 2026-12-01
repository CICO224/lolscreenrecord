"""Desktop app entry point.

The recorder runs as one lightweight background process (~20 MB). The UI is
a chromeless Microsoft Edge app window pointed at the local server; closing
the window frees all UI memory while recording continues. Launching the app
again just reopens the window.
"""

from __future__ import annotations

import argparse
import json
import logging
import logging.handlers
import os
import subprocess
import sys
import urllib.request
from pathlib import Path

from .engine import Engine
from .settings import APP_NAME, DATA_DIR, Settings
from .server import PORT, serve

URL = f"http://127.0.0.1:{PORT}/"


def find_edge() -> str | None:
    candidates = [
        Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / r"Microsoft\Edge\Application\msedge.exe",
        Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / r"Microsoft\Edge\Application\msedge.exe",
        Path(os.environ.get("LOCALAPPDATA", "")) / r"Microsoft\Edge\Application\msedge.exe",
    ]
    return next((str(p) for p in candidates if p.exists()), None)


def open_window() -> None:
    edge = find_edge()
    if not edge:
        import webbrowser
        webbrowser.open(URL)
        return
    profile = DATA_DIR / "window"
    subprocess.Popen([
        edge, f"--app={URL}", f"--user-data-dir={profile}", "--window-size=1120,760",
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
                        help="start without opening the window (used at login)")
    args = parser.parse_args(argv)

    if already_running():
        if not args.background:
            open_window()
        return

    setup_logging()
    logging.info("starting %s", APP_NAME)
    engine = Engine(Settings())

    def quit_app():
        logging.info("quitting")
        try:
            engine.shutdown()
        finally:
            os._exit(0)

    server = serve(engine, quit_app)
    engine.start()
    if not args.background:
        open_window()
    try:
        server.serve_forever(poll_interval=1.0)
    except KeyboardInterrupt:
        quit_app()


if __name__ == "__main__":
    main(sys.argv[1:])
