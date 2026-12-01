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


def _guid(s: str):
    import uuid
    return (ctypes.c_byte * 16)(*uuid.UUID(s).bytes_le)


def _vcall(obj, index, *argtypes):
    vtbl = ctypes.cast(obj, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p)))[0]
    return lambda *a: ctypes.WINFUNCTYPE(ctypes.HRESULT, ctypes.c_void_p, *argtypes)(vtbl[index])(obj, *a)


def _shell_pick(initial: str, title: str, owner_title: str | None, filters: list | None) -> str | None:
    """The modern Windows open dialog (folders when `filters` is None), shown on top of
    the app window. Returns the chosen path or None if cancelled."""
    result: list[str | None] = [None]

    def run():
        ole32 = ctypes.OleDLL("ole32")
        ole32.CoInitializeEx(None, 2)  # STA, required by shell dialogs
        dialog, folder, item = ctypes.c_void_p(), ctypes.c_void_p(), ctypes.c_void_p()
        try:
            ole32.CoCreateInstance(_guid("DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7"), None, 1,
                                   _guid("D57C7288-D4AD-4768-BE02-9D969532D960"), ctypes.byref(dialog))
            opts = ctypes.c_uint()
            _vcall(dialog, 10, ctypes.POINTER(ctypes.c_uint))(ctypes.byref(opts))
            if filters is None:
                _vcall(dialog, 9, ctypes.c_uint)(opts.value | 0x20 | 0x40 | 0x800)  # PICKFOLDERS|FORCEFILESYSTEM|PATHMUSTEXIST
            else:
                _vcall(dialog, 9, ctypes.c_uint)(opts.value | 0x40 | 0x800 | 0x1000)  # +FILEMUSTEXIST

                class Spec(ctypes.Structure):
                    _fields_ = [("name", ctypes.c_wchar_p), ("spec", ctypes.c_wchar_p)]
                specs = (Spec * len(filters))(*[Spec(n, f) for n, f in filters])
                _vcall(dialog, 4, ctypes.c_uint, ctypes.POINTER(Spec))(len(filters), specs)  # SetFileTypes
            _vcall(dialog, 17, ctypes.c_wchar_p)(title)
            _vcall(dialog, 18, ctypes.c_wchar_p)("Choose folder" if filters is None else "Choose")
            if initial and Path(initial).exists():
                try:
                    ctypes.OleDLL("shell32").SHCreateItemFromParsingName(
                        ctypes.c_wchar_p(initial), None, _guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"),
                        ctypes.byref(folder))
                    _vcall(dialog, 12, ctypes.c_void_p)(folder)
                except OSError:
                    pass
            owner = None
            if owner_title:
                owner = next((h for h, _, t in top_windows() if t == owner_title), None)

            def raise_dialog():  # we're a background process: bring the dialog forward
                for _ in range(50):
                    hits = [h for h, cls, t in top_windows("#32770") if t == title]
                    if hits:
                        force_foreground(hits[0])
                        return
                    time.sleep(0.05)
            threading.Thread(target=raise_dialog, daemon=True).start()
            try:
                _vcall(dialog, 3, ctypes.c_void_p)(owner)  # Show (modal)
            except OSError:
                return  # cancelled
            _vcall(dialog, 20, ctypes.POINTER(ctypes.c_void_p))(ctypes.byref(item))  # GetResult
            path = ctypes.c_wchar_p()
            _vcall(item, 5, ctypes.c_uint, ctypes.POINTER(ctypes.c_wchar_p))(0x80058000, ctypes.byref(path))
            result[0] = path.value
            ctypes.windll.ole32.CoTaskMemFree(path)
        except OSError:
            pass
        finally:
            for obj in (item, folder, dialog):
                if obj:
                    vtbl = ctypes.cast(obj, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p)))[0]
                    ctypes.WINFUNCTYPE(ctypes.c_ulong, ctypes.c_void_p)(vtbl[2])(obj)
            ole32.CoUninitialize()

    t = threading.Thread(target=run, daemon=True, name="file-picker")
    t.start()
    t.join()
    return result[0]


def pick_folder(initial: str, title: str, owner_title: str | None = None) -> str | None:
    return _shell_pick(initial, title, owner_title, None)


def pick_file(title: str, filters: list[tuple[str, str]], initial: str = "",
              owner_title: str | None = None) -> str | None:
    import os
    music = os.path.join(os.path.expanduser("~"), "Music")
    return _shell_pick(initial or music, title, owner_title, filters)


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


def copy_text_to_clipboard(text: str) -> bool:
    import os
    env = {**os.environ, "CLIPCO_CLIP_TEXT": text}
    r = subprocess.run(["powershell", "-NoProfile", "-STA", "-Command",
                        "Set-Clipboard -Value $env:CLIPCO_CLIP_TEXT"],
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
