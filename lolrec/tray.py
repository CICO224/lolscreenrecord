"""System tray icon + Windows notifications (pure ctypes, no dependencies).

Left-click opens the app. Right-click shows a menu. The icon shows a red dot
while recording, grey while waiting for a game, and an empty ring when
auto-record is paused. Notifications use the tray's balloon API, which
Windows 10/11 shows as normal toast notifications.
"""

from __future__ import annotations

import ctypes
import logging
import threading
from ctypes import wintypes
from pathlib import Path

log = logging.getLogger(__name__)

user32 = ctypes.windll.user32
shell32 = ctypes.windll.shell32
kernel32 = ctypes.windll.kernel32

LRESULT = ctypes.c_ssize_t
WNDPROC = ctypes.WINFUNCTYPE(LRESULT, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)
user32.DefWindowProcW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.DefWindowProcW.restype = LRESULT
user32.CreateWindowExW.restype = wintypes.HWND
user32.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD,
                                   ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                   wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, wintypes.LPVOID]
user32.LoadImageW.restype = wintypes.HANDLE
user32.CreatePopupMenu.restype = wintypes.HMENU
user32.AppendMenuW.argtypes = [wintypes.HMENU, wintypes.UINT, ctypes.c_size_t, wintypes.LPCWSTR]
user32.TrackPopupMenu.argtypes = [wintypes.HMENU, wintypes.UINT, ctypes.c_int, ctypes.c_int,
                                  ctypes.c_int, wintypes.HWND, wintypes.LPVOID]
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SetTimer.argtypes = [wintypes.HWND, ctypes.c_size_t, wintypes.UINT, wintypes.LPVOID]
kernel32.GetModuleHandleW.restype = wintypes.HMODULE

WM_DESTROY, WM_CLOSE, WM_COMMAND, WM_TIMER = 0x0002, 0x0010, 0x0111, 0x0113
WM_LBUTTONUP, WM_RBUTTONUP, WM_APP = 0x0202, 0x0205, 0x8000
WM_TRAY, WM_NOTIFY_PENDING = WM_APP + 1, WM_APP + 2
NIN_BALLOONUSERCLICK = 0x0405
NIM_ADD, NIM_MODIFY, NIM_DELETE = 0, 1, 2
NIF_MESSAGE, NIF_ICON, NIF_TIP, NIF_INFO = 0x1, 0x2, 0x4, 0x10
NIIF_USER, NIIF_NOSOUND, NIIF_LARGE_ICON = 0x4, 0x10, 0x20
MF_STRING, MF_GRAYED, MF_CHECKED, MF_SEPARATOR = 0x0, 0x1, 0x8, 0x800
TPM_RIGHTBUTTON, TPM_RETURNCMD, TPM_BOTTOMALIGN = 0x2, 0x100, 0x20
IMAGE_ICON, LR_LOADFROMFILE, LR_DEFAULTSIZE = 1, 0x10, 0x40

CMD_OPEN, CMD_SAVE, CMD_PAUSE, CMD_FOLDER, CMD_LIBRARY, CMD_QUIT = range(1, 7)


class WNDCLASSW(ctypes.Structure):
    _fields_ = [("style", wintypes.UINT), ("lpfnWndProc", WNDPROC), ("cbClsExtra", ctypes.c_int),
                ("cbWndExtra", ctypes.c_int), ("hInstance", wintypes.HINSTANCE),
                ("hIcon", wintypes.HICON), ("hCursor", wintypes.HANDLE),
                ("hbrBackground", wintypes.HBRUSH), ("lpszMenuName", wintypes.LPCWSTR),
                ("lpszClassName", wintypes.LPCWSTR)]


class GUID(ctypes.Structure):
    _fields_ = [("d", ctypes.c_byte * 16)]


class NOTIFYICONDATAW(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("hWnd", wintypes.HWND), ("uID", wintypes.UINT),
                ("uFlags", wintypes.UINT), ("uCallbackMessage", wintypes.UINT),
                ("hIcon", wintypes.HICON), ("szTip", ctypes.c_wchar * 128),
                ("dwState", wintypes.DWORD), ("dwStateMask", wintypes.DWORD),
                ("szInfo", ctypes.c_wchar * 256), ("uVersion", wintypes.UINT),
                ("szInfoTitle", ctypes.c_wchar * 64), ("dwInfoFlags", wintypes.DWORD),
                ("guidItem", GUID), ("hBalloonIcon", wintypes.HICON)]


def _load_icon(path: Path, size: int = 0):
    flags = LR_LOADFROMFILE | (0 if size else LR_DEFAULTSIZE)
    return user32.LoadImageW(None, str(path), IMAGE_ICON, size, size, flags)


class Tray:
    """Runs a message loop on the calling thread (call run() from main)."""

    def __init__(self, ui_dir: Path, app_icon: Path, engine, actions: dict):
        self.engine = engine
        self.actions = actions  # open(page), quit()
        self.icons = {k: _load_icon(ui_dir / f"tray_{k}.ico", 16) for k in ("idle", "rec", "paused")}
        self.big_icon = _load_icon(app_icon, 32)
        self.hwnd = None
        self._state = None
        self._tip = ""
        self._pending: list[tuple[str, str]] = []
        self._lock = threading.Lock()
        self._wndproc = WNDPROC(self._proc)  # keep a reference
        self._taskbar_created = user32.RegisterWindowMessageW("TaskbarCreated")

    # -- public, thread-safe ---------------------------------------------------
    def notify(self, title: str, text: str, page: str = "library") -> None:
        with self._lock:
            self._pending.append((title, text))
            self._click_page = page
        if self.hwnd:
            user32.PostMessageW(self.hwnd, WM_NOTIFY_PENDING, 0, 0)

    def stop(self) -> None:
        if self.hwnd:
            user32.PostMessageW(self.hwnd, WM_CLOSE, 0, 0)

    # -- window / icon ---------------------------------------------------------
    def run(self) -> None:
        hinst = kernel32.GetModuleHandleW(None)
        wc = WNDCLASSW()
        wc.lpfnWndProc = self._wndproc
        wc.hInstance = hinst
        wc.lpszClassName = "ClipcoTray"
        user32.RegisterClassW(ctypes.byref(wc))
        self.hwnd = user32.CreateWindowExW(0, wc.lpszClassName, "Cicora", 0, 0, 0, 0, 0,
                                           None, None, hinst, None)
        self._add_icon()
        user32.SetTimer(self.hwnd, 1, 1000, None)
        if self._pending:
            user32.PostMessageW(self.hwnd, WM_NOTIFY_PENDING, 0, 0)
        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

    def _nid(self, flags: int) -> NOTIFYICONDATAW:
        nid = NOTIFYICONDATAW()
        nid.cbSize = ctypes.sizeof(NOTIFYICONDATAW)
        nid.hWnd = self.hwnd
        nid.uID = 1
        nid.uFlags = flags
        return nid

    def _status(self) -> tuple[str, str]:
        st = self.engine.state_light()
        if not st["enabled"]:
            return "paused", "Cicora — auto-record paused"
        if st["recording"]:
            champ = f" ({st['champion']})" if st["champion"] else ""
            return "rec", f"Cicora — recording{champ}"
        if st["in_game"]:
            return "idle", "Cicora — in game"
        return "idle", "Cicora — waiting for a match"

    def _add_icon(self) -> None:
        self._state, self._tip = self._status()
        nid = self._nid(NIF_MESSAGE | NIF_ICON | NIF_TIP)
        nid.uCallbackMessage = WM_TRAY
        nid.hIcon = self.icons[self._state]
        nid.szTip = self._tip
        if not shell32.Shell_NotifyIconW(NIM_ADD, ctypes.byref(nid)):
            log.warning("tray icon could not be added")
        else:
            log.info("tray icon added")

    def _refresh(self) -> None:
        state, tip = self._status()
        if (state, tip) == (self._state, self._tip):
            return
        self._state, self._tip = state, tip
        nid = self._nid(NIF_ICON | NIF_TIP)
        nid.hIcon = self.icons[state]
        nid.szTip = tip
        shell32.Shell_NotifyIconW(NIM_MODIFY, ctypes.byref(nid))

    def _show_pending(self) -> None:
        with self._lock:
            items, self._pending = self._pending, []
        for title, text in items[-1:]:  # only the newest; Windows queues them anyway
            nid = self._nid(NIF_INFO)
            nid.szInfoTitle = title[:63]
            nid.szInfo = text[:255]
            nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND
            nid.hBalloonIcon = self.big_icon
            ok = shell32.Shell_NotifyIconW(NIM_MODIFY, ctypes.byref(nid))
            log.info("notification %r shown=%s", text, bool(ok))

    def _menu(self) -> None:
        st = self.engine.state_light()
        hotkey = st.get("hotkey") or ""
        menu = user32.CreatePopupMenu()
        user32.AppendMenuW(menu, MF_STRING, CMD_OPEN, "Open Cicora")
        user32.AppendMenuW(menu, MF_STRING, CMD_LIBRARY, "Library")
        user32.AppendMenuW(menu, MF_SEPARATOR, 0, None)
        save = "Save clip now" + (f"\t{hotkey}" if hotkey else "")
        user32.AppendMenuW(menu, MF_STRING | (0 if st["recording"] else MF_GRAYED), CMD_SAVE, save)
        user32.AppendMenuW(menu, MF_STRING | (0 if st["enabled"] else MF_CHECKED), CMD_PAUSE,
                           "Pause auto-record")
        user32.AppendMenuW(menu, MF_STRING, CMD_FOLDER, "Open clips folder")
        user32.AppendMenuW(menu, MF_SEPARATOR, 0, None)
        user32.AppendMenuW(menu, MF_STRING, CMD_QUIT, "Quit")
        pt = wintypes.POINT()
        user32.GetCursorPos(ctypes.byref(pt))
        user32.SetForegroundWindow(self.hwnd)  # so the menu closes when clicking elsewhere
        cmd = user32.TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_BOTTOMALIGN,
                                    pt.x, pt.y, 0, self.hwnd, None)
        user32.PostMessageW(self.hwnd, 0, 0, 0)
        user32.DestroyMenu(menu)
        if cmd:
            self._command(cmd)

    def _command(self, cmd: int) -> None:
        run = lambda f, *a: threading.Thread(target=f, args=a, daemon=True).start()  # noqa: E731
        if cmd == CMD_OPEN:
            run(self.actions["open"], "")
        elif cmd == CMD_LIBRARY:
            run(self.actions["open"], "library")
        elif cmd == CMD_SAVE:
            run(self.engine.save_manual)
        elif cmd == CMD_PAUSE:
            run(self.engine.apply_settings, {"enabled": not self.engine.settings["enabled"]})
        elif cmd == CMD_FOLDER:
            run(self.actions["folder"])
        elif cmd == CMD_QUIT:
            run(self.actions["quit"])

    def _proc(self, hwnd, msg, wparam, lparam):
        try:
            if msg == WM_TRAY:
                event = lparam & 0xFFFF
                if event == WM_LBUTTONUP:
                    self._command(CMD_OPEN)
                elif event == WM_RBUTTONUP:
                    self._menu()
                elif event == NIN_BALLOONUSERCLICK:
                    page = getattr(self, "_click_page", "library")
                    threading.Thread(target=self.actions["open"], args=(page,), daemon=True).start()
                return 0
            if msg == WM_TIMER:
                self._refresh()
                return 0
            if msg == WM_NOTIFY_PENDING:
                self._show_pending()
                return 0
            if msg == self._taskbar_created:  # Explorer restarted: re-add the icon
                self._add_icon()
                return 0
            if msg == WM_CLOSE:
                shell32.Shell_NotifyIconW(NIM_DELETE, ctypes.byref(self._nid(0)))
                user32.DestroyWindow(hwnd)
                return 0
            if msg == WM_DESTROY:
                user32.PostQuitMessage(0)
                return 0
        except Exception:  # never let an exception escape into Win32
            log.exception("tray")
        return user32.DefWindowProcW(hwnd, msg, wparam, lparam)
