"""LoL Recorder.

    python -m lolrec                # open the app
    python -m lolrec --background   # start hidden (records games, no window)
    python -m lolrec events         # just print the live kill feed in the terminal
"""

from __future__ import annotations

import sys
import time

from .api import CONNECTED, DISCONNECTED, LiveClient, describe, watch_events


def kill_feed(argv: list[str]) -> None:
    url = argv[argv.index("--api-url") + 1] if "--api-url" in argv else None
    client = LiveClient(url) if url else LiveClient()
    show_all = "--all" in argv

    def log(msg: str) -> None:
        print(f"{time.strftime('%H:%M:%S')} {msg}", flush=True)

    log("Waiting for a game (Live Client API on port 2999)...")
    me = None
    try:
        for event in watch_events(client):
            name = event["EventName"]
            if name == CONNECTED:
                me = event["ActivePlayer"]
                log(f"Game found. You are: {me} (skipped {event['SkippedEvents']} earlier events)")
            elif name == DISCONNECTED:
                log("Game ended / client closed. Waiting for the next game...")
            elif show_all:
                log(f"{name}: {event}")
            elif line := describe(event, me):
                log(line)
    except KeyboardInterrupt:
        log("Stopped.")


if __name__ == "__main__":
    args = sys.argv[1:]
    if args and args[0] == "events":
        kill_feed(args[1:])
    else:
        from .app import main
        main(args)
