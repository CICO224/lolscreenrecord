"""The recorder engine: watches the game API and drives capture + clips."""

from __future__ import annotations

import collections
import ctypes
import logging
import re
import shutil
import threading
import time
from pathlib import Path

from . import api
from .api import CONNECTED, DISCONNECTED, LiveClient, same_player, watch_events
from .ffmpeg import (ENCODER_NAMES, CaptureConfig, ProcessStats, detect_encoders,
                     find_ffmpeg, list_microphones, monitor_count)
from .hotkey import Hotkey
from .replay import CaptureSession, ClipScheduler, Library, make_thumbnail, probe_duration
from .settings import DATA_DIR, Settings

log = logging.getLogger(__name__)
RING_SECONDS = 150  # replay buffer length; bounds the longest auto clip


def _safe(name: str) -> str:
    return re.sub(r'[<>:"/\\|?*]+', "", name).strip()


class Engine:
    def __init__(self, settings: Settings, client: LiveClient | None = None):
        self.settings = settings
        self.client = client or LiveClient()
        self.library = Library(settings.output_dir)
        self.hotkey = Hotkey(self.save_manual)
        self.stats = ProcessStats()
        self._self_handle = ctypes.windll.kernel32.GetCurrentProcess()

        self.ffmpeg: str | None = None
        self.encoders: list[str] = []
        self.microphones: list[str] = []
        self.ready = False

        self.in_game = False
        self.player: str | None = None
        self.champions: dict[str, str] = {}
        self.game_started: float | None = None
        self.session: CaptureSession | None = None
        self.scheduler: ClipScheduler | None = None
        self.feed: collections.deque = collections.deque(maxlen=40)
        self.error: str | None = None
        self.notice: dict | None = None
        self.busy: str | None = None  # e.g. "Saving full game…"
        self._lock = threading.RLock()
        self._restarts = 0

    # -- lifecycle -------------------------------------------------------------
    def start(self) -> None:
        threading.Thread(target=self._prepare_and_run, daemon=True, name="engine").start()
        threading.Thread(target=self._watchdog, daemon=True, name="watchdog").start()

    def _prepare_and_run(self) -> None:
        shutil.rmtree(DATA_DIR / "buffer", ignore_errors=True)
        self.ffmpeg = find_ffmpeg()
        if not self.ffmpeg:
            self.error = "FFmpeg not found. Install it with: winget install Gyan.FFmpeg"
        else:
            self.encoders = detect_encoders(self.ffmpeg)
            self.microphones = list_microphones(self.ffmpeg)
            log.info("ffmpeg=%s encoders=%s", self.ffmpeg, self.encoders)
        if self.settings["hotkey"] and not self.hotkey.set(self.settings["hotkey"]):
            log.warning("hotkey %s unavailable", self.settings["hotkey"])
        self.ready = True
        for event in watch_events(self.client, poll_interval=0.5, idle_interval=3.0):
            try:
                self._handle(event)
            except Exception:  # keep the engine alive no matter what
                log.exception("event handling failed")

    def shutdown(self) -> None:
        self.hotkey.stop()
        with self._lock:
            if self.scheduler:
                self.scheduler.flush()
            self._stop_capture(assemble=True, background=False)

    # -- capture control -------------------------------------------------------
    def _encoder(self) -> str:
        want = self.settings["encoder"]
        if want in self.encoders:
            return want
        return self.encoders[0] if self.encoders else "libx264"

    def _start_capture(self) -> None:
        if not self.ffmpeg or not self.settings["enabled"] or self.session:
            return
        s = self.settings
        cfg = CaptureConfig(ffmpeg=self.ffmpeg, encoder=self._encoder(), fps=s["fps"],
                            quality=s["quality"], monitor=s["monitor"],
                            cursor=s["show_cursor"])
        work = DATA_DIR / "buffer" / time.strftime("%Y%m%d_%H%M%S")
        ring = None if s["mode"] in ("full", "both") else RING_SECONDS
        self.session = CaptureSession(cfg, work, ring, game_audio=s["game_audio"],
                                      microphone=s["microphone"] or None)
        self.session.mode = s["mode"]
        self.session.start()
        self.scheduler = ClipScheduler(self._save_auto, s["pre_seconds"], s["post_seconds"],
                                       RING_SECONDS)
        self.error = self.session.audio_note
        self._restarts = 0

    def _stop_capture(self, assemble: bool, background: bool = True) -> None:
        session, self.session = self.session, None
        self.scheduler = None
        if not session:
            return
        session.stop()
        if assemble and session.mode in ("full", "both"):
            job = lambda: self._assemble(session)  # noqa: E731
            if background:
                threading.Thread(target=job, daemon=True).start()
            else:
                job()
        else:
            shutil.rmtree(session.work_dir, ignore_errors=True)

    def _assemble(self, session: CaptureSession) -> None:
        self.busy = "Saving full game…"
        try:
            champ = f" - {self.champion}" if self.champion else ""
            out = self.settings.output_dir / _safe(f"{time.strftime('%Y-%m-%d %H.%M')} Game{champ}.mp4")
            out.parent.mkdir(parents=True, exist_ok=True)
            if session.save_full(out):
                dur = probe_duration(self.ffmpeg, out)
                make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg", min(60, dur / 2))
                self.library.add(out, title="Full game", kind="game", champion=self.champion,
                                 duration=dur)
                self._notify(f"Saved full game ({int(dur // 60)} min)")
                self.library.enforce_limit(int(self.settings["storage_limit_gb"] * 1024**3))
            else:
                self._notify("Couldn't save the full game", error=True)
        finally:
            shutil.rmtree(session.work_dir, ignore_errors=True)
            self.busy = None

    def _watchdog(self) -> None:
        while True:
            time.sleep(5)
            with self._lock:
                s = self.session
                if s and not s.running and self.in_game:
                    self.error = f"Capture stopped: {s.last_error() or 'unknown error'}"
                    log.error(self.error)
                    if self._restarts < 3:
                        self._restarts += 1
                        restarts = self._restarts
                        self._stop_capture(assemble=True)
                        self._start_capture()
                        self._restarts = restarts

    # -- events ----------------------------------------------------------------
    @property
    def champion(self) -> str | None:
        return self._champ(self.player)

    def _champ(self, name: str | None) -> str | None:
        if not name:
            return None
        return self.champions.get(name.split("#")[0].casefold())

    def _who(self, name: str | None) -> str:
        if not name:
            return "?"
        if name.startswith(("Minion_", "SRU_", "Turret_")) or "Turret" in name:
            return "Minion" if name.startswith("Minion") else ("Turret" if "Turret" in name else "Monster")
        return self._champ(name) or name.split("#")[0]

    def _handle(self, ev: dict) -> None:
        name = ev["EventName"]
        with self._lock:
            if name == CONNECTED:
                self.in_game = True
                self.player = ev.get("ActivePlayer")
                self.champions = self.client.champions()
                self.game_started = time.time()
                self.feed.clear()
                self._feed("Game started", "info")
                self._start_capture()
                return
            if name == DISCONNECTED:
                if self.scheduler:
                    self.scheduler.flush()
                self._stop_capture(assemble=True)
                self.in_game = False
                self._feed("Game ended", "info")
                return

            me = self.player
            sch = self.scheduler
            s = self.settings
            if name == "ChampionKill":
                killer, victim = ev.get("KillerName"), ev.get("VictimName")
                assisters = ev.get("Assisters") or []
                if same_player(killer, me):
                    kind = "kill"
                elif same_player(victim, me):
                    kind = "death"
                elif any(same_player(a, me) for a in assisters):
                    kind = "assist"
                else:
                    kind = "other"
                self._feed(f"{self._who(killer)} killed {self._who(victim)}", kind,
                           ev.get("EventTime"))
                if sch and kind != "other" and s[f"clip_{kind}s"]:
                    sch.trigger(kind, victim=self._who(victim))
            elif name == "Multikill":
                streak = ev.get("KillStreak", 2)
                mine = same_player(ev.get("KillerName"), me)
                self._feed(f"{self._who(ev.get('KillerName'))} — "
                           f"{api.describe(ev).split(' got a ')[-1].title()}",
                           "kill" if mine else "other", ev.get("EventTime"))
                if sch and mine and s["clip_kills"]:
                    sch.trigger("multikill", streak=streak)
            elif name in ("FirstBlood", "Ace", "BaronKill", "DragonKill", "HeraldKill", "InhibKilled"):
                line = api.describe(ev, me) or name
                if name in ("BaronKill", "DragonKill", "HeraldKill"):
                    line = f"{self._who(ev.get('KillerName'))} took {name[:-4].title()}"
                elif name == "InhibKilled":
                    line = "Inhibitor destroyed"
                self._feed(line.split("] ", 1)[-1], "info", ev.get("EventTime"))
            elif name == "GameEnd":
                self._feed(f"{ev.get('Result', 'Game over')}", "info", ev.get("EventTime"))

    def _feed(self, text: str, kind: str, game_time: float | None = None) -> None:
        self.feed.appendleft({"text": text, "kind": kind, "time": game_time, "at": time.time()})

    def _notify(self, text: str, error: bool = False) -> None:
        self.notice = {"id": time.time(), "text": text, "error": error}

    # -- clips -----------------------------------------------------------------
    def _save_auto(self, seconds: float, meta: dict) -> None:
        title, kind = ClipScheduler.title_for(meta)
        if meta.get("victims") and kind == "kill":
            title += " on " + ", ".join(dict.fromkeys(meta["victims"]))
        self._save(seconds, title, kind, kill_at=seconds - self.settings["post_seconds"])

    def save_manual(self) -> bool:
        if not self.session:
            self._notify("Not recording — clips are available during a game", error=True)
            return False
        threading.Thread(target=self._save, daemon=True,
                         args=(self.settings["manual_seconds"], "Saved moment", "manual",
                               self.settings["manual_seconds"] - 2)).start()
        return True

    def _save(self, seconds: float, title: str, kind: str, kill_at: float) -> None:
        session = self.session
        if not session:
            return
        champ = self.champion
        stamp = time.strftime("%Y-%m-%d %H.%M.%S")
        out = self.settings.output_dir / _safe(f"{stamp} {title}{' - ' + champ if champ else ''}.mp4")
        out.parent.mkdir(parents=True, exist_ok=True)
        seconds = min(seconds, session.buffered_seconds() + session.seg_seconds)
        if not session.save_clip(out, seconds):
            self._notify("Couldn't save clip", error=True)
            return
        dur = probe_duration(self.ffmpeg, out) or seconds
        make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg",
                       min(max(kill_at - (seconds - dur), 0.5), dur - 0.2))
        self.library.add(out, title=title, kind=kind, champion=champ, duration=dur)
        self.library.enforce_limit(int(self.settings["storage_limit_gb"] * 1024**3))
        self._notify(f"Saved: {title}")

    # -- settings / state for the UI -------------------------------------------
    def apply_settings(self, changes: dict) -> dict:
        applied = self.settings.update(changes)
        if "hotkey" in applied:
            self.hotkey.set(applied["hotkey"])
        if "output_dir" in applied:
            self.library = Library(self.settings.output_dir)
        if "enabled" in applied and self.in_game:
            with self._lock:
                if applied["enabled"]:
                    self._start_capture()
                else:
                    if self.scheduler:
                        self.scheduler.flush()
                    self._stop_capture(assemble=True)
        return applied

    def options(self) -> dict:
        return {
            "encoders": [{"id": e, "name": ENCODER_NAMES.get(e, e)} for e in self.encoders],
            "microphones": self.microphones,
            "monitors": monitor_count(),
            "hotkey_ok": self.hotkey.ok,
            "ffmpeg": self.ffmpeg,
        }

    def state(self) -> dict:
        s = self.session
        cpu, mem = self.stats.sample(self._self_handle)
        if s and s.process and s.process.handle:
            c2, m2 = self.stats.sample(s.process.handle)
            cpu, mem = cpu + c2, mem + m2
        return {
            "ready": self.ready,
            "enabled": self.settings["enabled"],
            "in_game": self.in_game,
            "recording": bool(s and s.running),
            "mode": s.mode if s else self.settings["mode"],
            "buffered": s.buffered_seconds() if s else 0,
            "player": self.player.split("#")[0] if self.player else None,
            "champion": self.champion,
            "game_started": self.game_started if self.in_game else None,
            "encoder": ENCODER_NAMES.get(self._encoder(), self._encoder()) if self.ready else None,
            "cpu": round(cpu, 1),
            "memory": round(mem),
            "feed": list(self.feed)[:25],
            "error": self.error,
            "notice": self.notice,
            "busy": self.busy,
            "hotkey": self.settings["hotkey"],
            "hotkey_ok": self.hotkey.ok,
            "library_version": self.library.version,
        }
