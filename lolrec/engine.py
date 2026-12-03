"""The recorder engine: watches the game API and drives capture + clips."""

from __future__ import annotations

import collections
import contextlib
import ctypes
import itertools
import json
import logging
import math
import re
import shutil
import threading
import time
from pathlib import Path

from . import api
from .api import CONNECTED, DISCONNECTED, LiveClient, same_player, watch_events
from .ffmpeg import (ENCODER_NAMES, CaptureConfig, ProcessStats, TreeStats, detect_encoders,
                     find_ffmpeg, find_game, list_microphones, monitor_count)
from . import __version__, edit, lcu, share, updater, voice
from . import smart as cut
from . import vision as eyes
from .ddragon import DataDragon
from .highlights import THRESHOLDS, Collector, Detector
from .hotkey import Hotkey
from .replay import CaptureSession, Library, concat, make_thumbnail, probe_duration
from .settings import APP_NAME, DATA_DIR, DEFAULTS, Settings
from .winutil import copy_file_to_clipboard, copy_text_to_clipboard, play_sound

SOUND_SAVED = Path(__file__).resolve().parent / "ui" / "saved.wav"

log = logging.getLogger(__name__)
MUSIC_DIR = Path(__file__).resolve().parent / "music"  # CLIPCO's own tracks
MUSIC_TYPES = {".mp3", ".m4a", ".aac", ".wav", ".ogg", ".opus", ".flac"}
OBJ_KEYS = ("kills", "dragons", "barons", "heralds", "grubs", "atakhan", "towers", "inhibitors")
RING_SECONDS = 180  # replay buffer length; bounds the longest auto clip
REEL_MAX_CLIPS = 8


def _safe(name: str) -> str:
    return re.sub(r'[<>:"/\\|?*]+', "", name).strip()


# The "plays that count" switches, per kind of moment: Clips' own, and the Smart clipper's own.
CLIP_KINDS = {"kill": "clip_kills", "fight": "clip_fights", "objective": "clip_objectives",
              "escape": "clip_escapes", "assist": "clip_assists", "death": "clip_deaths"}
SMART_KINDS = {k: v.replace("clip_", "smart_") for k, v in CLIP_KINDS.items()}
PICKS = {"clips": (CLIP_KINDS, "sensitivity"), "smart": (SMART_KINDS, "smart_sensitivity")}


class Engine:
    def __init__(self, settings: Settings, client: LiveClient | None = None):
        self.settings = settings
        self.client = client or LiveClient()
        self.library = Library(settings.output_dir)
        self.ddragon = DataDragon(DATA_DIR / "ddragon")
        self.update: dict | None = None  # newer version available
        self.update_progress: dict | None = None  # {"label", "done", "total", "stage"} while installing
        self.hotkey = Hotkey(self.save_manual)
        self.stats = ProcessStats()
        self.tree = TreeStats()  # everything CLIPCO runs, for the sidebar's CPU and memory
        self.taste = cut.Taste(DATA_DIR / "taste.json")  # what you keep / favorite / delete, per kind of play
        self.vision_setup = eyes.Setup()  # the optional vision model's helper (downloaded on first use)
        self._vision_lock = threading.Lock()  # one helper at a time
        self._self_handle = ctypes.windll.kernel32.GetCurrentProcess()

        self.ffmpeg: str | None = None
        self.encoders: list[str] = []
        self.microphones: list[str] = []
        self.voice_setup = voice.Setup()      # downloads the speech engine + model once
        self.voice: voice.Listener | None = None
        self.ready = False

        self.in_game = False
        self.player: str | None = None
        self.champions: dict[str, str] = {}
        self.game_started: float | None = None
        self.session: CaptureSession | None = None
        self.detector: Detector | None = None
        self.collector: Collector | None = None
        self.game_clips: list[dict] = []
        self._smart_parts: list = []
        self._smart_after: set = set()
        self.dead_times: list = []  # (from, to) wall clock: you were dead (HP 0) this game
        self._dead_since: float | None = None  # games whose highlight video is made once the full game is saved  # (wall-clock start, file): highlights kept aside for the Smart clipper
        self.moments: list[dict] = []
        self.game_key: str | None = None
        self._clock: tuple[float, float] | None = None  # (wall time, game seconds)
        self._game_id = 0
        self.game_events: list[dict] | None = None  # this game's kills and objectives, as they happen
        self._review_tried: dict[str, float] = {}  # game key -> when the League client was last asked
        self._force_screen = False
        self.feed: collections.deque = collections.deque(maxlen=40)
        self.error: str | None = None
        self.notice: dict | None = None
        self.nav: dict | None = None
        self.notify_hook = None  # set by the app: notify_hook(title, text)
        self.quit_hook = None    # set by the app: quits CLIPCO (used by automatic updates)
        self._tasks: dict[int, str] = {}  # running background jobs, e.g. "Saving full game…"
        self._tasks_lock = threading.Lock()
        self._lock = threading.RLock()
        self._restarts = 0
        self._hotkey_pause = None
        self._storage_warned = False  # one "storage full" warning per game
        self._export_cv = threading.Condition()  # exports run one after another, in order
        self._export_tickets = itertools.count()
        self._export_next = 0

    # -- background tasks --------------------------------------------------------
    @property
    def busy(self) -> str | None:
        with self._tasks_lock:
            return next(reversed(self._tasks.values()), None)

    @contextlib.contextmanager
    def _task(self, label: str):
        """Mark work in progress so the UI, quitting and installers wait for it."""
        key = id(object())
        with self._tasks_lock:
            self._tasks[key] = label
        try:
            yield
        finally:
            with self._tasks_lock:
                self._tasks.pop(key, None)

    def wait_for_tasks(self, timeout: float = 600) -> None:
        deadline = time.time() + timeout
        while self.busy and time.time() < deadline:
            time.sleep(0.2)

    # -- lifecycle -------------------------------------------------------------
    def start(self) -> None:
        threading.Thread(target=self._prepare_and_run, daemon=True, name="engine").start()
        threading.Thread(target=self._watchdog, daemon=True, name="watchdog").start()
        threading.Thread(target=self._update_loop, daemon=True, name="updates").start()

    def _prepare_and_run(self) -> None:
        self.ffmpeg = find_ffmpeg()
        self._recover_buffers()
        if not self.ffmpeg:
            self.error = "FFmpeg not found. Install it with: winget install Gyan.FFmpeg"
        else:
            self.encoders = detect_encoders(self.ffmpeg)
            self.microphones = list_microphones(self.ffmpeg)
            log.info("ffmpeg=%s encoders=%s", self.ffmpeg, self.encoders)
        if self.settings["hotkey"] and not self.hotkey.set(self.settings["hotkey"]):
            log.warning("hotkey %s unavailable", self.settings["hotkey"])
        if self.settings["vision"] and not eyes.ready():
            self.vision_setup.start()
        if self.settings["voice_clip"] and not voice.ready():
            self.voice_setup.start()  # turned on, but the files are gone: fetch them again
        self.ready = True
        self._later(60, self._weekly_check)  # Best of the week, once things have settled
        self._cleanup()
        self._upgrade_library()
        for event in watch_events(self.client, poll_interval=0.5, idle_interval=3.0):
            try:
                self._handle(event)
            except Exception:  # keep the engine alive no matter what
                log.exception("event handling failed")

    def shutdown(self) -> None:
        self.hotkey.stop()
        with self._lock:
            if self.collector:
                self.collector.flush()
            self._stop_capture(assemble=True, background=False)
        self.wait_for_tasks()  # never cut off a full game or reel that's still saving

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
        hwnd = pid = None
        if s["capture_target"] == "game" or s["audio_source"] == "game":
            for _ in range(6):  # the window can appear a moment after the API
                hwnd, pid = find_game()
                if hwnd:
                    break
                time.sleep(0.5)
        window = hwnd if s["capture_target"] == "game" and not self._force_screen else None
        cfg = CaptureConfig(ffmpeg=self.ffmpeg, encoder=self._encoder(), fps=s["fps"],
                            quality=s["quality"], monitor=s["monitor"],
                            cursor=s["show_cursor"], window=window)
        work = DATA_DIR / "buffer" / time.strftime("%Y%m%d_%H%M%S")
        ring = None if s["rec_full"] else RING_SECONDS
        self.session = CaptureSession(cfg, work, ring, game_audio=s["game_audio"],
                                      microphone=s["microphone"] or None,
                                      audio_pid=pid if s["audio_source"] == "game" else None,
                                      game_volume=s["game_volume"])
        self.session.mode = "editor" if s["rec_full"] else "clips"
        self.session.start()
        if ring is None:  # full game: leave a note so it can be recovered after a crash
            (work / "full.json").write_text(json.dumps({
                "champion": self.champion, "game": self.game_key, "started": time.time()}))
        # Full game marks key moments on the recording; Smart clipper saves highlights as files.
        # With Full game on, every moment is collected and _on_window picks the ones worth a file.
        self.collector = Collector(self._on_window, s["pre_seconds"], s["post_seconds"],
                                   self._collect_threshold(ring is None), RING_SECONDS - 10,
                                   fights=s["clip_fights"] or s["smart_fights"] or ring is None)
        self.error = self.session.audio_note
        if s["capture_target"] == "game" and not window:
            self.error = "League window not found — recording the whole screen"
        self._restarts = 0
        self._voice_start()

    @staticmethod
    def _close_window() -> None:
        """Settings › General › Close the window when a game starts: the window is its own process, so
        closing it frees all its memory while recording carries on in the tray."""
        try:
            from .app import existing_window
            hwnd = existing_window()
            if hwnd:
                ctypes.windll.user32.PostMessageW(hwnd, 0x0010, 0, 0)  # WM_CLOSE
                log.info("closed the app window for the game")
        except Exception:  # noqa: BLE001
            log.exception("closing the window failed")

    # -- voice clipping ("clip that") -----------------------------------------------
    def voice_mic(self) -> str | None:
        s = self.settings
        mic = s["voice_mic"] or s["microphone"]
        if mic and mic in self.microphones:
            return mic
        return self.microphones[0] if self.microphones else None

    def _voice_start(self) -> None:
        """Listen while you're in a game, if voice clipping is on and set up."""
        if self.voice or not self.session or not self.ffmpeg or not self.settings["voice_clip"]                 or not voice.ready():
            return
        mic = self.voice_mic()
        if not mic:
            self._feed("Voice clipping: no microphone found", "info")
            return
        self.voice = voice.Listener(self.ffmpeg, mic, self._voice_clip).start()

    def _voice_stop(self) -> None:
        v, self.voice = self.voice, None
        if v:
            v.stop()

    def _voice_clip(self) -> None:
        if self.session:
            self._feed("You said “clip that”", "manual")
            self.save_manual()

    def _stop_capture(self, assemble: bool, background: bool = True) -> None:
        self._voice_stop()
        session, self.session = self.session, None
        self.collector = None
        if not session:
            return
        session.stop()
        if assemble and session.mode in ("editor", "full", "both"):
            job = lambda: self._assemble(session.work_dir, self.champion, self.game_key)  # noqa: E731
            if background:
                threading.Thread(target=job, daemon=True).start()
            else:
                job()
        else:
            shutil.rmtree(session.work_dir, ignore_errors=True)

    def _assemble(self, work_dir: Path, champ: str | None, game_key: str | None,
                  title: str = "Full game", started: float | None = None) -> None:
        with self._task("Saving full game…"):
            try:
                stamp = time.strftime("%Y-%m-%d %H.%M", time.localtime(started)) if started \
                    else time.strftime("%Y-%m-%d %H.%M")
                out = self.settings.output_dir / _safe(
                    f"{stamp} Game{' - ' + champ if champ else ''}.mp4")
                out.parent.mkdir(parents=True, exist_ok=True)
                session = CaptureSession(CaptureConfig(ffmpeg=self.ffmpeg), work_dir, None)
                segs = session._segments()
                # wall-clock time of the video's first frame: first segment's end minus its length
                video_t0 = (segs[0][0] - probe_duration(self.ffmpeg, segs[0][1])) if segs else None
                if session.save_full(out):
                    gone = game_key and any(g.get("key") == game_key and g.get("discarded")
                                            for g in self.library.games_all())
                    if gone:  # discarded while it was still saving
                        out.unlink(missing_ok=True)
                        return
                    if game_key:
                        self.library.set_game(game_key, video=out.name, video_t0=video_t0)
                    dur = probe_duration(self.ffmpeg, out)
                    make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg",
                                   min(60, dur / 2))
                    self.library.add(out, title=title, kind="game", champion=champ,
                                     duration=dur, game=game_key)
                    self._notify(f"Saved {title.lower()} ({int(dur // 60)}:{int(dur % 60):02d})",
                                 toast=False)  # the post-game summary is the notification
                    self._enforce_storage(keep=out.name)
                    if game_key in self._smart_after:
                        self._smart_after.discard(game_key)
                        self._smart_video(game_key)
                else:
                    self._notify("Couldn't save the full game", error=True)
            finally:
                shutil.rmtree(work_dir, ignore_errors=True)

    def _recover_buffers(self) -> None:
        """Startup: turn full-game recordings left by a crash or forced quit into
        videos; delete plain replay-buffer leftovers."""
        root = DATA_DIR / "buffer"
        if not root.exists():
            return
        for d in sorted(p for p in root.iterdir() if p.is_dir()):
            marker = d / "full.json"
            segs = list(d.glob("seg*.ts"))
            if segs and time.time() - max(p.stat().st_mtime for p in segs) < 15:
                continue  # something is still writing here; leave it alone
            if self.ffmpeg and marker.exists() and segs:
                try:
                    info = json.loads(marker.read_text())
                except (OSError, ValueError):
                    info = {}
                log.info("recovering unfinished full game in %s", d)
                threading.Thread(target=self._assemble, daemon=True, args=(
                    d, info.get("champion"), info.get("game"), "Recovered game",
                    info.get("started"))).start()
            else:
                shutil.rmtree(d, ignore_errors=True)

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
                        if s.cfg.window:  # window capture failed: use the screen instead
                            self._force_screen = True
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
        now = time.time()
        with self._lock:
            if name == CONNECTED:
                self.in_game = True
                self.player = ev.get("ActivePlayer")
                players = self.client.players()
                self.champions = {}
                for p in players:
                    for key in ("riotId", "riotIdGameName", "summonerName"):
                        if p.get(key) and p.get("championName"):
                            self.champions[p[key].split("#")[0].casefold()] = p["championName"]
                opts = self.settings.data
                if opts["rec_full"]:  # the editor marks every kind of moment and lets you filter;
                    # Clips' and the Smart clipper's own switches then decide what they take
                    opts = {**opts, **dict.fromkeys(CLIP_KINDS.values(), True)}
                else:  # find what either Clips or the Smart clipper wants
                    opts = {**opts, **{c: opts[c] or opts[SMART_KINDS[k]] for k, c in CLIP_KINDS.items()}}
                self.detector = Detector(self.player, players, opts)
                self.detector.prime(ev.get("Backlog") or [])
                self._teams = {}
                for p in players:
                    for key in ("riotId", "riotIdGameName", "summonerName"):
                        if p.get(key):
                            self._teams[p[key].split("#")[0].casefold()] = p.get("team")
                self.objectives = {t: dict.fromkeys(OBJ_KEYS, 0) for t in ("ORDER", "CHAOS")}
                self.game_events = []
                for old in ev.get("Backlog") or []:
                    self._count_objective(old)
                    self._log_event(old)
                self.game_started = now
                self.game_clips = []
                self._smart_parts = []
                self.dead_times, self._dead_since = [], None
                self.moments = []
                self._force_screen = False
                self.game_key = time.strftime("%Y%m%d-%H%M%S")
                self.library.set_game(self.game_key, started=now, champion=self.champion,
                                      player=(self.player or "").split("#")[0],
                                      mode=self.client.game_mode(), region=self.region())
                self._clock = None
                self._sync_clock()
                self._snapshot_scores()
                self._game_id += 1
                self.feed.clear()
                self._storage_warned = False
                self._feed("Game started", "info")
                if self.settings["close_in_game"]:
                    threading.Thread(target=self._close_window, daemon=True).start()
                threading.Thread(target=self._label_game, args=(self.game_key,), daemon=True,
                                 name="queue").start()
                self._start_capture()
                threading.Thread(target=self._poll_health, args=(self._game_id,),
                                 daemon=True, name="health").start()
                return
            if name == DISCONNECTED:
                if self.collector:
                    self.collector.flush()
                full = bool(self.session and self.session.mode == "editor")
                if self.settings["rec_auto"] and full and self.game_key:
                    self._smart_after.add(self.game_key)  # made once the full game is saved
                self._save_events()
                self._stop_capture(assemble=True)
                self.in_game = False
                self._feed("Game ended", "info")
                clips = list(self.game_clips)
                if self.settings["rec_auto"] and not full and self._smart_parts:
                    kept, self._smart_parts = list(self._smart_parts), []
                    threading.Thread(target=self._smart_from_clips, daemon=True, args=(
                        self.game_key, kept, DATA_DIR / "smart" / _safe(self.game_key or "game"))).start()
                threading.Thread(target=self._cleanup, daemon=True).start()
                self._later(120, self._weekly_check)
                threading.Thread(target=self._backfill_queues, args=(self.game_key,), daemon=True).start()
                if self.settings["keep_games"] == "ask" and self.game_key:
                    self.library.set_game(self.game_key, pending=True)
                self._session_summary(clips)
                return

            if name == "GameEnd" and self.game_key:
                self.library.set_game(self.game_key, result=str(ev.get("Result", "")).lower(),
                                      game_seconds=ev.get("EventTime"))
                self._snapshot_scores()
                self._save_events()
            self._count_objective(ev)
            self._log_event(ev)
            moment = self.detector.on_event(ev, now) if self.detector else None
            if moment and self.collector:
                self.collector.add(moment)
            self._feed_event(ev, moment)

    def _feed_event(self, ev: dict, moment) -> None:
        name, me = ev["EventName"], self.player
        t = ev.get("EventTime")
        note = ""
        if moment:
            big = [tag[1].split(" on ")[0] for tag in sorted(moment.tags, key=lambda x: -x[0])
                   if tag[0] >= 40]
            note = f" — {big[0]}" if big else ""
        if name == "ChampionKill":
            killer, victim = ev.get("KillerName"), ev.get("VictimName")
            if same_player(killer, me):
                kind = "kill"
            elif same_player(victim, me):
                kind = "death"
            elif any(same_player(a, me) for a in ev.get("Assisters") or []):
                kind = "assist"
            else:
                kind = "other"
            self._feed(f"{self._who(killer)} killed {self._who(victim)}{note}", kind, t)
        elif name == "Multikill":
            mine = same_player(ev.get("KillerName"), me)
            self._feed(f"{self._who(ev.get('KillerName'))} — "
                       f"{api.describe(ev).split(' got a ')[-1].title()}",
                       "kill" if mine else "other", t)
        elif name in ("DragonKill", "BaronKill", "HeraldKill", "HordeKill", "AtakhanKill"):
            label = {"HordeKill": "Void Grubs", "HeraldKill": "Rift Herald"}.get(name, name[:-4])
            stolen = str(ev.get("Stolen", "")).lower() == "true"
            verb = "STOLE" if stolen else "took"
            self._feed(f"{self._who(ev.get('KillerName'))} {verb} {label}", "objective", t)
        elif name in ("FirstBlood", "Ace"):
            line = api.describe(ev, me) or name
            self._feed(line.split("] ", 1)[-1], "info", t)
        elif name == "InhibKilled":
            self._feed("Inhibitor destroyed", "info", t)
        elif name == "GameEnd":
            won = str(ev.get("Result")).lower() == "win"
            self._feed("Victory" if won else "Defeat", "info", t)

    def _sync_clock(self, game_seconds: float | None = None) -> None:
        """Map wall-clock time to the in-game clock (for "at 23:41" on clips)."""
        if game_seconds is None:
            game_seconds = self.client.game_time()
        if game_seconds is not None:
            self._clock = (time.time(), float(game_seconds))

    def game_clock(self, wall: float) -> float | None:
        if not self._clock:
            return None
        return max(0.0, self._clock[1] + (wall - self._clock[0]))

    def _team_of(self, name: str | None) -> str | None:
        return getattr(self, "_teams", {}).get((name or "").split("#")[0].casefold())

    def _count_objective(self, ev: dict) -> None:
        """Team totals for the scoreboard: kills, dragons, barons, towers..."""
        obj = getattr(self, "objectives", None)
        if not obj:
            return
        key, team = self._credit(ev)
        if key and team in obj:
            obj[team][key] += 1

    def _credit(self, ev: dict) -> tuple[str | None, str | None]:
        """What an event scores ("kills", "dragons", "towers"...) and for which team (ORDER/CHAOS)."""
        name = ev.get("EventName")
        other = {"ORDER": "CHAOS", "CHAOS": "ORDER"}
        team = None
        key = {"ChampionKill": "kills", "DragonKill": "dragons", "BaronKill": "barons",
               "HeraldKill": "heralds", "HordeKill": "grubs", "AtakhanKill": "atakhan",
               "TurretKilled": "towers", "InhibKilled": "inhibitors"}.get(name)
        if not key:
            return None, None
        if name in ("TurretKilled", "InhibKilled"):
            # "Turret_T1_L_03_A" / "Barracks_T1_L1": T1 = blue (ORDER) structure -> red scored
            tag = str(ev.get("TurretKilled") or ev.get("InhibKilled") or "")
            owner = "ORDER" if "_T1_" in tag else "CHAOS" if "_T2_" in tag else None
            team = other.get(owner)
            if team is None:  # unfamiliar structure name (e.g. other maps): credit the killer's side
                killer = str(ev.get("KillerName") or "")
                team = self._team_of(killer) or ("ORDER" if "T100" in killer else "CHAOS" if "T200" in killer else None)
            if team is None:
                log.info("objective with unknown team: %s", ev)
        elif name == "ChampionKill":
            team = self._team_of(ev.get("KillerName")) or other.get(self._team_of(ev.get("VictimName")))
        else:
            team = self._team_of(ev.get("KillerName"))
        return key, team

    # what the event log (the editor's and Review's markers) calls each scoring event
    EVENT_TYPES = {"kills": "kill", "dragons": "dragon", "barons": "baron", "heralds": "herald", "grubs": "grubs",
                   "atakhan": "atakhan", "towers": "tower", "inhibitors": "inhib"}

    def _log_event(self, ev: dict) -> None:
        """Keep the game's kills and objectives (with who did them) for the editor's and Review's timeline."""
        key, team = self._credit(ev)
        t = ev.get("EventTime")
        if not key or t is None or self.game_events is None:
            return
        e = {"t": round(float(t), 1), "type": self.EVENT_TYPES[key], "team": team}
        killer = ev.get("KillerName")
        if killer:
            e["killer"] = self._who(killer)
        if key == "kills":
            victim, assists = ev.get("VictimName"), ev.get("Assisters") or []
            e["victim"] = self._who(victim)
            e["vteam"] = self._team_of(victim)
            if assists:
                e["assists"] = [self._who(a) for a in assists]
            me = self.player
            e["me"] = ("kill" if same_player(killer, me) else "death" if same_player(victim, me)
                       else "assist" if any(same_player(a, me) for a in assists) else None)
        else:
            if str(ev.get("Stolen", "")).lower() == "true":
                e["stolen"] = True
            if ev.get("DragonType"):
                e["sub"] = str(ev["DragonType"])
            if same_player(killer, self.player):
                e["me"] = "kill"
        self.game_events.append(e)

    def _save_events(self) -> None:
        if self.game_key and self.game_events is not None:
            info = {"events": list(self.game_events)}
            if self._clock:  # the wall-clock time of 0:00 in game: maps event times onto the video
                info["clock0"] = round(self._clock[0] - self._clock[1], 2)
            self.library.set_game(self.game_key, **info)

    @staticmethod
    def _spell_key(spell: dict | None) -> str | None:
        raw = str((spell or {}).get("rawDisplayName") or "")
        m = re.search(r"_(Summoner[A-Za-z]+)_DisplayName", raw)
        return m[1] if m else None

    def _board(self, players: list[dict]) -> dict:
        rows = []
        for p in players:
            sc = p.get("scores") or {}
            raw = str(p.get("rawChampionName") or "")
            runes = p.get("runes") or {}
            spells = p.get("summonerSpells") or {}
            rows.append({
                "name": (p.get("riotIdGameName") or p.get("summonerName") or "").split("#")[0],
                "tag": (p.get("riotIdTagLine") or ""),
                "champion": p.get("championName"),
                "champion_id": raw.rsplit("_", 1)[-1] if raw.startswith("game_character") else None,
                "team": p.get("team"), "position": p.get("position") or "",
                "level": p.get("level"), "bot": bool(p.get("isBot")),
                "k": sc.get("kills", 0), "d": sc.get("deaths", 0), "a": sc.get("assists", 0),
                "cs": sc.get("creepScore", 0), "wards": round(sc.get("wardScore", 0) or 0),
                # by inventory slot: 0-5 items, 6 trinket (None = empty)
                "items": [next((it.get("itemID") for it in p.get("items") or [] if it.get("slot") == s), None)
                          for s in range(7)],
                "spells": [self._spell_key(spells.get("summonerSpellOne")),
                           self._spell_key(spells.get("summonerSpellTwo"))],
                "keystone": (runes.get("keystone") or {}).get("id"),
                "secondary": (runes.get("secondaryRuneTree") or {}).get("id"),
                "me": same_player(p.get("riotId") or p.get("summonerName"), self.player),
            })
        return {"players": rows, "teams": getattr(self, "objectives", {}) or {}}

    def _snapshot_scores(self) -> None:
        """Remember your KDA/CS and the whole scoreboard (the API vanishes after the game)."""
        if not self.game_key:
            return
        self._sync_clock()
        players = self.client.players()
        if players:
            board = self._board(players)
            self.library.set_game(self.game_key, board=board)
            keys = {("champion", r["champion"] or "") for r in board["players"]}
            keys |= {("item", str(i)) for r in board["players"] for i in r["items"] if i}
            keys |= {("spell", sp) for r in board["players"] for sp in r["spells"] if sp}
            keys |= {("rune", str(r[k])) for r in board["players"] for k in ("keystone", "secondary") if r[k]}
            threading.Thread(target=lambda: [self.ddragon.icon(k, v) for k, v in keys],
                             daemon=True).start()
        for p in players:
            if same_player(p.get("riotId") or p.get("summonerName"), self.player):
                sc = p.get("scores") or {}
                raw = str(p.get("rawChampionName") or "")
                items = [{"id": it.get("itemID"), "name": it.get("displayName"), "slot": it.get("slot")}
                         for it in sorted(p.get("items") or [], key=lambda i: i.get("slot", 0))
                         if it.get("itemID")]
                self.library.set_game(
                    self.game_key, kills=sc.get("kills", 0), deaths=sc.get("deaths", 0),
                    assists=sc.get("assists", 0), cs=sc.get("creepScore", 0),
                    wards=round(sc.get("wardScore", 0) or 0), level=p.get("level"),
                    champion=p.get("championName"), items=items, skin_id=p.get("skinID"),
                    champion_id=raw.rsplit("_", 1)[-1] if raw.startswith("game_character") else None)
                # warm the icon cache so the Matches page shows them instantly (and offline)
                keys = [("champion", p.get("championName") or "")] + [("item", str(i["id"])) for i in items]
                threading.Thread(target=lambda: [self.ddragon.icon(k, v) for k, v in keys],
                                 daemon=True).start()
                gt = self.game_clock(time.time())
                if gt is not None:
                    self.library.add_game_point(self.game_key, {
                        "t": round(gt), "k": sc.get("kills", 0), "d": sc.get("deaths", 0),
                        "a": sc.get("assists", 0), "cs": sc.get("creepScore", 0)})
                return

    def _poll_health(self, game_id: int) -> None:
        """Watch your HP (for outplays and close escapes) while capturing."""
        last_scores = time.time()
        while self.in_game and self._game_id == game_id:
            if time.time() - last_scores > 30:
                last_scores = time.time()
                try:
                    self._snapshot_scores()
                    self._save_events()  # a crash mid-game still leaves the timeline up to here
                except Exception:  # noqa: BLE001
                    log.exception("score snapshot failed")
            if self.collector and self.detector:
                ratio = self.client.health_ratio()
                self._track_dead(ratio)
                with self._lock:
                    m = self.detector.on_health(ratio, time.time()) if self.detector and (
                        self.settings["clip_escapes"] or self.settings["clip_kills"]) else None
                    if m and self.collector:
                        self.collector.add(m)
                        self._feed("Close escape", "escape")
            time.sleep(0.5)

    def _track_dead(self, ratio) -> None:
        """When your HP is 0 you're dead: remember those seconds (wall clock) so the Smart clipper keeps
        the death screen out of its videos."""
        now = time.time()
        dead = ratio is not None and ratio <= 0
        if dead and self._dead_since is None:
            self._dead_since = now
        elif not dead and self._dead_since is not None:
            self.dead_times.append((self._dead_since, now))
            self._dead_since = None
            if self.game_key:
                self.library.set_game(self.game_key, dead=[list(d) for d in self.dead_times][-200:])

    def _feed(self, text: str, kind: str, game_time: float | None = None) -> None:
        self.feed.appendleft({"text": text, "kind": kind, "time": game_time, "at": time.time()})

    def _notify(self, text: str, error: bool = False, toast: bool = True, page: str = "library") -> None:
        self.notice = {"id": time.time(), "text": text, "error": error}
        if toast and self.notify_hook and self.settings["notifications"]:
            try:
                self.notify_hook("CLIPCO", text, page)
            except Exception:  # noqa: BLE001 -- notifications must never break recording
                log.exception("notification failed")

    def navigate(self, page: str) -> None:
        """Ask an open app window to switch page (it polls state)."""
        self.nav = {"id": time.time(), "page": page}

    # -- key moments (Editor mode) ----------------------------------------------
    def _add_moment(self, start: float, end: float, meta: dict) -> None:
        """Mark a moment on the full recording instead of saving a separate clip."""
        if not self.game_key:
            return
        import uuid
        m = {"id": uuid.uuid4().hex[:10], "start": start, "end": end, "key": meta["key_at"],
             "title": meta["title"], "kind": meta["kind"], "kinds": meta.get("kinds", [meta["kind"]]),
             "score": meta.get("score"),
             "tags": meta.get("tags", []), "game_time": self.game_clock(meta["key_at"]),
             # pre-pick what clears your "What to keep" level; deaths/assists are there to filter
             "picked": meta["kind"] == "manual" or (meta["kind"] not in ("death", "assist")
                                                    and (meta.get("score") or 0) * self._likes(meta)
                                                    >= THRESHOLDS[self.settings["smart_sensitivity"]])}
        with self._lock:
            self.moments.append(m)
            self.library.set_game(self.game_key, moments=list(self.moments))
        self.game_clips.append({"marker": True, "title": m["title"], "kind": m["kind"],
                                "score": m["score"] if m["score"] is not None else 5})
        self._notify(f"Key moment: {m['title']}", toast=False)

    def _label_game(self, key: str) -> None:
        """Queue (Ranked Solo/Duo, ARAM, ...) and mode of the game that just started.
        The in-game stats can take a moment to answer, so keep asking briefly."""
        try:
            q = lcu.current_queue()
            if q:
                self.library.set_game(key, **q)
                rank = lcu.current_rank(q.get("queue_group", ""))  # the rank you played this game at
                if rank:
                    self.library.set_game(key, rank=rank)
            self._backfill_queues()  # the client is surely open now: label older matches too
            for _ in range(30):
                mode = self.client.game_mode()
                if mode:
                    self.library.set_game(key, mode=mode)
                    return
                time.sleep(2)
        except Exception:  # noqa: BLE001
            log.exception("labelling the game failed")

    def _backfill_queues(self, wait_for: str | None = None) -> None:
        """Fill in the queue of recorded matches from the League client's history.
        After a game (`wait_for` = its key), retry until that game shows up there."""
        for attempt in range(4 if wait_for else 1):
            if wait_for:
                time.sleep(20 + attempt * 40)  # the client adds the game a little after it ends
            try:
                history = lcu.recent_games()
                if not history:
                    continue
                games = {g["key"]: g for g in self.library.games_all()}
                found = lcu.match_history(games, history)
                for key, info in found.items():
                    self.library.set_game(key, **info)
                if found:
                    log.info("labelled %d matches from the League client", len(found))
                    self.library.version += 1
                if not wait_for or wait_for in found or (games.get(wait_for) or {}).get("queue") is not None:
                    return
            except Exception:  # noqa: BLE001
                log.exception("queue backfill failed")
                return

    def _upgrade_library(self) -> None:
        threading.Thread(target=self._backfill_queues, daemon=True, name="queues").start()
        try:
            added = self.library.import_sidecars()
            upgraded = self.library.upgrade_old_games()
            if added or upgraded:
                log.info("library: %d matches restored from JSON, %d older matches opened up to the editor",
                         added, upgraded)
                self.library.version += 1
        except Exception:  # noqa: BLE001
            log.exception("library upgrade failed")

    def keep_game(self, game_key: str, keep: bool) -> bool:
        """Ask mode: keep a game's recording, or discard its videos (stats stay)."""
        game = next((g for g in self.library.games() if g.get("key") == game_key), None)
        if game is None:
            return False
        if keep:
            self.library.set_game(game_key, pending=False)
            return True
        for c in self.library.items():
            if c.get("game") == game_key:
                self.library.delete(c["id"])
        self.library.set_game(game_key, pending=False, discarded=True, video=None, moments=[])
        self._notify("Game discarded", toast=False)
        return True

    def clip_project(self, clip_id: str) -> str | None:
        """Open any clip in the editor: a small project whose 'full video' is the clip,
        starting with the whole clip as one picked moment."""
        path = self.library.path(clip_id)
        if not path:
            return None
        whole = next((g["key"] for g in self.library.games_all() if g.get("video") == path.name), None)
        if whole:  # a full-game recording already has its match in the editor
            return whole
        key = "edit-" + re.sub(r"[^A-Za-z0-9]+", "-", path.stem)[:80]
        meta = self.library.meta(path.name)
        match = next((g for g in self.library.games_all() if g.get("key") == meta.get("game")), {})
        dur = meta.get("duration") or probe_duration(self.ffmpeg, path) or 30
        info = {k: match[k] for k in ("champion", "champion_id", "skin_id", "result", "kills", "deaths", "assists",
                                      "started", "mode") if k in match}
        info.setdefault("champion", meta.get("champion"))
        info.setdefault("started", meta.get("created", time.time()))
        # of_game: the clip's own game, so videos made from it are saved with that game (its folder in Clips)
        self.library.set_game(key, **info, edit_of=path.name, of_game=meta.get("game"), title=meta.get("title") or path.stem,
                              video=path.name, video_t0=0,
                              moments=[{"id": "whole", "start": 0, "end": float(dur), "key": float(dur) / 2,
                                        "title": meta.get("title") or "Clip", "kind": meta.get("kind", "manual"),
                                        "kinds": [meta.get("kind", "manual")], "score": meta.get("score"),
                                        "tags": [], "game_time": None, "picked": True}])
        return key

    def update_moments(self, game_key: str, moments: list) -> bool:
        """Save edits from the editor (ranges, picks, added moments)."""
        clean = []
        for m in moments[:500]:
            if not isinstance(m, dict):
                continue
            try:
                start, end = float(m["start"]), float(m["end"])
            except (KeyError, TypeError, ValueError):
                continue
            if end - start < 0.5:
                continue
            clean.append({"id": str(m.get("id", ""))[:16], "start": start, "end": end,
                          "key": float(m.get("key", start)), "title": str(m.get("title", "Moment"))[:120],
                          "kind": str(m.get("kind", "manual"))[:20], "score": m.get("score"),
                          "kinds": [str(k)[:20] for k in (m.get("kinds") or [])][:10],
                          "tags": [str(t)[:60] for t in (m.get("tags") or [])][:10],
                          "game_time": m.get("game_time"), "picked": bool(m.get("picked"))})
        self.library.set_game(game_key, moments=clean)
        return True

    def rank(self, game_key: str) -> dict | None:
        """Rank for a ranked game's title card: the one saved when it was played, or (for
        games from before CLIPCO saved ranks) the account's rank now, if the client is open."""
        game = next((g for g in self.library.games() if g.get("key") == game_key), None)
        if not game or game.get("queue_group") not in lcu.RANK_QUEUES:
            return None
        if game.get("rank"):
            return game["rank"]
        rank = lcu.current_rank(game["queue_group"])
        if rank:
            self.library.set_game(game_key, rank=rank)
        return rank

    def _title_card(self, game: dict, mode: str = "", show_rank: bool = False) -> dict:
        """Champion name + splash art, game mode, result, KDA, date and (if wanted) rank for a reel's intro."""
        champ = game.get("champion")
        bits = []
        if game.get("kills") is not None:
            bits.append(f"{game['kills']} / {game['deaths']} / {game['assists']}")
        if game.get("started"):
            bits.append(time.strftime("%a %d %b %Y", time.localtime(game["started"])))
        art = None
        if champ:
            try:
                art = self.ddragon.splash(champ, game.get("skin_id"))
            except Exception:  # the card still works without art
                log.exception("splash art")
        rank = self.rank(game["key"]) if show_rank and game.get("key") else None
        return {"name": champ or "Highlights",
                "result": {"win": "Victory", "lose": "Defeat"}.get(game.get("result"), "Highlights" if champ else ""),
                "sub": "  ·  ".join(bits) or "CLIPCO", "art": art,
                "mode": (mode or game.get("queue_name") or "").strip()[:40],
                "rank": lcu.rank_text(rank), "tier": (rank or {}).get("tier", "")}

    # -- music for highlight videos ----------------------------------------------
    BUILTIN_MUSIC = {"rise": "Rise · upbeat", "glide": "Glide · chill", "clutch": "Clutch · heavy",
                     "knowmyname": "Know My Name"}

    @staticmethod
    def _music_dir() -> Path:
        return DATA_DIR / "music"

    def music(self) -> list[dict]:
        """Tracks to put under highlight videos: CLIPCO's own, then the user's."""
        out = [{"id": k, "name": v, "builtin": True} for k, v in self.BUILTIN_MUSIC.items()
               if (MUSIC_DIR / f"{k}.m4a").exists()]
        folder = self._music_dir()
        if folder.exists():
            for p in sorted(folder.iterdir(), key=lambda p: p.name.casefold()):
                if p.suffix.lower() in MUSIC_TYPES:
                    out.append({"id": "user:" + p.name, "name": p.stem, "builtin": False})
        return out

    def music_path(self, music_id: str) -> Path | None:
        if music_id in self.BUILTIN_MUSIC:
            p = MUSIC_DIR / f"{music_id}.m4a"
        elif music_id.startswith("user:"):
            p = self._music_dir() / Path(music_id[5:]).name
            if p.suffix.lower() not in MUSIC_TYPES or p.parent != self._music_dir():
                return None
        else:
            return None
        return p if p.is_file() else None

    def add_music(self, src: str) -> str | None:
        """Copy a song the user picked into CLIPCO's music folder."""
        p = Path(src)
        if not p.is_file() or p.suffix.lower() not in MUSIC_TYPES or p.stat().st_size > 200_000_000:
            return None
        folder = self._music_dir()
        folder.mkdir(parents=True, exist_ok=True)
        dest = folder / _safe(p.name)
        if p.resolve() != dest.resolve():
            shutil.copy2(p, dest)
        return "user:" + dest.name

    def remove_music(self, music_id: str) -> bool:
        if not music_id.startswith("user:"):
            return False
        p = self.music_path(music_id)
        if p:
            p.unlink(missing_ok=True)
        return bool(p)

    def _music_opts(self, music: dict | None) -> dict | None:
        if not isinstance(music, dict):
            return None
        path = self.music_path(str(music.get("id", "")))
        if not path:
            return None
        def num(k, default, lo, hi):  # finite and in range, whatever the page sent
            v = float(music.get(k, default) or 0)
            return min(hi, max(lo, v)) if math.isfinite(v) else default
        try:
            return {"path": path, "volume": num("volume", 0.6, 0, 1.5), "game": num("game", 1.0, 0, 1.5),
                    "start": num("start", 0, 0, 36000), "at": num("at", 0, 0, 36000),
                    "duck": bool(music.get("duck", True))}
        except (TypeError, ValueError):
            return None

    def _parts(self, game_key: str, ranges: list) -> tuple[dict | None, list]:
        """The game and its (video, start, length) ranges, from the editor's [start, end] list."""
        game = next((g for g in self.library.games() if g.get("key") == game_key), None)
        video = self.library.path(game["video"]) if game and game.get("video") else None
        if not video or not self.ffmpeg:
            return game, []
        parts = []
        for r in ranges[:60]:
            try:
                a, b = max(0.0, float(r[0])), float(r[1])
            except (TypeError, ValueError, IndexError):
                continue
            if math.isfinite(a) and math.isfinite(b) and b - a >= 0.5:
                parts.append((video, a, b - a))
        return game, parts

    def loudness(self, game_key: str, ranges: list) -> float | None:
        """Average game loudness (dB) of these ranges, so the editor's preview ducks like the export."""
        _, parts = self._parts(game_key, ranges)
        return edit.game_loudness(self.ffmpeg, parts) if parts else None

    def export_highlights(self, game_key: str, ranges: list, intro: bool, title: str = "",
                          music: dict | None = None, vertical: float | None = None,
                          mode: str = "", show_rank: bool = False, batch: tuple[int, int] | None = None) -> bool:
        """Cut the picked moments (seconds into the full-game video) into one video.
        `batch` (i, n): this is video i of n exported one by one; only the last one notifies."""
        game, parts = self._parts(game_key, ranges)
        if not parts:
            return False
        self._taste_export(game, ranges)
        return self._export_parts(game, game_key, parts, intro, title, music, vertical, mode, show_rank, batch)

    def _taste_export(self, game: dict | None, ranges: list) -> None:
        """You exported these moments (+1 for their kinds); pre-picked ones you unticked get -0.5."""
        try:
            t0 = (game or {}).get("video_t0") or 0
            spans = [(float(r[0]), float(r[1])) for r in ranges]
            video = self.library.path(game["video"]) if game and game.get("video") else None
            seen = []
            for m in (game or {}).get("moments") or []:
                if m.get("kind") not in cut.KINDS:
                    continue
                a, b = m["start"] - t0, m["end"] - t0
                weight = +1.0 if any(x < b and a < y for x, y in spans) else -0.5 if m.get("picked") else 0
                if weight:
                    key = f"{game.get('key')}:{m.get('id')}"
                    self.taste.note(m.get("kinds") or [m.get("kind")], weight)
                    self.taste.add_example({**m, "length": b - a}, weight, key=key)
                    if video:
                        seen.append((key, video, a, (m.get("key") or m["start"]) - m["start"]))
            self._see_later(seen)
        except Exception:  # noqa: BLE001
            log.exception("taste")

    def _export_parts(self, game: dict | None, game_key: str | None, parts: list, intro: bool, title: str = "",
                      music: dict | None = None, vertical: float | None = None, mode: str = "",
                      show_rank: bool = False, batch: tuple[int, int] | None = None, made: str = "editor",
                      done_text: str = "Your highlight video is ready", cleanup: Path | None = None,
                      card: dict | None = None) -> bool:
        """Join parts ((path, start, length) or whole files) into one highlight video, in the export queue."""
        game = game or {}
        ticket = next(self._export_tickets)  # several exports wait their turn instead of sharing the CPU

        def run():
            with self._export_cv:
                self._export_cv.wait_for(lambda: self._export_next == ticket)
            try:
                with self._task(f"Making video {batch[0]} of {batch[1]}…" if batch else "Making your highlight video…"):
                    try:
                        build()
                    except Exception:  # noqa: BLE001
                        log.exception("export failed")
                        self._notify("Making your highlight video failed", error=True)
            finally:
                if cleanup:
                    shutil.rmtree(cleanup, ignore_errors=True)
                with self._export_cv:
                    self._export_next += 1
                    self._export_cv.notify_all()

        def build():
            champ = game.get("champion")
            card_ = card or (self._title_card(game, mode, show_rank) if intro else None)
            stamp = time.strftime("%Y-%m-%d %H.%M.%S")
            name = title.strip()[:100]
            out = self.settings.output_dir / _safe(f"{stamp} {name or 'Highlights'}{' - ' + champ if champ else ''}.mp4")
            if not edit.build_reel(self._edit_cfg(), parts, out, DATA_DIR / "reel", card_, self._music_opts(music),
                                   vertical):
                raise RuntimeError("export failed")
            dur = probe_duration(self.ffmpeg, out)
            make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg",
                           min(dur / 2, (edit.CARD_SECONDS if intro else 0) + parts[0][2] / 2))
            self.library.add(out, title=name or f"Highlights ({len(parts)} moment{'s' if len(parts) != 1 else ''})",
                             kind="reel", made=made, champion=champ, duration=dur, game=game.get("of_game") or game_key)
            self._enforce_storage(keep=out.name)
            if not batch:
                self._notify(done_text, page="library")
            elif batch[0] >= batch[1]:
                self._notify(f"All {batch[1]} videos are ready", page="library")

        threading.Thread(target=run, daemon=True, name="export").start()
        return True

    def review(self, key: str) -> dict:
        """A recorded game's kills and objectives for the editor's markers and Review: logged during the
        game (1.20 on), or else fetched once from the League client's match history (older games)."""
        g = next((x for x in self.library.games_all() if x.get("key") == key), None)
        if not g:
            return {"events": [], "source": None}
        board = (g.get("board") or {}).get("players") or []
        me_team = g.get("me_team") or next((p.get("team") for p in board if p.get("me")), None)
        out = {"events": g.get("events") or [], "source": "live", "me_team": me_team, "clock0": g.get("clock0")}
        if out["events"]:
            return out
        if g.get("events_client"):
            return {**out, "events": g["events_client"], "source": "client"}
        tried = self._review_tried.get(key, 0)
        if time.time() - tried < 60 or (self.in_game and key == self.game_key):
            return {**out, "source": None}
        self._review_tried[key] = time.time()
        try:
            if not g.get("game_id"):
                self._backfill_queues()  # finds the game in the client's history, if it's open
                g = next((x for x in self.library.games_all() if x.get("key") == key), g)
            r = lcu.game_timeline(g.get("game_id"), self.ddragon.champion_name, g.get("player")) if g.get("game_id") else None
        except Exception:  # noqa: BLE001
            log.exception("match timeline from the League client failed")
            r = None
        if not r or not r["events"]:
            return {**out, "source": None}
        events, me_team = r["events"], r.get("me_team") or me_team
        if not any(e.get("me") for e in events) and g.get("champion"):  # older games don't know your name
            champ = g["champion"]
            for e in events:
                if e["type"] == "kill":
                    e["me"] = ("kill" if e.get("killer") == champ else "death" if e.get("victim") == champ
                               else "assist" if champ in (e.get("assists") or []) else None)
            if not me_team:
                me_team = next((e.get("team") for e in events if e.get("me") == "kill"), None) or                           next((e.get("vteam") for e in events if e.get("me") == "death"), None)
        self.library.set_game(key, events_client=events, me_team=me_team)
        return {**out, "events": events, "source": "client", "me_team": me_team}

    def frame(self, game_key: str, t: float) -> Path | None:
        """A small still from the full-game video at t seconds (cached), for the editor."""
        game = next((g for g in self.library.games() if g.get("key") == game_key), None)
        video = self.library.path(game["video"]) if game and game.get("video") else None
        if not video or not self.ffmpeg:
            return None
        if not math.isfinite(t):
            return None
        t = max(0, int(t))
        out = DATA_DIR / "frames" / _safe(video.stem) / f"{t}-960.jpg"
        if not out.exists():
            out.parent.mkdir(parents=True, exist_ok=True)
            run = edit.run_quiet([self.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-ss", str(t),
                                  "-i", str(video), "-frames:v", "1", "-vf", "scale=960:-2", "-q:v", "4",
                                  str(out)], timeout=20)
            if run.returncode != 0 or not out.exists():
                return None
        return out

    # -- clips -----------------------------------------------------------------
    def _smart_wants(self, m: dict, which: str = "smart") -> bool:
        """Is this moment a highlight for the Smart clipper's video ("smart") or for Clips ("clips")?
        Each has its own "What to keep" and plays. Clips you saved yourself always count; otherwise a
        kind of play that's on and clears "What to keep" (assists and deaths count whenever they're on)."""
        s, kind = self.settings, m.get("kind")
        if kind == "manual":
            return True
        kinds, level = PICKS[which]
        if not any(s[kinds[k]] for k in m.get("kinds") or [kind] if k in kinds):
            return False  # not a kind of play it includes (e.g. "only kills")
        score = (m.get("score") or 0) * self._likes(m)
        return kind in ("death", "assist") or score >= THRESHOLDS[s[level]]

    def _likes(self, item) -> float:
        """Learn what I like: how much to boost (or lower) a play's score for you. Once the personal keep
        model has enough examples it decides (0.5..1.5, from the play's details and, with the vision
        model, how it looks); until then each kind of play is nudged 0.6..1.6 by what you've kept,
        favorited, exported and deleted."""
        if not self.settings["learn"]:
            return 1.0
        if isinstance(item, dict):
            p = self.taste.keep_chance(item)
            if p is not None:
                return round(0.5 + p, 3)
            item = item.get("kinds") or [item.get("kind")]
        return self.taste.factor(item)

    def _on_window(self, start: float, end: float, meta: dict) -> None:
        """A finished highlight window:
        - Full game: a marker for the editor (every moment; you filter there).
        - Clips: a clip file, when it's a highlight (clears "What to keep", a kind of play that's on).
        - Smart clipper without Full game: the clip file (or, without Clips, a copy kept aside, not in
          your library) goes into the highlight video it makes after the game. With Full game, it picks
          from the markers once the full game is saved."""
        session, s = self.session, self.settings
        if not session:
            return
        full = session.mode == "editor"
        if full:
            self._add_moment(start, end, meta)
        to_video = s["rec_auto"] and not full and self._smart_wants(meta, "smart")
        if s["rec_clips"] and self._smart_wants(meta, "clips"):
            self._save_auto(start, end, meta, smart=to_video)  # the clip file goes in the video too
        elif to_video:
            self._smart_keep(session, start, end, meta)

    def _collect_threshold(self, full: bool) -> float:
        """Full game marks everything; otherwise the less picky of Clips and the Smart clipper."""
        s = self.settings
        return THRESHOLDS["everything"] if full else min(THRESHOLDS[s["sensitivity"]], THRESHOLDS[s["smart_sensitivity"]])

    def _smart_keep(self, session, start: float, end: float, meta: dict) -> None:
        d = DATA_DIR / "smart" / _safe(self.game_key or "game")
        d.mkdir(parents=True, exist_ok=True)
        out = d / f"{len(self._smart_parts):03d}.mp4"
        clip_start = session.save_range(out, start, end)
        if clip_start is not None:
            self._smart_parts.append((start, out, self._part_meta(meta, clip_start)))
            self.game_clips.append({"title": meta["title"], "kind": meta["kind"],
                                    "score": meta.get("score") or 5, "at": start})
            self._notify(f"Highlight: {meta['title']}", toast=False)

    def _smart_settings(self, game: dict) -> dict:
        """Your Settings › Editor defaults, for the video the Smart clipper makes."""
        s = self.settings
        music = None
        if s["editor_music"]:
            music = {"id": s["editor_music"], "volume": s["editor_music_volume"] / 100,
                     "game": s["editor_game_volume"] / 100, "start": 0, "at": 0, "duck": True}
        ranked = "rank" in str(game.get("queue_name") or "").lower()
        return {"intro": True, "music": music, "mode": game.get("queue_name") or "",
                "show_rank": bool(s["editor_rank"] and ranked)}

    @staticmethod
    @staticmethod
    def _later(seconds: float, fn) -> None:
        t = threading.Timer(seconds, fn)
        t.daemon = True  # never holds up quitting
        t.start()

    def _weekly_check(self) -> None:
        """Best of the week: the first time CLIPCO runs after a week ends (Monday to Sunday), it makes a
        montage of that week's top plays. Never during a game; once per week."""
        if not self.settings["weekly"] or self.in_game or not self.ffmpeg:
            return
        now = time.localtime()
        monday = time.mktime((now.tm_year, now.tm_mon, now.tm_mday - now.tm_wday, 0, 0, 0, 0, 0, -1))
        start, end = monday - 7 * 86400, monday
        mark = DATA_DIR / "weekly.json"
        try:
            done = json.loads(mark.read_text()).get("week")
        except (OSError, ValueError):
            done = None
        week = time.strftime("%Y-%m-%d", time.localtime(start))
        if done == week:
            return
        mark.parent.mkdir(parents=True, exist_ok=True)
        mark.write_text(json.dumps({"week": week}))
        self.make_weekly(start, end)

    def make_weekly(self, start: float | None = None, end: float | None = None) -> bool:
        """A montage of the top plays between start and end (default: the last 7 days), from your full
        games' moments and, for games without one, the Smart clipper's clips. About 2 minutes."""
        end = end or time.time()
        start = start or end - 7 * 86400
        games = [g for g in self.library.games() if start <= (g.get("started") or 0) < end]
        parts: list = []
        with_video = set()
        for g in games:
            video = self.library.path(g["video"]) if g.get("video") else None
            if not video:
                continue
            with_video.add(g.get("key"))
            moments = [m for m in g.get("moments") or [] if m.get("kind") not in ("death", "assist", "manual")
                       and self._smart_wants(m)]
            for p in self._moment_parts(g, video, moments):
                p.manual = False  # in a weekly montage, only the best plays count
                parts.append(p)
        for c in self.library.items():
            at = c.get("match_started") or c.get("created") or 0
            if not (start <= at < end) or c["kind"] not in cut.KINDS or c["kind"] in ("death", "assist")                     or c.get("game") in with_video:
                continue
            path = self.library.path(c["id"])
            if path and c.get("duration"):
                score = (c.get("score") or 0) * self._likes(c)
                parts.append(cut.Part(path, 0.0, c["duration"], c["duration"] * 0.65, score, c["kind"], [c["kind"]],
                                      False, c.get("created") or at, info=dict(c)))
        if len(parts) < 3:
            log.info("best of the week: only %d plays, no video", len(parts))
            return False
        parts = sorted(sorted(parts, key=lambda p: -(p.score or 0))[:30], key=lambda p: p.at)
        champs = collections.Counter(g.get("champion") for g in games if g.get("champion"))
        champ = champs.most_common(1)[0][0] if champs else None
        a, b = time.localtime(start), time.localtime(end - 1)
        span = (f"{a.tm_mday} – {b.tm_mday} {time.strftime('%b', b)}" if a.tm_mon == b.tm_mon
                else f"{a.tm_mday} {time.strftime('%b', a)} – {b.tm_mday} {time.strftime('%b', b)}")
        art = None
        if champ:
            try:
                art = self.ddragon.splash(champ, None)
            except Exception:  # noqa: BLE001
                log.exception("splash art")
        card = {"name": "Best of the week", "result": span, "art": art, "mode": "", "rank": "", "tier": "",
                "sub": f"{len(games)} game{'s' if len(games) != 1 else ''}" + (f"  ·  mostly {champ}" if champ else "")}
        game = {"champion": champ, "key": None}
        threading.Thread(target=self._smart_compose, daemon=True, name="weekly", args=(game, None, parts), kwargs={
            "card": card, "title": f"Best of the week · {span}", "length": 120,
            "done_text": "Your Best of the week video is ready"}).start()
        return True

    @staticmethod
    def _part_meta(meta: dict, clip_start: float) -> dict:
        return {"key": max(0.0, (meta.get("key_at") or clip_start) - clip_start), "score": meta.get("score") or 0,
                "kind": meta.get("kind"), "kinds": meta.get("kinds") or [meta.get("kind")],
                "manual": meta.get("kind") == "manual"}

    def _smart_video(self, game_key: str) -> None:
        """Full game + Smart clipper: once the full game is saved, its best moments (and every clip you
        saved) become one highlight video: tighter cuts, your length target, cut to the beat."""
        game = next((g for g in self.library.games() if g.get("key") == game_key), None)
        video = self.library.path(game["video"]) if game and game.get("video") else None
        if not video:
            return
        parts = self._moment_parts(game, video, [m for m in game.get("moments") or [] if self._smart_wants(m)])
        if not parts:
            self._notify("No highlights this game, so the Smart clipper made no video", toast=False)
            return
        self._smart_compose(game, game_key, parts)

    def smart_video_now(self, game_key: str) -> bool:
        """Editor › a game › Make a highlight video: what the Smart clipper would have made."""
        game = next((g for g in self.library.games() if g.get("key") == game_key), None)
        if not game or not game.get("video") or not self.ffmpeg:
            return False
        threading.Thread(target=self._smart_video, args=(game_key,), daemon=True, name="smart-now").start()
        return True

    def _moment_parts(self, game: dict, video: Path, moments: list) -> list:
        """Moments (wall clock) as parts of the full-game video; overlapping ones play as one."""
        t0 = game.get("video_t0") or 0
        total = probe_duration(self.ffmpeg, video) or 0
        parts: list = []
        for m in sorted(moments, key=lambda m: m.get("start", 0)):
            a, b = max(0.0, m["start"] - t0), m["end"] - t0
            if total:
                b = min(b, total)
            if b - a < 0.5:
                continue
            key = (m.get("key") or m["start"]) - t0
            score = (m.get("score") or 0) * self._likes(m)
            last = parts[-1] if parts else None
            if last and a <= last.start + last.length + 1:  # overlaps the previous one: merge
                end = max(last.start + last.length, b)
                if score > last.score:
                    last.key, last.score, last.kind = key - last.start, score, m.get("kind")
                last.length = end - last.start
                last.manual = last.manual or m.get("kind") == "manual"
                last.kinds = sorted(set(last.kinds) | set(m.get("kinds") or [m.get("kind")]))
                continue
            parts.append(cut.Part(video, a, b - a, key - a, score, m.get("kind") or "kill",
                                  list(m.get("kinds") or [m.get("kind")]), m.get("kind") == "manual", m["start"],
                                  info={**m, "length": b - a}))
        for p in parts:  # how much footage there is around each part (beat sync can use it)
            p.room_before = p.start
            p.room_after = max(0.0, (total or p.start + p.length) - p.start - p.length)
        return parts

    def _smart_from_clips(self, game_key: str | None, kept: list, temp: Path) -> None:
        """Without Full game: the highlights kept during the game (plus your saved clips)."""
        parts = []
        for start, path, meta in sorted(kept, key=lambda x: x[0]):
            dur = probe_duration(self.ffmpeg, path) if path.exists() else 0
            if dur and dur >= 0.5:
                info = {**meta, "length": dur}
                score = (meta.get("score") or 0) * self._likes(info)
                parts.append(cut.Part(path, 0.0, dur, min(meta.get("key", dur / 2), dur), score, meta.get("kind") or "kill",
                                      list(meta.get("kinds") or []), bool(meta.get("manual")), start, info=info))
        if not parts:
            shutil.rmtree(temp, ignore_errors=True)
            return
        game = next((g for g in self.library.games() if g.get("key") == game_key), None) or {"key": game_key}
        game.setdefault("champion", self.champion)
        self._smart_compose(game, game_key, parts, cleanup=temp)

    def _dead_for(self, game: dict, parts: list) -> list:
        """The times you were dead (HP 0) in this game, in the parts' own time base (video seconds for a
        full game; nothing for separate clip files, which the screen check covers)."""
        dead = (game or {}).get("dead") or []
        if not dead or not parts or not game.get("video_t0"):
            return []
        if any(p.path.name != game.get("video") for p in parts):
            return []
        t0 = game["video_t0"]
        return [(a - t0, b - t0) for a, b in dead]

    def _look(self, parts: list) -> None:
        """The vision model (if on): frames of each play, then each score is set again with what they show.
        With a trained keep model it decides; otherwise more action on screen means a little higher."""
        if not self.settings["vision"] or not eyes.ready() or not parts:
            return
        with self._vision_lock:
            res, peak = eyes.analyze(self.ffmpeg, [{"id": i, "path": p.path, "start": p.start, "key": p.key}
                                                   for i, p in enumerate(parts)])
        for i, p in enumerate(parts):
            vis = res.get(str(i))
            if not vis or p.manual:
                continue
            p.info["vis"] = vis
            raw = float(p.info.get("score") or 0)
            chance = self.taste.keep_chance(p.info) if self.settings["learn"] else None
            if chance is not None:
                p.score = raw * (0.5 + chance)
            else:
                action = min(1.0, vis.get("motion", 0) * 1.5 + vis.get("flash", 0))
                p.score = p.score * (0.85 + 0.3 * action)

    def _smart_compose(self, game: dict, game_key: str | None, parts: list, cleanup: Path | None = None,
                       card: dict | None = None, title: str = "", length: int | None = None,
                       done_text: str = "Your Smart clipper highlight video is ready") -> None:
        """Tighter cuts -> length target -> cut to the beat -> export (with the title card and music)."""
        s = self.settings
        opts = self._smart_settings(game)
        try:
            self._look(parts)
            cut.avoid_dead(parts, self.ffmpeg, dead_times=self._dead_for(game, parts))
            for p in sorted(parts, key=lambda p: -p.score):  # every candidate, best first
                vis = p.info.get("vis") or {}
                log.info("smart candidate: %-40s score %5.1f (was %4.1f)%s", str(p.info.get("title") or p.kind)[:40], p.score,
                         float(p.info.get("score") or 0), f"  motion {vis['motion']:.2f} flash {vis['flash']:.2f}" if vis else "")
            if s["smart_tight"]:
                cut.tighten_parts(self.ffmpeg, parts)
            parts = cut.fit_length(parts, s["smart_length"] if length is None else length)
            music = opts.get("music")
            song = self.music_path(music["id"]) if music else None
            if song and s["smart_beat"]:
                peaks, _ = cut.song_peaks(self.ffmpeg, song)
                card_s = edit.CARD_SECONDS if opts.get("intro") else 0.0
                d0, hits = cut.beat_sync(parts, cut.song_drops(peaks), card_s)
                if hits:  # the first part starts on drop d0
                    off = card_s - d0
                    music["at"], music["start"] = max(0.0, off), max(0.0, -off)
                    log.info("beat sync: %d of %d cuts on a drop", hits, len(parts))
        except Exception:  # noqa: BLE001 -- a plain video is better than none
            log.exception("smart compose")
        for p in parts:  # what went in, and why (CLIPCO's log)
            vis = p.info.get("vis") or {}
            log.info("smart video: %-40s score %5.1f (was %4.1f) %5.1fs%s", str(p.info.get("title") or p.kind)[:40],
                     p.score, float(p.info.get("score") or 0), p.length,
                     f"  motion {vis['motion']:.2f} flash {vis['flash']:.2f}" if vis else "")
        self._export_parts(game, game_key, [p.tuple() for p in parts], made="smart", done_text=done_text,
                           cleanup=cleanup, card=card, title=title, **opts)

    def _save_auto(self, start: float, end: float, meta: dict, smart: bool = False) -> None:
        self._save(start, end, meta["title"], meta["kind"], meta["key_at"],
                   score=meta["score"], tags=meta["tags"], smart=smart)

    def save_manual(self) -> bool:
        if not self.session:
            self._notify("Not recording — clips are available during a game", error=True)
            return False
        if self.settings["sound_on_save"]:
            play_sound(SOUND_SAVED)  # instant feedback while you're in game
        now = time.time()
        marked = False
        if self.session.ring_seconds is None and self.game_key:  # Full game: mark it for the editor
            secs = self.settings["manual_seconds"]
            self._add_moment(now - secs, now, {"key_at": now - 2, "title": "Saved moment",
                                               "kind": "manual", "score": None, "tags": []})
            marked = True
        if not self.settings["rec_clips"]:
            if not marked and self.settings["rec_auto"]:  # only the Smart clipper: it goes in its video
                secs, session = self.settings["manual_seconds"], self.session
                threading.Thread(target=self._smart_keep, daemon=True, args=(
                    session, now - secs, now, {"title": "Saved moment", "kind": "manual", "score": None})).start()
                return True
            if not marked:
                self._notify("Shortcut clips are off. Turn on Clips in Settings", error=True)
            return marked
        threading.Thread(target=self._save, daemon=True,
                         args=(now - self.settings["manual_seconds"], now, "Saved moment",
                               "manual", now - 2)).start()
        return True

    def _save(self, start: float, end: float, title: str, kind: str, key_at: float,
              score: float | None = None, tags: list | None = None, smart: bool = False) -> None:
        session = self.session
        if not session:
            return
        champ = self.champion
        stamp = time.strftime("%Y-%m-%d %H.%M.%S")
        out = self.settings.output_dir / _safe(f"{stamp} {title}{' - ' + champ if champ else ''}.mp4")
        out.parent.mkdir(parents=True, exist_ok=True)
        clip_start = session.save_range(out, start, end)
        if clip_start is None:
            self._notify("Couldn't save clip", error=True)
            return
        dur = probe_duration(self.ffmpeg, out) or (end - start)
        make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg",
                       min(max(key_at - clip_start, 0.5), dur - 0.2))
        self.library.add(out, title=title, kind=kind, champion=champ, duration=dur,
                         score=score, tags=tags or [], game=self.game_key,
                         game_time=self.game_clock(key_at))
        self.game_clips.append({"path": out, "title": title, "kind": kind,
                                "score": score if score is not None else 5,
                                "at": start})
        if smart or (kind == "manual" and session.mode != "editor" and self.settings["rec_auto"]):
            self._smart_parts.append((start, out, self._part_meta(  # also goes in the Smart clipper's video
                {"kind": kind, "score": score, "key_at": key_at, "kinds": [kind]}, clip_start)))
        self._enforce_storage(keep=out.name)
        self._notify(f"Saved: {title}")

    def _make_reel(self, clips: list[dict], champ: str | None, game_key: str | None = None) -> None:
        """Stitch the game's best clips (in game order) into one video."""
        best = sorted(clips, key=lambda c: -c["score"])[:REEL_MAX_CLIPS]
        best = [c for c in sorted(best, key=lambda c: c["at"]) if c["path"].exists()]
        if len(best) < 2:
            return
        with self._task("Making highlight reel…"):
            stamp = time.strftime("%Y-%m-%d %H.%M")
            name = f"{stamp} Highlight reel{' - ' + champ if champ else ''}.mp4"
            out = self.settings.output_dir / _safe(name)
            if not concat(self.ffmpeg, [c["path"] for c in best], out, DATA_DIR / "reel"):
                self._notify("Couldn't make the highlight reel", error=True)
                return
            dur = probe_duration(self.ffmpeg, out)
            top = max(best, key=lambda c: c["score"])["path"]
            thumb = self.library.thumbs / f"{top.stem}.jpg"
            if thumb.exists():
                shutil.copyfile(thumb, self.library.thumbs / f"{out.stem}.jpg")
            self.library.add(out, title=f"Highlight reel ({len(best)} plays)", kind="reel",
                             champion=champ, duration=dur, game=game_key,
                             score=round(sum(c["score"] for c in best), 1))
            self._notify("Highlight reel ready")

    # -- editing & sharing ------------------------------------------------------
    def _edit_cfg(self):
        # Exports use x264 (much smaller files at the same quality) unless a game is running,
        # where the GPU encoder keeps exporting from costing frames.
        return CaptureConfig(ffmpeg=self.ffmpeg, encoder=self._encoder() if self.in_game else "libx264",
                             fps=self.settings["fps"], quality="high")

    def _job(self, label: str, fn) -> None:
        def run():
            with self._task(label):
                try:
                    fn()
                except Exception:  # noqa: BLE001
                    log.exception("%s failed", label)
                    self._notify(f"{label.rstrip('…')} failed", error=True)
        threading.Thread(target=run, daemon=True).start()

    def trim_clip(self, name: str, start: float, end: float) -> bool:
        src = self.library.path(name)
        if not src or not self.ffmpeg or end - start < 0.5:
            return False
        meta = self.library.meta(name)

        def work():
            title = (meta.get("title") or src.stem) + " (trimmed)"
            out = src.with_name(_safe(f"{src.stem} (trimmed).mp4"))
            if not edit.trim(self._edit_cfg(), src, out, start, end):
                raise RuntimeError("trim failed")
            dur = probe_duration(self.ffmpeg, out)
            make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg", dur / 2)
            keep = {k: meta[k] for k in ("kind", "made", "champion", "score", "tags", "game") if k in meta}
            self.library.add(out, **keep, title=title, duration=dur)
            self._notify(f"Saved trimmed copy: {title}")

        self._job("Trimming…", work)
        return True

    def export_clip(self, name: str, preset: str, focus: float = 0.5) -> bool:
        src = self.library.path(name)
        if not src or not self.ffmpeg:
            return False
        self._taste_clip(name, +0.5)  # shared or exported it: you liked it
        if preset == "copy":
            ok = copy_file_to_clipboard(src)
            self._notify("Copied — paste it into Discord or a chat" if ok else "Couldn't copy",
                         error=not ok, toast=False)
            return ok
        if preset not in ("discord", "vertical"):
            return False
        exports = self.settings.output_dir / "Exports"
        exports.mkdir(parents=True, exist_ok=True)
        suffix = " - Discord" if preset == "discord" else " - Vertical"
        out = exports / _safe(f"{src.stem}{suffix}.mp4")

        def work():
            cfg = self._edit_cfg()
            if preset == "discord":
                dur = self.library.meta(name).get("duration") or probe_duration(self.ffmpeg, src)
                try:
                    ok = edit.export_discord(cfg, src, out, dur)
                except edit.TooLongForDiscord as e:
                    mins = max(1, int(e.max_seconds // 60))
                    self._notify(f"Too long for Discord's {edit.DISCORD_LIMIT_MB} MB limit. "
                                 f"Trim it to under {mins} minutes, then try again.", error=True)
                    return
            else:
                ok = edit.export_vertical(cfg, src, out, focus)
            if not ok:
                raise RuntimeError("export failed")
            copied = copy_file_to_clipboard(out)
            what = "Discord version" if preset == "discord" else "Vertical video"
            size = out.stat().st_size / 1e6
            self._notify(f"{what} ready ({size:.1f} MB)" + (" — copied, just paste it" if copied else ""))
            self.last_export = str(out)

        self._job("Exporting for Discord…" if preset == "discord" else "Making vertical video…", work)
        return True

    def change_output(self, path: str, move: bool) -> bool:
        """Save future clips to `path`; optionally move the existing library there."""
        target = Path(path)
        try:
            target.mkdir(parents=True, exist_ok=True)
        except OSError:
            return False
        old = self.library
        if target.resolve() == old.folder.resolve():
            return True
        self.apply_settings({"output_dir": str(target)})
        if move:
            def work():
                n = old.move_to(target)
                self.library = Library(target)
                self.library.version = old.version + 1  # make open windows reload
                self._notify(f"Moved {n} video{'s' if n != 1 else ''} to {target}")
            self._job("Moving your clips…", work)
        return True

    def set_favorite(self, name: str, fav: bool) -> None:
        self.library.set_meta(name, fav=bool(fav))
        if fav:
            self._taste_clip(name, +1.0)

    def delete_clip(self, name: str) -> None:
        """You deleted it yourself (not the storage cleanup): a small "less of this"."""
        self._taste_clip(name, -1.0)
        self.library.delete(name)

    def _taste_clip(self, name: str, weight: float) -> None:
        meta = self.library.meta(name)
        if meta.get("kind") in cut.KINDS:
            self.taste.note(meta["kind"], weight)
            self.taste.add_example(meta, weight, key=name)
            path = self.library.path(name)
            if path and meta.get("duration"):
                self._see_later([(name, path, 0.0, meta["duration"] * 0.65)])

    def _see_later(self, items: list) -> None:
        """Vision model on: what the plays you just rated look like, for the keep model (background)."""
        if not self.settings["vision"] or not self.settings["learn"] or not eyes.ready() or not items:
            return

        def run():
            with self._vision_lock:
                res, _ = eyes.analyze(self.ffmpeg, [{"id": k, "path": p, "start": a, "key": key} for k, p, a, key in items])
            for k, vis in res.items():
                self.taste.add_visual(k, vis)
        threading.Thread(target=run, daemon=True, name="vision-label").start()

    def _cleanup(self) -> None:
        try:
            n = self.library.delete_older_than(int(self.settings["auto_delete_days"]))
            if n:
                log.info("auto-cleanup removed %d old clips", n)
            self._enforce_storage()
        except Exception:  # noqa: BLE001
            log.exception("cleanup failed")

    def _enforce_storage(self, keep: str | None = None) -> None:
        """Keep the video folder under the storage limit the way the user chose: delete
        automatically (oldest, biggest or clips only), or leave everything and ask after the game."""
        limit_gb = self.settings["storage_limit_gb"]
        limit, policy = int(limit_gb * 1024**3), self.settings["storage_full"]
        if policy == "ask":
            over = self.library.over_limit(limit)
        else:
            over = self.library.enforce_limit(limit, "biggest" if policy == "biggest" else "oldest",
                                              clips_only=policy == "clips", keep={keep} if keep else None)
        if over <= 0:
            self._storage_warned = False
        elif not self.in_game and not self._storage_warned:  # never interrupt a game
            self._storage_warned = True
            self._notify(f"Storage full: {over / 1024**3:.1f} GB over your {limit_gb} GB limit. "
                         "Open CLIPCO to choose what to delete", page="home")

    def storage_over(self) -> int:
        """Bytes over the storage limit, recounted only when the library or the limit changes."""
        key = (self.library.version, self.settings["storage_limit_gb"], id(self.library))
        if getattr(self, "_over_cache", (None, 0))[0] != key:
            self._over_cache = (key, self.library.over_limit(int(self.settings["storage_limit_gb"] * 1024**3)))
        return self._over_cache[1]

    def _session_summary(self, clips: list[dict]) -> None:
        """One notification after each game: result, how many highlights, the best one."""
        info = {}
        if self.game_key:
            info = next((g for g in self.library.games() if g.get("key") == self.game_key), {}) or {}
        result = {"win": "Victory", "lose": "Defeat"}.get(info.get("result"), "Game over")
        kda = (f" · {info['kills']}/{info['deaths']}/{info['assists']}"
               if info.get("kills") is not None else "")
        editor = self.settings["rec_full"]
        highlights = [c for c in clips if c.get("kind") not in ("manual", "death", "assist")
                      and bool(c.get("marker")) == editor]
        noun = "key moment" if editor else "highlight"
        if highlights:
            best = max(highlights, key=lambda c: c["score"])
            text = (f"{result}{kda} · {len(highlights)} {noun}{'s' if len(highlights) != 1 else ''}"
                    f" · best: {best['title']}" + (" · making your highlight video" if self.settings["rec_auto"]
                                                    else " · open the editor to make your video" if editor else ""))
        else:
            text = f"{result}{kda} · no highlights this time"
        if self.settings["keep_games"] == "ask":
            self._notify(f"{result}{kda} · keep this game? Open CLIPCO to keep or discard it", page="home")
        else:
            self._notify(text, page="matches")  # clicking it opens the scoreboard

    # -- reels, uploads, storage, updates ---------------------------------------
    def custom_reel(self, game_key: str, ids: list[str], intro: bool) -> bool:
        paths = [self.library.path(i) for i in ids]
        paths = [p for p in paths if p]
        if not paths or not self.ffmpeg:
            return False
        game = next((g for g in self.library.games() if g.get("key") == game_key), {}) or {}

        def work():
            champ = game.get("champion")
            card = self._title_card(game) if intro else None
            stamp = time.strftime("%Y-%m-%d %H.%M.%S")
            out = self.settings.output_dir / _safe(f"{stamp} Highlight reel{' - ' + champ if champ else ''}.mp4")
            if not edit.build_reel(self._edit_cfg(), paths, out, DATA_DIR / "reel", card):
                raise RuntimeError("reel failed")
            dur = probe_duration(self.ffmpeg, out)
            first = self.library.thumbs / f"{paths[0].stem}.jpg"
            if first.exists():
                shutil.copyfile(first, self.library.thumbs / f"{out.stem}.jpg")
            self.library.add(out, title=f"Highlight reel ({len(paths)} plays)", kind="reel",
                             champion=champ, duration=dur, game=game_key or None)
            self._notify("Your highlight reel is ready")

        self._job("Making highlight reel…", work)
        return True

    def upload_clip(self, name: str) -> bool:
        src = self.library.path(name)
        if not src:
            return False

        def work():
            try:
                link = share.upload(src)
            except ValueError as exc:  # too big
                self._notify(str(exc), error=True)
                return
            self.library.set_meta(name, share_url=link)
            copied = copy_text_to_clipboard(link)
            self._notify(f"Link {'copied' if copied else 'ready'}: {link}")

        self._job(f"Uploading to {share.SERVICE}…", work)
        return True

    CATEGORIES = {"game": "Full games", "reel": "Reels"}

    def storage(self) -> dict:
        lib = self.library
        cats = {"Clips": 0, "Reels": 0, "Full games": 0, "Exports": 0}
        counts = dict.fromkeys(cats, 0)
        for c in lib.items():
            cat = self.CATEGORIES.get(c["kind"], "Clips")
            cats[cat] += c["size"]
            counts[cat] += 1
        exports = lib.folder / "Exports"
        if exports.is_dir():
            for f in exports.glob("*.mp4"):
                cats["Exports"] += f.stat().st_size
                counts["Exports"] += 1
        try:
            free = shutil.disk_usage(lib.folder if lib.folder.exists() else lib.folder.anchor).free
        except OSError:
            free = 0
        return {"categories": [{"name": k, "bytes": v, "count": counts[k]} for k, v in cats.items()],
                "game_size": self.game_size_estimate(), "free": free, "limit": int(self.settings["storage_limit_gb"] * 1024**3),
                "limit_gb": self.settings["storage_limit_gb"],
                "folder": str(lib.folder)}

    # rough MB per second of a full game when there are none to measure yet (1080p, 30 fps; 60 fps is ~1.6x)
    GAME_RATE_GUESS = {"low": 0.7, "standard": 1.2, "high": 2.0}

    def game_size_estimate(self) -> dict:
        """How big one full game is: measured from your last 10 full games (bytes per second and how long
        your games last), or guessed from the quality settings before there are any."""
        games = sorted((c for c in self.library.items() if c["kind"] == "game" and (c.get("duration") or 0) >= 300
                        and c.get("size")), key=lambda c: c.get("created") or 0, reverse=True)[:10]
        if games:
            secs = sum(c["duration"] for c in games)
            rate, length, measured = sum(c["size"] for c in games) / secs, secs / len(games), len(games)
        else:
            mbps = self.GAME_RATE_GUESS.get(self.settings["quality"], 1.2) * (1.6 if int(self.settings["fps"]) >= 60 else 1)
            rate, length, measured = mbps * 1024**2, 30 * 60, 0
        return {"bytes": round(rate * length), "seconds": round(length), "measured": measured}

    def clean(self, what: str) -> int:
        """Delete full games or reels (favorites kept), or all exports."""
        removed = 0
        if what in ("game", "reel"):
            for c in self.library.items():
                if c["kind"] == what and not c["fav"]:
                    self.library.delete(c["id"])
                    removed += 1
        elif what == "exports":
            exports = self.library.folder / "Exports"
            for f in exports.glob("*.mp4") if exports.is_dir() else []:
                try:
                    f.unlink()
                    removed += 1
                except OSError:
                    pass
        self.library.version += 1
        return removed

    def check_update(self) -> dict | None:
        try:
            self.update = updater.check(self.settings["update_channel"])
        except Exception as exc:  # noqa: BLE001 -- offline etc.
            log.info("update check failed: %s", exc)
        return self.update

    def _window_open(self) -> bool:
        from .winutil import top_windows
        return any(t == APP_NAME and (c.startswith("WindowsForms") or c == "Chrome_WidgetWin_1")
                   for _, c, t in top_windows())

    def _update_loop(self) -> None:
        """Check for updates every 6 hours. With automatic updates on, install one as
        soon as CLIPCO is idle: no game, nothing saving, window closed."""
        last_check = 0.0
        while True:
            if updater.feed_url(self.settings["update_channel"]) and time.time() - last_check > 6 * 3600:
                last_check = time.time()
                was = self.update
                if self.check_update() and not was and not self.settings["auto_update"]:
                    self._notify(f"CLIPCO {self.update['version']} is available — open CLIPCO to update")
            if (self.update and self.settings["auto_update"] and self.quit_hook and not self.in_game
                    and not self.busy and not self._window_open()):
                log.info("installing update %s automatically", self.update["version"])
                self._notify(f"Updating CLIPCO to {self.update['version']}…")
                self.install_update(self.quit_hook)
                return
            time.sleep(600)

    def install_update(self, quit_fn) -> bool:
        info = self.update
        if not info or self.in_game:
            return False

        if self.update_progress:  # already downloading
            return True
        label = f"Downloading CLIPCO {info['version']}…"
        self.update_progress = {"label": label, "version": info["version"], "done": 0, "total": None,
                                "stage": "download"}

        def progress(done, total):
            self.update_progress = {**self.update_progress, "done": done, "total": total}

        def run():
            try:
                with self._task(label):
                    updater.download_and_launch(info, DATA_DIR / "update", progress)
                self.update_progress = {**self.update_progress, "stage": "install"}
            except Exception:  # noqa: BLE001
                self.update_progress = None
                log.exception("update failed")
                self._notify("The update couldn't be downloaded. Try again, or get it from GitHub.", error=True)
                return
            # Quit only after this task has ended: quitting waits for running tasks,
            # so quitting from inside it would wait on itself. The installer waits for
            # CLIPCO to close, then installs and starts it again.
            quit_fn()

        threading.Thread(target=run, daemon=True, name="update").start()
        return True

    # -- settings / state for the UI -------------------------------------------
    def apply_settings(self, changes: dict) -> dict:
        applied = self.settings.update(changes)
        if "hotkey" in applied:
            self._hotkey_pause = None
            self.hotkey.set(applied["hotkey"])
        if applied.get("vision"):
            self.vision_setup.start()  # first time on: download the helper
        if "voice_clip" in applied or "voice_mic" in applied or "microphone" in applied:
            self._voice_stop()
            if self.settings["voice_clip"]:
                self.voice_setup.start(on_ready=self._voice_start)
        if "output_dir" in applied:
            self.library = Library(self.settings.output_dir)
            threading.Thread(target=self._upgrade_library, daemon=True).start()
        if "enabled" in applied and self.in_game:
            with self._lock:
                if applied["enabled"]:
                    self._start_capture()
                else:
                    if self.collector:
                        self.collector.flush()
                    self._stop_capture(assemble=True)
        if self.collector:
            full = bool(self.session and self.session.mode == "editor")
            if not full and {"sensitivity", "smart_sensitivity"} & set(applied):
                self.collector.threshold = self._collect_threshold(False)
            if not full and {"clip_fights", "smart_fights"} & set(applied):
                self.collector.fights = self.settings["clip_fights"] or self.settings["smart_fights"]
        return applied

    def pause_hotkey(self, paused: bool) -> None:
        """While Settings records a new shortcut, the current one is let go, so pressing it
        there types the keys instead of saving a clip. It comes back by itself after 30 s."""
        self._hotkey_pause = token = object() if paused else None
        if paused:
            self.hotkey.stop()
            threading.Timer(30, lambda: self._hotkey_pause is token and self.pause_hotkey(False)).start()
        elif self.settings["hotkey"] and not self.hotkey.ok:
            self.hotkey.set(self.settings["hotkey"])

    def region(self) -> str:
        """op.gg region: the user's choice, else detected from the League client config."""
        if self.settings["region"] != "auto":
            return self.settings["region"]
        if not hasattr(self, "_detected_region"):
            from .riot import detect_region
            self._detected_region = detect_region() or "na"
        return self._detected_region

    def options(self) -> dict:
        from .riot import REGION_NAMES
        return {
            "regions": REGION_NAMES, "detected_region": self.region() if self.settings["region"] == "auto" else None,
            "encoders": [{"id": e, "name": ENCODER_NAMES.get(e, e)} for e in self.encoders],
            "microphones": self.microphones,
            "taste": self.taste.summary(),  # how much more/less you like each kind of play (1 = neutral)
            "keep_model": self.taste.model_info(),
            "monitors": monitor_count(),
            "hotkey_ok": self.hotkey.ok,
            "ffmpeg": self.ffmpeg,
            "defaults": DEFAULTS,  # for "changed" dots and Reset in Settings
            "beta": updater.is_beta(),
        }

    def state(self) -> dict:
        s = self.session
        use = self._usage()
        cpu, mem = use["cpu"], use["memory"]
        return {
            "ready": self.ready,
            "enabled": self.settings["enabled"],
            "in_game": self.in_game,
            "recording": bool(s and s.running),
            "source": ("League window" if s.cfg.window else "Whole screen") if s else None,
            "audio_scope": s.audio_scope if s else None,
            "mode": s.mode if s else self.settings["mode"],
            "buffered": s.buffered_seconds() if s else 0,
            "player": self.player.split("#")[0] if self.player else None,
            "champion": self.champion,
            "game_started": self.game_started if self.in_game else None,
            "encoder": ENCODER_NAMES.get(self._encoder(), self._encoder()) if self.ready else None,
            "cpu": round(cpu, 1),
            "memory": round(mem),
            "memory_parts": use["parts"],
            "vision": self.vision_setup.info() if self.settings["vision"] else None,  # app (background), recorder (ffmpeg), window (window + WebView2)
            "feed": list(self.feed)[:25],
            "error": self.error,
            "notice": self.notice,
            "busy": self.busy,
            "hotkey": self.settings["hotkey"],
            "hotkey_ok": self.hotkey.ok,
            "voice": {**self.voice_setup.info(), "listening": bool(self.voice and not self.voice.error),
                      "error": (self.voice.error if self.voice else "") or self.voice_setup.error,
                      "mic": self.voice_mic()},
            "storage_over": self.storage_over(),
            "storage_full": self.settings["storage_full"],
            "library_version": self.library.version,
            "nav": self.nav,
            "update": self.update,
            "update_progress": self.update_progress,
            "version": __version__,
        }

    def _usage(self) -> dict:
        """CPU and memory of all of CLIPCO: this process, ffmpeg, and the app window with its WebView2
        processes (also a window opened by another CLIPCO.exe, found by its window handle)."""
        import os
        win = None
        try:
            from .app import existing_window
            hwnd = existing_window()
            if hwnd:
                pid = ctypes.c_ulong()
                ctypes.windll.user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                win = pid.value or None
        except Exception:  # noqa: BLE001
            pass
        try:
            return self.tree.sample({"app": os.getpid(), "window": win})
        except Exception:  # noqa: BLE001 -- never break the status over a statistic
            log.exception("usage")
            cpu, mem = self.stats.sample(self._self_handle)
            return {"cpu": cpu, "memory": mem, "parts": {"app": round(mem), "recorder": 0, "window": 0}}

    def state_light(self) -> dict:
        """Cheap status for the tray (no CPU sampling)."""
        s = self.session
        return {"enabled": self.settings["enabled"], "in_game": self.in_game,
                "recording": bool(s and s.running), "champion": self.champion,
                "hotkey": self.settings["hotkey"] if self.hotkey.ok else ""}
