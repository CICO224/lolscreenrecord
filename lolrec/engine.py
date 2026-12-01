"""The recorder engine: watches the game API and drives capture + clips."""

from __future__ import annotations

import collections
import contextlib
import ctypes
import json
import logging
import re
import shutil
import threading
import time
from pathlib import Path

from . import api
from .api import CONNECTED, DISCONNECTED, LiveClient, same_player, watch_events
from .ffmpeg import (ENCODER_NAMES, CaptureConfig, ProcessStats, detect_encoders,
                     find_ffmpeg, find_game, list_microphones, monitor_count)
from . import __version__, edit, share, updater
from .ddragon import DataDragon
from .highlights import THRESHOLDS, Collector, Detector
from .hotkey import Hotkey
from .replay import CaptureSession, Library, concat, make_thumbnail, probe_duration
from .settings import DATA_DIR, Settings
from .winutil import copy_file_to_clipboard, copy_text_to_clipboard, play_sound

SOUND_SAVED = Path(__file__).resolve().parent / "ui" / "saved.wav"

log = logging.getLogger(__name__)
OBJ_KEYS = ("kills", "dragons", "barons", "heralds", "grubs", "atakhan", "towers", "inhibitors")
RING_SECONDS = 180  # replay buffer length; bounds the longest auto clip
REEL_MAX_CLIPS = 8


def _safe(name: str) -> str:
    return re.sub(r'[<>:"/\\|?*]+', "", name).strip()


class Engine:
    def __init__(self, settings: Settings, client: LiveClient | None = None):
        self.settings = settings
        self.client = client or LiveClient()
        self.library = Library(settings.output_dir)
        self.ddragon = DataDragon(DATA_DIR / "ddragon")
        self.update: dict | None = None  # newer version available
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
        self.detector: Detector | None = None
        self.collector: Collector | None = None
        self.game_clips: list[dict] = []
        self.game_key: str | None = None
        self._clock: tuple[float, float] | None = None  # (wall time, game seconds)
        self._game_id = 0
        self._force_screen = False
        self.feed: collections.deque = collections.deque(maxlen=40)
        self.error: str | None = None
        self.notice: dict | None = None
        self.nav: dict | None = None
        self.notify_hook = None  # set by the app: notify_hook(title, text)
        self._tasks: dict[int, str] = {}  # running background jobs, e.g. "Saving full game…"
        self._tasks_lock = threading.Lock()
        self._lock = threading.RLock()
        self._restarts = 0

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
        self.ready = True
        self._cleanup()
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
        ring = None if s["mode"] in ("full", "both") else RING_SECONDS
        self.session = CaptureSession(cfg, work, ring, game_audio=s["game_audio"],
                                      microphone=s["microphone"] or None,
                                      audio_pid=pid if s["audio_source"] == "game" else None)
        self.session.mode = s["mode"]
        self.session.start()
        if ring is None:  # full game: leave a note so it can be recovered after a crash
            (work / "full.json").write_text(json.dumps({
                "champion": self.champion, "game": self.game_key, "started": time.time()}))
        self.collector = Collector(self._save_auto, s["pre_seconds"], s["post_seconds"],
                                   THRESHOLDS[s["sensitivity"]], RING_SECONDS - 10,
                                   fights=s["clip_fights"])
        self.error = self.session.audio_note
        if s["capture_target"] == "game" and not window:
            self.error = "League window not found — recording the whole screen"
        self._restarts = 0

    def _stop_capture(self, assemble: bool, background: bool = True) -> None:
        session, self.session = self.session, None
        self.collector = None
        if not session:
            return
        session.stop()
        if assemble and session.mode in ("full", "both"):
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
                if session.save_full(out):
                    dur = probe_duration(self.ffmpeg, out)
                    make_thumbnail(self.ffmpeg, out, self.library.thumbs / f"{out.stem}.jpg",
                                   min(60, dur / 2))
                    self.library.add(out, title=title, kind="game", champion=champ,
                                     duration=dur, game=game_key)
                    self._notify(f"Saved {title.lower()} ({int(dur // 60)}:{int(dur % 60):02d})",
                                 toast=False)  # the post-game summary is the notification
                    self.library.enforce_limit(int(self.settings["storage_limit_gb"] * 1024**3))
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
                self.detector = Detector(self.player, players, self.settings.data)
                self.detector.prime(ev.get("Backlog") or [])
                self._teams = {}
                for p in players:
                    for key in ("riotId", "riotIdGameName", "summonerName"):
                        if p.get(key):
                            self._teams[p[key].split("#")[0].casefold()] = p.get("team")
                self.objectives = {t: dict.fromkeys(OBJ_KEYS, 0) for t in ("ORDER", "CHAOS")}
                for old in ev.get("Backlog") or []:
                    self._count_objective(old)
                self.game_started = now
                self.game_clips = []
                self._force_screen = False
                self.game_key = time.strftime("%Y%m%d-%H%M%S")
                self.library.set_game(self.game_key, started=now, champion=self.champion,
                                      player=(self.player or "").split("#")[0],
                                      mode=self.client.game_mode())
                self._clock = None
                self._sync_clock()
                self._snapshot_scores()
                self._game_id += 1
                self.feed.clear()
                self._feed("Game started", "info")
                self._start_capture()
                threading.Thread(target=self._poll_health, args=(self._game_id,),
                                 daemon=True, name="health").start()
                return
            if name == DISCONNECTED:
                if self.collector:
                    self.collector.flush()
                self._stop_capture(assemble=True)
                self.in_game = False
                self._feed("Game ended", "info")
                clips, champ = list(self.game_clips), self.champion
                if self.settings["highlight_reel"] and len(clips) >= 2:
                    threading.Thread(target=self._make_reel, args=(clips, champ, self.game_key),
                                     daemon=True).start()
                threading.Thread(target=self._cleanup, daemon=True).start()
                self._session_summary(clips)
                return

            if name == "GameEnd" and self.game_key:
                self.library.set_game(self.game_key, result=str(ev.get("Result", "")).lower(),
                                      game_seconds=ev.get("EventTime"))
                self._snapshot_scores()
            self._count_objective(ev)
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
        name = ev.get("EventName")
        other = {"ORDER": "CHAOS", "CHAOS": "ORDER"}
        team = None
        key = {"ChampionKill": "kills", "DragonKill": "dragons", "BaronKill": "barons",
               "HeraldKill": "heralds", "HordeKill": "grubs", "AtakhanKill": "atakhan",
               "TurretKilled": "towers", "InhibKilled": "inhibitors"}.get(name)
        if not key:
            return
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
        if team in obj:
            obj[team][key] += 1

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
                    champion=p.get("championName"), items=items,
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
                except Exception:  # noqa: BLE001
                    log.exception("score snapshot failed")
            if self.collector and self.detector and (self.settings["clip_escapes"]
                                                     or self.settings["clip_kills"]):
                ratio = self.client.health_ratio()
                with self._lock:
                    m = self.detector.on_health(ratio, time.time()) if self.detector else None
                    if m and self.collector:
                        self.collector.add(m)
                        self._feed("Close escape", "escape")
            time.sleep(0.5)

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

    # -- clips -----------------------------------------------------------------
    def _save_auto(self, start: float, end: float, meta: dict) -> None:
        self._save(start, end, meta["title"], meta["kind"], meta["key_at"],
                   score=meta["score"], tags=meta["tags"])

    def save_manual(self) -> bool:
        if not self.session:
            self._notify("Not recording — clips are available during a game", error=True)
            return False
        if self.settings["sound_on_save"]:
            play_sound(SOUND_SAVED)  # instant feedback while you're in game
        now = time.time()
        threading.Thread(target=self._save, daemon=True,
                         args=(now - self.settings["manual_seconds"], now, "Saved moment",
                               "manual", now - 2)).start()
        return True

    def _save(self, start: float, end: float, title: str, kind: str, key_at: float,
              score: float | None = None, tags: list | None = None) -> None:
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
        self.library.enforce_limit(int(self.settings["storage_limit_gb"] * 1024**3))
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
        return CaptureConfig(ffmpeg=self.ffmpeg, encoder=self._encoder(), fps=self.settings["fps"],
                             quality="high")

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
            keep = {k: meta[k] for k in ("kind", "champion", "score", "tags", "game") if k in meta}
            self.library.add(out, **keep, title=title, duration=dur)
            self._notify(f"Saved trimmed copy: {title}")

        self._job("Trimming…", work)
        return True

    def export_clip(self, name: str, preset: str, focus: float = 0.5) -> bool:
        src = self.library.path(name)
        if not src or not self.ffmpeg:
            return False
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
                ok = edit.export_discord(cfg, src, out, dur)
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

    def _cleanup(self) -> None:
        try:
            n = self.library.delete_older_than(int(self.settings["auto_delete_days"]))
            if n:
                log.info("auto-cleanup removed %d old clips", n)
            self.library.enforce_limit(int(self.settings["storage_limit_gb"] * 1024**3))
        except Exception:  # noqa: BLE001
            log.exception("cleanup failed")

    def _session_summary(self, clips: list[dict]) -> None:
        """One notification after each game: result, how many highlights, the best one."""
        info = {}
        if self.game_key:
            info = next((g for g in self.library.games() if g.get("key") == self.game_key), {}) or {}
        result = {"win": "Victory", "lose": "Defeat"}.get(info.get("result"), "Game over")
        kda = (f" · {info['kills']}/{info['deaths']}/{info['assists']}"
               if info.get("kills") is not None else "")
        highlights = [c for c in clips if c.get("kind") != "manual"]
        if highlights:
            best = max(highlights, key=lambda c: c["score"])
            text = (f"{result}{kda} · {len(highlights)} highlight{'s' if len(highlights) != 1 else ''}"
                    f" · best: {best['title']}")
        else:
            text = f"{result}{kda} · no highlights this time"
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
            card = None
            if intro:
                result = {"win": "Victory", "lose": "Defeat"}.get(game.get("result"), "Highlights")
                title = f"{champ} · {result}" if champ else result
                bits = []
                if game.get("kills") is not None:
                    bits.append(f"{game['kills']} / {game['deaths']} / {game['assists']}")
                if game.get("started"):
                    bits.append(time.strftime("%a %d %b %Y", time.localtime(game["started"])))
                card = (title, "  ·  ".join(bits) or "CLIPCO")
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
                "free": free, "limit": int(self.settings["storage_limit_gb"] * 1024**3),
                "limit_gb": self.settings["storage_limit_gb"],
                "folder": str(lib.folder)}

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
            self.update = updater.check()
        except Exception as exc:  # noqa: BLE001 -- offline etc.
            log.info("update check failed: %s", exc)
        return self.update

    def _update_loop(self) -> None:
        while True:
            if updater.feed_url():
                was = self.update
                if self.check_update() and not was:
                    self._notify(f"CLIPCO {self.update['version']} is available — open CLIPCO to update")
            time.sleep(6 * 3600)

    def install_update(self, quit_fn) -> bool:
        info = self.update
        if not info or self.in_game:
            return False

        def work():
            updater.download_and_launch(info, DATA_DIR / "update")
            quit_fn()  # the installer waits for CLIPCO to close, then restarts it

        self._job(f"Downloading CLIPCO {info['version']}…", work)
        return True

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
                    if self.collector:
                        self.collector.flush()
                    self._stop_capture(assemble=True)
        if self.collector:
            if "sensitivity" in applied:
                self.collector.threshold = THRESHOLDS[applied["sensitivity"]]
            if "clip_fights" in applied:
                self.collector.fights = applied["clip_fights"]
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
            "feed": list(self.feed)[:25],
            "error": self.error,
            "notice": self.notice,
            "busy": self.busy,
            "hotkey": self.settings["hotkey"],
            "hotkey_ok": self.hotkey.ok,
            "library_version": self.library.version,
            "nav": self.nav,
            "update": self.update,
            "version": __version__,
        }

    def state_light(self) -> dict:
        """Cheap status for the tray (no CPU sampling)."""
        s = self.session
        return {"enabled": self.settings["enabled"], "in_game": self.in_game,
                "recording": bool(s and s.running), "champion": self.champion,
                "hotkey": self.settings["hotkey"] if self.hotkey.ok else ""}
