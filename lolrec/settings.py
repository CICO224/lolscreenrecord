"""Persistent settings stored in %APPDATA%\\CLIPCO\\settings.json ."""

from __future__ import annotations

import json
import re
import os
import sys
import threading
from pathlib import Path

APP_NAME = "CLIPCO"
LEGACY_NAME = "Cicora"  # what the app was called in 1.19
DIR_NAME = "CLIPCO"  # settings and data folders (they kept this name through 1.19 too)
OLD_NAME = "LoL Recorder"  # the app's first name; data is migrated on first start
CONFIG_DIR = Path(os.environ.get("APPDATA", Path.home())) / DIR_NAME
DATA_DIR = Path(os.environ.get("LOCALAPPDATA", Path.home())) / DIR_NAME


def default_output() -> str:
    main, legacy = Path.home() / "Videos" / APP_NAME, Path.home() / "Videos" / LEGACY_NAME
    return str(legacy if legacy.is_dir() and not main.is_dir() else main)  # a 1.19 install may have used Videos\Cicora


def migrate_old_name() -> None:
    """Move settings/data from the old "LoL Recorder" folders to "CLIPCO"."""
    for new in (CONFIG_DIR, DATA_DIR):
        old = new.with_name(OLD_NAME)
        if old.exists() and not new.exists():
            try:
                old.rename(new)
            except OSError:
                pass  # in use; the old folder keeps working for videos


DEFAULTS = {
    "enabled": True,            # master switch: capture during games
    "keep_games": "auto",       # auto (keep every recording) | ask (ask after each game)
    # What gets recorded; any mix of the three can be on:
    "rec_full": True,           # Full game: the whole match, key moments marked for the editor
    "rec_clips": True,          # Clips: the save-clip shortcut saves a clip file
    "rec_auto": True,           # Smart clipper: highlights are saved as clip files by themselves
    "mode": "editor",           # derived: editor if rec_full else clips (kept for older code paths)
    "sensitivity": "balanced",  # best | balanced | everything
    "clip_kills": True,
    "clip_fights": True,        # teamfights, aces
    "clip_objectives": True,    # dragon/baron/herald, steals, towers, victory
    "clip_escapes": True,       # survived a burst at low HP
    "clip_assists": False,      # always clip assists
    "clip_deaths": False,       # always clip deaths
    "highlight_reel": True,     # (no longer used: the Smart clipper's video replaced it)
    # The Smart clipper's own picks for its highlight video (the ones above are for Clips)
    "smart_sensitivity": "balanced",
    "smart_kills": True,
    "smart_fights": True,
    "smart_objectives": True,
    "smart_escapes": True,
    "smart_assists": False,
    "smart_deaths": False,
    "smart_length": 120,        # about how long the video is: 0 (no limit), 30, 60 or 120 seconds
    "smart_tight": True,        # tighter cuts: trim each highlight to the action, from the game's sound
    "smart_beat": True,         # cut to the beat: highlights end on the song's drops
    "learn": True,              # learn what I like: favorites, exports and deletes nudge the scores
    "weekly": True,             # best of the week: a montage of the week's top plays, every Monday
    "vision": False,            # vision model: looks at frames of each highlight after the game (~130 MB while it runs)
    "pre_seconds": 15,
    "post_seconds": 5,
    "manual_seconds": 30,
    "quality": "standard",      # low | standard | high
    "fps": 30,
    "encoder": "auto",
    "monitor": 0,
    "show_cursor": True,
    "capture_target": "game",   # game (League window only) | screen
    "game_audio": True,
    "game_volume": 100,         # % of the game's level in recordings (louder: 150, 200...)
    "audio_source": "game",     # game (League only) | system (everything you hear)
    "microphone": "",
    "hotkey": "Alt+F10",
    "voice_clip": False,        # say "clip that" (or "ClipCo, clip that") in game to save a clip
    "voice_mic": "",            # microphone it listens to ("" = the recording mic, else the first one)
    "output_dir": "",
    "storage_limit_gb": 20,
    "storage_full": "ask",      # ask (warn after the game) | oldest | biggest | clips (auto-delete)
    "editor_keys": "",          # JSON {action: key} for editor shortcuts you changed
    "editor_music": "",         # song a new highlight video starts with ("" = no music)
    "editor_music_volume": 60,  # % music level in highlight videos
    "editor_game_volume": 70,   # % game level under the music
    "editor_rank": True,        # show your rank on the title card by default
    "auto_delete_days": 0,      # delete non-favorite clips older than N days (0 = never)
    "launch_at_login": False,
    "close_in_game": False,     # close the app window when a game starts (frees its memory; recording goes on)
    "window_material": True,    # Windows 11 Mica/Acrylic behind the sidebar (the Rust app; the Python window ignores it)
    "window_gpu": True,         # graphics acceleration in the app window (off: ~170 MB less, editor video on the CPU)
    "appearance": "auto",       # auto | light | dark
    "density": "comfortable",   # comfortable | compact (tighter spacing, more on screen)
    "region": "auto",           # op.gg region for profile links (auto = from the League client)
    "accent": "blue",
    "window_controls": "mac",   # mac (traffic lights, left) | windows (min/max/close, right)
    "ui_style": "",             # mac | windows look (fonts, corners, sidebar); "" = follow window_controls
    "auto_update": True,        # install updates by itself when CLIPCO is idle
    "notifications": True,      # Windows notification when a clip is saved
    "sound_on_save": True,      # chime when you press the save-clip shortcut
    "update_channel": "stable", # stable | beta (pre-releases: new features to try first)
    "onboarded": False,         # answered the first-run question ("how do you want to use CLIPCO?")
}

CHOICES = {
    "mode": {"editor", "clips"},
    "keep_games": {"auto", "ask"},
    "storage_full": {"ask", "oldest", "biggest", "clips"},
    "sensitivity": {"best", "balanced", "everything"},
    "smart_sensitivity": {"best", "balanced", "everything"},
    "smart_length": {0, 30, 60, 120},
    "capture_target": {"game", "screen"},
    "audio_source": {"game", "system"},
    "appearance": {"auto", "light", "dark"},
    "density": {"comfortable", "compact"},
    "window_controls": {"mac", "windows"},
    "ui_style": {"mac", "windows"},
    "region": {"auto", "na", "euw", "eune", "kr", "jp", "br", "lan", "las", "oce", "tr", "ru", "ph", "sg", "th", "tw", "vn", "me"},
    "accent": {"blue", "purple", "pink", "red", "orange", "yellow", "green", "graphite"},
    "quality": {"low", "standard", "high"},
    "fps": {30, 60},
    "update_channel": {"stable", "beta"},
}
RANGES = {"pre_seconds": (3, 60), "post_seconds": (1, 20), "manual_seconds": (10, 120),
          "storage_limit_gb": (0, 2000), "monitor": (0, 16), "auto_delete_days": (0, 365),
          "game_volume": (25, 400), "editor_music_volume": (0, 100), "editor_game_volume": (0, 100)}


def _valid_keys(value: str) -> bool:
    """Editor shortcuts: '' (defaults) or a small JSON object of action -> key name."""
    if not value:
        return True
    try:
        keys = json.loads(value)
    except ValueError:
        return False
    return (isinstance(keys, dict) and len(keys) <= 40 and len(value) <= 2000
            and all(isinstance(k, str) and isinstance(v, str) and len(k) <= 20 and len(v) <= 20
                    for k, v in keys.items()))


class Settings:
    def __init__(self, path: Path = CONFIG_DIR / "settings.json"):
        if path == CONFIG_DIR / "settings.json":
            migrate_old_name()
        self.path = path
        self._lock = threading.Lock()
        self.data = dict(DEFAULTS)
        stored = None
        try:
            stored = json.loads(path.read_text(encoding="utf-8"))
            self.data.update({k: v for k, v in stored.items() if k in DEFAULTS})
        except (OSError, ValueError):
            pass
        if self.data["mode"] in ("full", "both"):  # older modes are now the Editor
            self.data["mode"] = "editor"
        if isinstance(stored, dict) and stored and "rec_full" not in stored:
            # from the old single choice: Full game + editor, or Clips only (shortcut + auto)
            full = self.data["mode"] != "clips"
            self.data.update(rec_full=full, rec_clips=not full, rec_auto=not full)
        self.data["mode"] = "editor" if self.data["rec_full"] else "clips"
        if isinstance(stored, dict) and stored and "onboarded" not in stored:
            self.data["onboarded"] = True  # been using it already: no first-run question
        if not isinstance(stored, dict) or "update_channel" not in stored:
            from . import __version__
            if "-beta" in __version__:  # installed a beta: keep getting betas, even once a release comes out
                self.data["update_channel"] = "beta"
                if isinstance(stored, dict) and stored:
                    try:  # remember it, so it stays Beta after updating to a stable version
                        stored["update_channel"] = "beta"
                        path.write_text(json.dumps({**stored}, indent=2), encoding="utf-8")
                    except OSError:
                        pass
        if isinstance(stored, dict) and stored:
            # the Smart clipper starts from the choices you had made for both
            for k in ("sensitivity", "kills", "fights", "objectives", "escapes", "assists", "deaths"):
                src, dst = (k, "smart_" + k) if k == "sensitivity" else ("clip_" + k, "smart_" + k)
                if dst not in stored:
                    self.data[dst] = self.data[src]
        old_videos = Path.home() / "Videos" / OLD_NAME
        if not self.data["output_dir"]:
            self.data["output_dir"] = str(old_videos) if old_videos.exists() else default_output()
        # Videos\LoL Recorder -> Videos\CLIPCO (only the default folder, never a custom one).
        if Path(self.data["output_dir"]) == old_videos and old_videos.exists() \
                and not Path(default_output()).exists():
            try:
                old_videos.rename(default_output())
                self.update({"output_dir": default_output()})
            except OSError:
                pass  # folder in use (e.g. open in Explorer); keep using the old one
        # The installer may have set "start at sign-in"; reflect the real state.
        if path == CONFIG_DIR / "settings.json" and getattr(sys, "frozen", False):
            migrate_launch_at_login()
        self.data["launch_at_login"] = get_launch_at_login()

    def __getitem__(self, key):
        return self.data[key]

    @property
    def output_dir(self) -> Path:
        return Path(self.data["output_dir"])

    def update(self, changes: dict) -> dict:
        """Validate and apply changes; returns what actually changed."""
        applied = {}
        with self._lock:
            for key, value in changes.items():
                if key not in DEFAULTS:
                    continue
                default = DEFAULTS[key]
                try:
                    if isinstance(default, bool):
                        value = bool(value)
                    elif isinstance(default, int):
                        value = int(value)
                    else:
                        value = str(value)
                except (TypeError, ValueError):
                    continue
                if key in CHOICES and value not in CHOICES[key] and not (
                        key == "accent" and re.fullmatch(r"#[0-9a-fA-F]{6}", value)):
                    continue
                if key in RANGES:
                    lo, hi = RANGES[key]
                    value = max(lo, min(hi, value))
                if key == "editor_keys" and not _valid_keys(value):
                    continue
                if key in ("editor_music", "voice_mic") and len(value) > 200:
                    continue
                if key == "mode":  # older callers: one choice -> the three switches
                    full = value == "editor"
                    for k, v in (("rec_full", full), ("rec_clips", True), ("rec_auto", not full)):
                        if self.data[k] != v:
                            self.data[k] = applied[k] = v
                if key == "output_dir" and not value.strip():
                    value = default_output()
                if self.data[key] != value:
                    self.data[key] = value
                    applied[key] = value
            if not (self.data["rec_full"] or self.data["rec_clips"] or self.data["rec_auto"]):
                for k in ("rec_full", "rec_clips", "rec_auto"):  # keep at least one on
                    if k in applied:
                        self.data[k] = True
                        applied.pop(k)
            mode = "editor" if self.data["rec_full"] else "clips"
            if self.data["mode"] != mode:
                self.data["mode"] = applied["mode"] = mode
            if applied:
                self.path.parent.mkdir(parents=True, exist_ok=True)
                tmp = self.path.with_suffix(".tmp")
                tmp.write_text(json.dumps(self.data, indent=2), encoding="utf-8")
                tmp.replace(self.path)
        if "launch_at_login" in applied:
            set_launch_at_login(applied["launch_at_login"])
        return applied


def launcher_command(background: bool) -> str:
    if getattr(sys, "frozen", False):  # installed CLIPCO.exe
        return f'"{sys.executable}"' + (" --background" if background else "")
    exe = Path(sys.executable)
    pyw = exe.with_name("pythonw.exe")
    script = Path(__file__).resolve().parent.parent / "CLIPCO.pyw"
    cmd = f'"{pyw if pyw.exists() else exe}" "{script}"'
    return cmd + (" --background" if background else "")


RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"


def get_launch_at_login() -> bool:
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as key:
            for name in (APP_NAME, LEGACY_NAME):
                try:
                    winreg.QueryValueEx(key, name)
                    return True
                except OSError:
                    pass
    except OSError:
        pass
    return False


def set_launch_at_login(enabled: bool) -> None:
    import winreg
    key = winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                         r"Software\Microsoft\Windows\CurrentVersion\Run", 0, winreg.KEY_SET_VALUE)
    with key:
        if enabled:
            winreg.SetValueEx(key, APP_NAME, 0, winreg.REG_SZ, launcher_command(background=True))
        for name in ((LEGACY_NAME,) if enabled else (APP_NAME, LEGACY_NAME)):
            try:
                winreg.DeleteValue(key, name)
            except FileNotFoundError:
                pass


def migrate_launch_at_login() -> None:
    """In 1.19 the sign-in entry was called "Cicora" and ran Cicora.exe: rewrite it for CLIPCO."""
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as key:
            winreg.QueryValueEx(key, LEGACY_NAME)
    except OSError:
        return
    try:
        set_launch_at_login(True)
    except OSError:
        pass
