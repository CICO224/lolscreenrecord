"""lolrec -- League of Legends kill feed, recorder and replay clipper.

    python -m lolrec events            # step 1: print live kill events
    python -m lolrec record            # step 2: record every game to a file
    python -m lolrec replay            # step 3: auto-clip your kills from a replay buffer
"""

from __future__ import annotations

import argparse
import time
from pathlib import Path

from .api import CONNECTED, DEFAULT_BASE_URL, DISCONNECTED, LiveClient, describe, same_player, watch_events
from .ffmpeg import CaptureSettings, GameRecorder, require_ffmpeg
from .replay import ClipScheduler, ReplayBuffer


def log(msg: str) -> None:
    print(f"{time.strftime('%H:%M:%S')} {msg}", flush=True)


def cmd_events(args, client: LiveClient) -> None:
    log("Waiting for a game (Live Client API on port 2999)...")
    me = None
    for event in watch_events(client, args.poll):
        name = event["EventName"]
        if name == CONNECTED:
            me = event["ActivePlayer"]
            log(f"Game found. You are: {me} (skipped {event['SkippedEvents']} earlier events)")
        elif name == DISCONNECTED:
            log("Game ended / client closed. Waiting for the next game...")
        elif args.all:
            log(f"{name}: {event}")
        elif line := describe(event, me):
            log(line)


def capture_settings(args) -> CaptureSettings:
    return CaptureSettings(fps=args.fps, source=args.source, encoder=args.encoder,
                           quality=args.quality, audio_device=args.audio_device,
                           ffmpeg=require_ffmpeg(args.ffmpeg))


def cmd_record(args, client: LiveClient) -> None:
    recorder = GameRecorder(capture_settings(args), Path(args.out))
    log("Waiting for a game...")
    try:
        for event in watch_events(client, args.poll):
            name = event["EventName"]
            if name == CONNECTED:
                path = recorder.start(time.strftime("game_%Y%m%d_%H%M%S"))
                log(f"Game found -> recording to {path}")
            elif name == DISCONNECTED:
                log(f"Game ended -> saved {recorder.stop()}")
            elif line := describe(event):
                log(line)
    finally:
        recorder.stop()


def cmd_replay(args, client: LiveClient) -> None:
    settings = capture_settings(args)
    out_dir = Path(args.out)
    buffer = ReplayBuffer(settings, out_dir / ".buffer",
                          buffer_seconds=args.buffer, segment_seconds=args.segment)
    clips = ClipScheduler(buffer, out_dir, pre_seconds=args.pre, post_seconds=args.post)
    me = None
    if args.always_on:
        buffer.start()
        log(f"Replay buffer running ({args.buffer}s).")
    log("Waiting for a game...")
    try:
        for event in watch_events(client, args.poll):
            name = event["EventName"]
            if name == CONNECTED:
                me = event["ActivePlayer"]
                if not buffer.running:
                    buffer.start()
                log(f"Game found ({me}) -> replay buffer running ({args.buffer}s)")
                continue
            if name == DISCONNECTED:
                clips.flush()
                if not args.always_on:
                    buffer.stop()
                log("Game ended. Waiting for the next game...")
                continue

            if line := describe(event, me):
                log(line)
            if name == "ChampionKill":
                if same_player(event.get("KillerName"), me):
                    clips.trigger("kill")
                elif args.assists and any(same_player(a, me) for a in event.get("Assisters") or []):
                    clips.trigger("assist")
                elif args.deaths and same_player(event.get("VictimName"), me):
                    clips.trigger("death")
    finally:
        clips.flush()
        buffer.stop()


def main() -> None:
    parser = argparse.ArgumentParser(prog="lolrec", description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--api-url", default=DEFAULT_BASE_URL, help=argparse.SUPPRESS)
    parser.add_argument("--poll", type=float, default=0.5, help="API poll interval in seconds")
    sub = parser.add_subparsers(dest="command", required=True)

    p_events = sub.add_parser("events", help="print live kill events")
    p_events.add_argument("--all", action="store_true", help="print every event, not just kills")

    def add_capture(p):
        p.add_argument("--out", default="recordings", help="output folder")
        p.add_argument("--fps", type=int, default=30)
        p.add_argument("--source", default="desktop",
                       help='gdigrab input, e.g. "desktop" or "title=League of Legends (TM) Client"')
        p.add_argument("--encoder", default="libx264",
                       help="libx264 | h264_nvenc | h264_amf | h264_qsv")
        p.add_argument("--quality", type=int, default=23, help="CRF/CQ value (lower = better)")
        p.add_argument("--audio-device", help='DirectShow audio device, e.g. "Stereo Mix (Realtek(R) Audio)"')
        p.add_argument("--ffmpeg", default="ffmpeg", help="path to ffmpeg.exe")

    add_capture(sub.add_parser("record", help="record each full game"))

    p_replay = sub.add_parser("replay", help="replay buffer that auto-saves clips of your kills")
    add_capture(p_replay)
    p_replay.add_argument("--buffer", type=int, default=60, help="seconds kept in the buffer")
    p_replay.add_argument("--segment", type=int, default=2, help="segment length in seconds")
    p_replay.add_argument("--pre", type=float, default=15, help="seconds before the kill")
    p_replay.add_argument("--post", type=float, default=5, help="seconds after the kill")
    p_replay.add_argument("--assists", action="store_true", help="also clip your assists")
    p_replay.add_argument("--deaths", action="store_true", help="also clip your deaths")
    p_replay.add_argument("--always-on", action="store_true",
                          help="keep the buffer running between games")

    args = parser.parse_args()
    client = LiveClient(args.api_url)
    handler = {"events": cmd_events, "record": cmd_record, "replay": cmd_replay}[args.command]
    try:
        handler(args, client)
    except KeyboardInterrupt:
        log("Stopped.")


if __name__ == "__main__":
    main()
