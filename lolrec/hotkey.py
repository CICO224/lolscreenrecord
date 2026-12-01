"""System-wide hotkey (works while the game has focus) via RegisterHotKey."""

from __future__ import annotations

import ctypes
import threading
from ctypes import wintypes

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32

MODS = {"alt": 0x1, "ctrl": 0x2, "shift": 0x4, "win": 0x8}
MOD_NOREPEAT = 0x4000
WM_HOTKEY, WM_QUIT = 0x0312, 0x0012


def parse(combo: str) -> tuple[int, int] | None:
    mods, vk = 0, None
    for part in combo.replace(" ", "").split("+"):
        p = part.lower()
        if p in MODS:
            mods |= MODS[p]
        elif p.startswith("f") and p[1:].isdigit() and 1 <= int(p[1:]) <= 24:
            vk = 0x6F + int(p[1:])
        elif len(p) == 1 and p.isalnum():
            vk = ord(p.upper())
        elif p in ("home", "end", "insert", "pageup", "pagedown", "pause"):
            vk = {"home": 0x24, "end": 0x23, "insert": 0x2D, "pageup": 0x21,
                  "pagedown": 0x22, "pause": 0x13}[p]
        else:
            return None
    return (mods, vk) if vk else None


class Hotkey:
    def __init__(self, callback):
        self.callback = callback
        self.combo = ""
        self.ok = False
        self._thread: threading.Thread | None = None
        self._tid = 0

    def set(self, combo: str) -> bool:
        self.stop()
        self.combo = combo
        parsed = parse(combo) if combo else None
        if not parsed:
            self.ok = False
            return False
        ready = threading.Event()
        self._thread = threading.Thread(target=self._loop, args=(parsed, ready), daemon=True,
                                        name="hotkey")
        self._thread.start()
        ready.wait(2)
        return self.ok

    def _loop(self, parsed, ready) -> None:
        mods, vk = parsed
        self._tid = kernel32.GetCurrentThreadId()
        self.ok = bool(user32.RegisterHotKey(None, 1, mods | MOD_NOREPEAT, vk))
        ready.set()
        if not self.ok:
            return
        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            if msg.message == WM_HOTKEY:
                threading.Thread(target=self.callback, daemon=True).start()
        user32.UnregisterHotKey(None, 1)

    def stop(self) -> None:
        if self._thread and self._thread.is_alive() and self._tid:
            user32.PostThreadMessageW(self._tid, WM_QUIT, 0, 0)
            self._thread.join(timeout=2)
        self._thread = None
        self.ok = False
