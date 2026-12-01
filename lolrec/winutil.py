"""Small Win32 helpers: finding windows, focusing them, Explorer, clipboard, sounds."""

from __future__ import annotations

import ctypes
import subprocess
import threading
import time
from ctypes import wintypes
from pathlib import Path

NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32
user32.GetForegroundWindow.restype = wintypes.HWND


def top_windows(class_name: str | None = None) -> list[tuple[int, str, str]]:
    """Visible top-level windows as (hwnd, class, title)."""
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def collect(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            cls = ctypes.create_unicode_buffer(64)
            user32.GetClassNameW(hwnd, cls, 64)
            if class_name is None or cls.value == class_name:
                title = ctypes.create_unicode_buffer(512)
                user32.GetWindowTextW(hwnd, title, 512)
                found.append((hwnd, cls.value, title.value))
        return True

    user32.EnumWindows(collect, 0)
    return found


def force_foreground(hwnd: int) -> None:
    """Bring a window to the front. Windows only lets the foreground process
    do that, so briefly attach to the foreground thread's input first."""
    if user32.IsIconic(hwnd):
        user32.ShowWindow(hwnd, 9)  # SW_RESTORE
    fg_thread = user32.GetWindowThreadProcessId(user32.GetForegroundWindow(), None)
    me = kernel32.GetCurrentThreadId()
    attached = bool(fg_thread and fg_thread != me and user32.AttachThreadInput(me, fg_thread, True))
    try:
        user32.BringWindowToTop(hwnd)
        user32.SetForegroundWindow(hwnd)
    finally:
        if attached:
            user32.AttachThreadInput(me, fg_thread, False)


def reveal(folder: Path, file: Path | None = None) -> None:
    """Open the folder in Explorer (selecting `file`) and bring it to the front."""
    before = {h for h, _, _ in top_windows("CabinetWClass")}
    subprocess.Popen(["explorer", "/select,", str(file)] if file else ["explorer", str(folder)])

    def shows_folder(title: str) -> bool:
        # Windows 11 titles it "<folder> - File Explorer" (or the full path).
        base = title.split(" - ")[0].strip()
        return base in (folder.name, str(folder))

    def raise_when_ready():
        deadline = time.time() + 5
        while time.time() < deadline:
            wins = [h for h, _, t in top_windows("CabinetWClass") if shows_folder(t)]
            new = [h for h in wins if h not in before]
            if new or (wins and time.time() > deadline - 4):  # reused window
                force_foreground((new or wins)[0])
                return
            time.sleep(0.1)

    threading.Thread(target=raise_when_ready, daemon=True).start()


def copy_file_to_clipboard(path: Path) -> bool:
    """Put a file on the clipboard, so Ctrl+V pastes it into Discord/Explorer."""
    import os
    # Pass the path via the environment: command-line arguments to PowerShell
    # can lose non-ASCII characters (e.g. "–" or "·" in clip names).
    env = {**os.environ, "LOLREC_CLIP_PATH": str(path)}
    r = subprocess.run(["powershell", "-NoProfile", "-STA", "-Command",
                        "Set-Clipboard -LiteralPath $env:LOLREC_CLIP_PATH"],
                       capture_output=True, creationflags=NO_WINDOW, env=env)
    return r.returncode == 0


def play_sound(wav: Path) -> None:
    """Play a short sound without blocking."""
    import winsound
    try:
        winsound.PlaySound(str(wav), winsound.SND_FILENAME | winsound.SND_ASYNC | winsound.SND_NODEFAULT)
    except RuntimeError:
        pass


def set_app_id(app_id: str) -> None:
    """Give the process its own taskbar/notification identity."""
    try:
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(app_id)
    except (OSError, AttributeError):
        pass


def single_instance_mutex(name: str):
    """Named mutex the installer uses to detect a running app. Keep the handle."""
    return kernel32.CreateMutexW(None, False, name)
