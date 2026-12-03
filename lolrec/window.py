"""CLIPCO's own app window: frameless, macOS-style traffic lights, rounded corners.

Runs as a separate process (`CLIPCO.exe --window [page]`) so the recorder in
the tray stays tiny: opening the window starts this process, closing it ends
it and frees all UI memory. The page itself is served by the main process.
"""

from __future__ import annotations

import ctypes
import json
import sys
import winreg
from ctypes import wintypes
from pathlib import Path

user32 = ctypes.windll.user32
DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWCP_DONOTROUND = 20, 33, 2, 1
SWP_NOZORDER, SWP_NOACTIVATE = 0x4, 0x10
SW_RESTORE, MONITOR_DEFAULTTONEAREST = 9, 2


class MONITORINFO(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("rcMonitor", wintypes.RECT), ("rcWork", wintypes.RECT), ("dwFlags", wintypes.DWORD)]


user32.MonitorFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD]
user32.MonitorFromWindow.restype = ctypes.c_void_p
user32.GetMonitorInfoW.argtypes = [ctypes.c_void_p, ctypes.POINTER(MONITORINFO)]


def _rect(hwnd: int) -> tuple[int, int, int, int]:
    r = wintypes.RECT()
    user32.GetWindowRect(wintypes.HWND(hwnd), ctypes.byref(r))
    return r.left, r.top, r.right - r.left, r.bottom - r.top


def _work_area(hwnd: int, whole: bool = False) -> tuple[int, int, int, int]:
    """The screen the window is on, minus the taskbar (what a normal maximized window fills),
    or with `whole` the entire screen (fullscreen)."""
    mi = MONITORINFO()
    mi.cbSize = ctypes.sizeof(MONITORINFO)
    user32.GetMonitorInfoW(user32.MonitorFromWindow(wintypes.HWND(hwnd), MONITOR_DEFAULTTONEAREST), ctypes.byref(mi))
    w = mi.rcMonitor if whole else mi.rcWork
    return w.left, w.top, w.right - w.left, w.bottom - w.top


def available() -> bool:
    try:
        import webview  # noqa: F401
        return True
    except Exception:  # noqa: BLE001 -- missing pywebview/pythonnet/.NET -> fall back to Edge
        return False


def _windows_dark() -> bool:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize") as k:
            return winreg.QueryValueEx(k, "AppsUseLightTheme")[0] == 0
    except OSError:
        return False


def _dwm(hwnd: int, attr: int, value: int) -> None:
    v = ctypes.c_int(value)
    ctypes.windll.dwmapi.DwmSetWindowAttribute(wintypes.HWND(hwnd), attr, ctypes.byref(v), 4)


def _own_window(title: str = "CLIPCO") -> int | None:
    """This process's top-level window, found with plain Win32 (no .NET calls)."""
    import os
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def cb(h, _):
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(h, ctypes.byref(pid))
        if pid.value == os.getpid():
            t = ctypes.create_unicode_buffer(64)
            user32.GetWindowTextW(h, t, 64)
            if t.value == title:
                found.append(h)
        return True

    user32.EnumWindows(cb, 0)
    return found[0] if found else None


class Api:
    """Called from the page (window.pywebview.api.*) for the custom title bar.
    Attributes start with "_" so pywebview doesn't expose (and crawl) them."""

    def __init__(self):
        self._window = None
        self._zoomed = False
        self._filled = None  # the size to go back to while the window fills the screen
        self._full = None  # the size to go back to while the editor is fullscreen

    def _hwnd(self) -> int:
        return int(_own_window() or 0)

    def close(self):
        self._window.destroy()

    def minimize(self):
        self._window.minimize()

    # Maximize fills the screen's work area (everything but the taskbar), like any Windows app. A frameless
    # window that Windows maximizes itself covers the taskbar, so CLIPCO sizes the window instead.
    def is_zoomed(self) -> bool:
        hwnd = self._hwnd()
        if not hwnd:
            return self._zoomed
        if self._full:  # fullscreen covers the taskbar on purpose: it's still maximized underneath
            return bool(self._filled)
        if self._filled and _rect(hwnd) != _work_area(hwnd):
            self._filled = None  # dragged or resized away since: it's a normal window again
        return bool(self._filled) or bool(user32.IsZoomed(wintypes.HWND(hwnd)))

    def zoom(self):
        """Toggle between the normal size and filling the screen (above the taskbar)."""
        hwnd = self._hwnd()
        if not hwnd:
            return False
        if self.is_zoomed():
            self._unfill(hwnd)
        else:
            self._fill(hwnd)
        return self.is_zoomed()

    def _fill(self, hwnd: int) -> None:
        if user32.IsZoomed(wintypes.HWND(hwnd)):  # maximized by Windows (Win+Up, snapping to the top): undo that first
            user32.ShowWindow(wintypes.HWND(hwnd), SW_RESTORE)
        self._filled = self._filled or _rect(hwnd)
        x, y, w, h = _work_area(hwnd)
        user32.SetWindowPos(wintypes.HWND(hwnd), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)
        _dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND)  # square corners, like a maximized window
        self._zoomed = True

    def _unfill(self, hwnd: int) -> None:
        if user32.IsZoomed(wintypes.HWND(hwnd)):
            user32.ShowWindow(wintypes.HWND(hwnd), SW_RESTORE)
        if self._filled:
            x, y, w, h = self._filled
            user32.SetWindowPos(wintypes.HWND(hwnd), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)
        self._filled = None
        _dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND)
        self._zoomed = False

    def _maximized_by_windows(self) -> None:
        """Win+Up or dragging to the top of the screen maximized it over the taskbar: fill the work area instead."""
        hwnd = self._hwnd()
        if hwnd and not self._full and user32.IsZoomed(wintypes.HWND(hwnd)):
            self._fill(hwnd)

    def fullscreen(self, on):
        """Cover the whole screen, taskbar too (the editor's fullscreen view), or go back to the size it was,
        maximized or not. Done here rather than by pywebview: its fullscreen maximizes the window, which
        the taskbar-keeping maximize above then undid, leaving fullscreen stuck."""
        on, hwnd = bool(on), self._hwnd()
        if not hwnd or on == bool(self._full):
            return on
        h = wintypes.HWND(hwnd)
        if on:
            if user32.IsZoomed(h):
                user32.ShowWindow(h, SW_RESTORE)
            self._full = _rect(hwnd)
            user32.SetWindowPos(h, None, *_work_area(hwnd, whole=True), SWP_NOZORDER)
            _dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND)
        else:
            back, self._full = self._full, None
            user32.SetWindowPos(h, None, *back, SWP_NOZORDER)
            _dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND if self._filled else DWMWCP_ROUND)
        return on

    def bounds(self):
        r = wintypes.RECT()
        user32.GetWindowRect(wintypes.HWND(self._hwnd()), ctypes.byref(r))
        return [r.left, r.top, r.right - r.left, r.bottom - r.top]

    def set_bounds(self, x, y, w, h):
        user32.SetWindowPos(wintypes.HWND(self._hwnd()), None, int(x), int(y),
                            max(860, int(w)), max(560, int(h)), SWP_NOZORDER | SWP_NOACTIVATE)


def run(url: str, storage: Path, appearance: str = "auto", x: int | None = None,
        y: int | None = None, focus: bool = True) -> None:
    import webview

    dark = appearance == "dark" or (appearance == "auto" and _windows_dark())
    webview.settings["DRAG_REGION_SELECTOR"] = ".drag"
    webview.settings["DRAG_REGION_DIRECT_TARGET_ONLY"] = True  # buttons in the title bar stay clickable
    api = Api()
    win = webview.create_window(
        "CLIPCO", url, js_api=api, width=1120, height=760, min_size=(860, 560), x=x, y=y, focus=focus,
        frameless=True, easy_drag=False, shadow=True,
        background_color="#1e1e1e" if dark else "#f5f5f7")
    api._window = win

    def shown():
        hwnd = api._hwnd()
        _dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND)  # Windows 11 rounded corners
        _dwm(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, int(dark))

    win.events.shown += shown
    win.events.maximized += api._maximized_by_windows
    storage.mkdir(parents=True, exist_ok=True)
    webview.start(gui="edgechromium", storage_path=str(storage), private_mode=False, debug=False)


def test_position() -> dict:
    """CLIPCO_WINDOW_OFFSCREEN=1 opens the window off-screen without focus (automated tests)."""
    import os
    return {"x": -20000, "y": -20000, "focus": False} if os.environ.get("CLIPCO_WINDOW_OFFSCREEN") else {}


if __name__ == "__main__":  # manual test: python -m lolrec.window http://127.0.0.1:47321/
    run(sys.argv[1], Path.home() / "AppData/Local/CLIPCO/webview", json.loads(sys.argv[2]) if len(sys.argv) > 2 else "auto")
