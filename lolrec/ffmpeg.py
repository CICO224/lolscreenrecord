"""FFmpeg discovery, encoder detection and the capture process.

Capture pipeline (picked for low overhead):
  ddagrab (Desktop Duplication, GPU) -> hwdownload -> hardware encoder
  (AMD AMF / NVIDIA NVENC / Intel QSV), falling back to x264.
On an RX 7800 XT this uses ~1% of total CPU at 1080p30, vs ~75% of a core
for gdigrab + x264. With the cursor hidden, AMD GPUs use AMF's own capture.
"""

from __future__ import annotations

import ctypes
import glob
import os
import shutil
import subprocess
import sys
import time
from ctypes import wintypes
from dataclasses import dataclass
from pathlib import Path

NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
BELOW_NORMAL = getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0)

ENCODER_NAMES = {
    "h264_amf": "AMD (AMF)",
    "h264_nvenc": "NVIDIA (NVENC)",
    "h264_qsv": "Intel (Quick Sync)",
    "libx264": "CPU (x264)",
}
# Quality presets -> constant QP (hardware) / CRF (x264). Lower = better.
QUALITY = {"low": 28, "standard": 23, "high": 19}


def find_ffmpeg() -> str | None:
    if getattr(sys, "frozen", False):  # bundled with the installed app
        bundled = Path(sys.executable).parent / "ffmpeg" / "ffmpeg.exe"
        if bundled.exists():
            return str(bundled)
    path = shutil.which("ffmpeg")
    if path:
        return path
    # winget installs aren't on PATH until a new shell/login session.
    local = os.environ.get("LOCALAPPDATA", "")
    for pattern in (
        rf"{local}\Microsoft\WinGet\Links\ffmpeg.exe",
        rf"{local}\Microsoft\WinGet\Packages\Gyan.FFmpeg*\*\bin\ffmpeg.exe",
        rf"{local}\Microsoft\WinGet\Packages\BtbN.FFmpeg*\*\bin\ffmpeg.exe",
        r"C:\ffmpeg\bin\ffmpeg.exe",
        r"C:\Program Files\ffmpeg\bin\ffmpeg.exe",
    ):
        hits = sorted(glob.glob(pattern))
        if hits:
            return hits[-1]
    return None


BELOW_NORMAL_PRIORITY = 0x00004000


def run_quiet(args: list[str], timeout: float = 60, low_priority: bool = False,
              binary: bool = False) -> subprocess.CompletedProcess:
    flags = NO_WINDOW | (BELOW_NORMAL_PRIORITY if low_priority else 0)
    if binary:  # raw output (e.g. PCM audio)
        return subprocess.run(args, capture_output=True, timeout=timeout, creationflags=flags)
    return subprocess.run(args, capture_output=True, text=True, errors="replace",
                          timeout=timeout, creationflags=flags)


def detect_encoders(ffmpeg: str) -> list[str]:
    """Encoders that actually work on this machine, best first."""
    working = []
    for enc in ("h264_amf", "h264_nvenc", "h264_qsv"):
        try:
            r = run_quiet([ffmpeg, "-hide_banner", "-loglevel", "error", "-f", "lavfi",
                           "-i", "color=c=black:s=640x360:r=30,format=bgra",
                           "-frames:v", "5", "-c:v", enc, "-f", "null", "-"], timeout=15)
            if r.returncode == 0:
                working.append(enc)
        except subprocess.TimeoutExpired:
            pass
    working.append("libx264")
    return working


def list_microphones(ffmpeg: str) -> list[str]:
    try:
        r = run_quiet([ffmpeg, "-hide_banner", "-list_devices", "true", "-f", "dshow",
                       "-i", "dummy"], timeout=10)
    except subprocess.TimeoutExpired:
        return []
    mics = []
    for line in r.stderr.splitlines():
        if line.rstrip().endswith("(audio)") and '"' in line:
            mics.append(line.split('"')[1])
    return mics


GAME_WINDOW_TITLE = "League of Legends (TM) Client"
GAME_EXE = "League of Legends.exe"


def find_game() -> tuple[int | None, int | None]:
    """(window handle, process id) of the running League game, if any."""
    user32 = ctypes.windll.user32
    user32.FindWindowW.restype = wintypes.HWND
    hwnd = user32.FindWindowW(None, GAME_WINDOW_TITLE)
    if hwnd:
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        return int(hwnd), pid.value or None
    try:  # no window (yet): fall back to the process for audio
        r = run_quiet(["tasklist", "/FI", f"IMAGENAME eq {GAME_EXE}", "/FO", "CSV", "/NH"], timeout=5)
        fields = r.stdout.strip().split('","')
        if len(fields) > 1 and fields[0].strip('"').lower() == GAME_EXE.lower():
            return None, int(fields[1])
    except (OSError, ValueError, subprocess.TimeoutExpired):
        pass
    return None, None


def monitor_count() -> int:
    try:
        return max(1, ctypes.windll.user32.GetSystemMetrics(80))  # SM_CMONITORS
    except OSError:
        return 1


@dataclass
class CaptureConfig:
    ffmpeg: str
    encoder: str = "libx264"
    fps: int = 30
    quality: str = "standard"
    monitor: int = 0
    keyframe_seconds: int = 2
    cursor: bool = True
    window: int | None = None  # HWND: record only this window (Windows Graphics Capture)

    def video_input(self) -> list[str]:
        if self.window:
            # Only the game window's contents -- other windows on top, the
            # taskbar and the desktop are never recorded. Even dimensions
            # (-2) keep hardware encoders happy.
            return ["-f", "lavfi", "-i",
                    f"gfxcapture=hwnd={self.window}:max_framerate={self.fps}"
                    f":capture_cursor={int(self.cursor)}:display_border=0:width=-2:height=-2,"
                    "hwdownload,format=bgra"]
        if self.encoder == "h264_amf" and not self.cursor:
            # AMD's native capture keeps frames on the GPU end to end:
            # ~65 MB RAM vs ~180 MB for ddagrab, but it can't draw the cursor.
            return ["-f", "lavfi", "-i",
                    f"vsrc_amf=monitor_index={self.monitor}:framerate={self.fps}"]
        return ["-f", "lavfi", "-i",
                f"ddagrab=output_idx={self.monitor}:framerate={self.fps}:draw_mouse=1,"
                "hwdownload,format=bgra"]

    def video_encode(self) -> list[str]:
        q = QUALITY.get(self.quality, 23)
        gop = str(self.fps * self.keyframe_seconds)
        if self.encoder == "h264_amf":
            # "transcoding" usage + forced IDR: "lowlatency" ignores forced
            # keyframes, which breaks 2 s segmenting (the replay buffer).
            v = ["-c:v", "h264_amf", "-usage", "transcoding", "-quality", "speed",
                 "-rc", "cqp", "-qp_i", str(q), "-qp_p", str(q + 2), "-forced_idr", "1"]
        elif self.encoder == "h264_nvenc":
            v = ["-c:v", "h264_nvenc", "-preset", "p3", "-rc", "constqp", "-qp", str(q)]
        elif self.encoder == "h264_qsv":
            v = ["-c:v", "h264_qsv", "-preset", "veryfast", "-global_quality", str(q)]
        else:
            v = ["-c:v", "libx264", "-preset", "superfast", "-crf", str(q),
                 "-pix_fmt", "yuv420p"]
        return v + ["-g", gop, "-force_key_frames",
                    f"expr:gte(t,n_forced*{self.keyframe_seconds})"]


class ProcessStats:
    """Cheap CPU%/memory sampling of a process handle via Win32."""

    class _Mem(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                    ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                    ("a", ctypes.c_size_t), ("b", ctypes.c_size_t), ("c", ctypes.c_size_t),
                    ("d", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                    ("PeakPagefileUsage", ctypes.c_size_t), ("PrivateUsage", ctypes.c_size_t)]

    def __init__(self):
        self._last: dict[int, tuple[float, float]] = {}
        self._cpus = os.cpu_count() or 1

    def sample(self, handle: int) -> tuple[float, float]:
        """Return (cpu % of whole machine, private memory MB)."""
        k32 = ctypes.windll.kernel32
        c, e, kt, ut = (wintypes.FILETIME() for _ in range(4))
        if not k32.GetProcessTimes(wintypes.HANDLE(handle), ctypes.byref(c), ctypes.byref(e),
                                   ctypes.byref(kt), ctypes.byref(ut)):
            return 0.0, 0.0
        busy = ((kt.dwHighDateTime << 32 | kt.dwLowDateTime) +
                (ut.dwHighDateTime << 32 | ut.dwLowDateTime)) / 1e7
        now = time.perf_counter()
        prev = self._last.get(handle)
        self._last[handle] = (now, busy)
        cpu = 0.0
        if prev and now > prev[0]:
            cpu = max(0.0, (busy - prev[1]) / (now - prev[0]) / self._cpus * 100)
        mem = self._Mem()
        mem.cb = ctypes.sizeof(mem)
        ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(handle), ctypes.byref(mem), mem.cb)
        return cpu, mem.PrivateUsage / 1048576

    def forget(self, handle: int) -> None:
        self._last.pop(handle, None)


class _Mem2(ctypes.Structure):  # PROCESS_MEMORY_COUNTERS_EX2: has the private working set (Task Manager's "Memory")
    _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                ("a", ctypes.c_size_t), ("b", ctypes.c_size_t), ("c", ctypes.c_size_t),
                ("d", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                ("PeakPagefileUsage", ctypes.c_size_t), ("PrivateUsage", ctypes.c_size_t),
                ("PrivateWorkingSetSize", ctypes.c_size_t), ("SharedCommitUsage", ctypes.c_ulonglong)]


class _Entry(ctypes.Structure):  # PROCESSENTRY32W
    _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD), ("th32ProcessID", wintypes.DWORD),
                ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", wintypes.DWORD),
                ("cntThreads", wintypes.DWORD), ("th32ParentProcessID", wintypes.DWORD),
                ("pcPriClassBase", ctypes.c_long), ("dwFlags", wintypes.DWORD), ("szExeFile", ctypes.c_wchar * 260)]


class TreeStats:
    """CPU and memory of everything Cicora runs: this process, its children (ffmpeg, the app window
    and the window's WebView2 processes) and any other roots given (a window opened by another
    Cicora.exe). Memory is the private working set, the number Task Manager shows."""

    def __init__(self):
        self._handles: dict[int, int] = {}
        self._cpu = ProcessStats()

    @staticmethod
    def processes() -> dict[int, tuple[int, str]]:
        """pid -> (parent pid, exe name)"""
        k32 = ctypes.windll.kernel32
        k32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        snap = k32.CreateToolhelp32Snapshot(2, 0)  # TH32CS_SNAPPROCESS
        out = {}
        if not snap or snap == wintypes.HANDLE(-1).value:
            return out
        try:
            e = _Entry(); e.dwSize = ctypes.sizeof(e)
            ok = k32.Process32FirstW(snap, ctypes.byref(e))
            while ok:
                out[e.th32ProcessID] = (e.th32ParentProcessID, e.szExeFile)
                ok = k32.Process32NextW(snap, ctypes.byref(e))
        finally:
            k32.CloseHandle(snap)
        return out

    def _handle(self, pid: int) -> int | None:
        h = self._handles.get(pid)
        if h is None:
            h = ctypes.windll.kernel32.OpenProcess(0x1000 | 0x0010, False, pid)  # QUERY_LIMITED_INFORMATION | VM_READ
            if not h:
                return None
            self._handles[pid] = h
        return h

    @staticmethod
    def _private_ws(h: int) -> float:
        m = _Mem2(); m.cb = ctypes.sizeof(m)
        if ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(h), ctypes.byref(m), m.cb):
            return (m.PrivateWorkingSetSize or m.PrivateUsage) / 1048576
        m1 = ProcessStats._Mem(); m1.cb = ctypes.sizeof(m1)  # older Windows: private bytes
        ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(h), ctypes.byref(m1), m1.cb)
        return m1.PrivateUsage / 1048576

    def sample(self, roots: dict[str, int]) -> dict:
        """roots: {"app": pid, "window": pid}. Returns cpu %, memory MB in total and per part
        (app = this process, recorder = ffmpeg, window = the window and WebView2)."""
        procs = self.processes()
        kids: dict[int, list[int]] = {}
        for pid, (ppid, _) in procs.items():
            kids.setdefault(ppid, []).append(pid)
        part_of: dict[int, str] = {}
        for part, root in roots.items():
            if not root or root not in procs:
                continue
            stack = [root]
            while stack:
                pid = stack.pop()
                if pid in part_of:
                    continue
                name = procs[pid][1].lower()
                part_of[pid] = "recorder" if name.startswith("ffmpeg") else ("window" if pid != roots.get("app") and (part == "window" or "webview" in name or name.startswith(("cicora", "clipco"))) else part)
                stack.extend(kids.get(pid, []))
        mem = {"app": 0.0, "recorder": 0.0, "window": 0.0}
        cpu = 0.0
        for pid, part in part_of.items():
            h = self._handle(pid)
            if not h:
                continue
            c, _ = self._cpu.sample(h)
            cpu += c
            mem[part] = mem.get(part, 0.0) + self._private_ws(h)
        for pid in [p for p in self._handles if p not in part_of]:  # gone: let the handle go
            h = self._handles.pop(pid)
            self._cpu.forget(h)
            ctypes.windll.kernel32.CloseHandle(h)
        return {"cpu": cpu, "memory": sum(mem.values()), "parts": {k: round(v) for k, v in mem.items()}}


class _BasicLimits(ctypes.Structure):
    _fields_ = [("PerProcessUserTimeLimit", ctypes.c_int64), ("PerJobUserTimeLimit", ctypes.c_int64),
                ("LimitFlags", wintypes.DWORD), ("MinimumWorkingSetSize", ctypes.c_size_t),
                ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", wintypes.DWORD),
                ("Affinity", ctypes.c_size_t), ("PriorityClass", wintypes.DWORD),
                ("SchedulingClass", wintypes.DWORD)]


class _ExtendedLimits(ctypes.Structure):
    _fields_ = [("Basic", _BasicLimits), ("IoInfo", ctypes.c_uint64 * 6),
                ("ProcessMemoryLimit", ctypes.c_size_t), ("JobMemoryLimit", ctypes.c_size_t),
                ("PeakProcessMemoryUsed", ctypes.c_size_t), ("PeakJobMemoryUsed", ctypes.c_size_t)]


_job = None


def _kill_with_app(proc: subprocess.Popen) -> None:
    """Put a child process in a job that Windows kills when this app exits for
    any reason (crash, Task Manager, forced quit), so FFmpeg is never orphaned
    and left recording the screen."""
    global _job
    k32 = ctypes.windll.kernel32
    k32.CreateJobObjectW.restype = wintypes.HANDLE
    if _job is None:
        job = k32.CreateJobObjectW(None, None)
        info = _ExtendedLimits()
        info.Basic.LimitFlags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not job or not k32.SetInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info)):
            return
        _job = job
    k32.AssignProcessToJobObject(wintypes.HANDLE(_job), wintypes.HANDLE(int(proc._handle)))  # noqa: SLF001


class FFmpegProcess:
    """A long-running ffmpeg process that can be stopped cleanly."""

    def __init__(self, args: list[str], log_path: Path | None = None):
        self.args = args
        self.log_path = log_path
        self.proc: subprocess.Popen | None = None
        self._log = None

    def start(self) -> None:
        if self.log_path:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            self._log = open(self.log_path, "w", encoding="utf-8", errors="replace")
        self.proc = subprocess.Popen(
            self.args, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
            stderr=self._log or subprocess.DEVNULL,
            creationflags=NO_WINDOW | BELOW_NORMAL)
        _kill_with_app(self.proc)

    @property
    def running(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    @property
    def handle(self) -> int | None:
        return int(self.proc._handle) if self.running else None  # noqa: SLF001

    def stop(self, timeout: float = 10.0) -> None:
        if not self.proc:
            return
        if self.proc.poll() is None:
            try:
                self.proc.stdin.write(b"q")  # graceful: finish and close files
                self.proc.stdin.flush()
                self.proc.wait(timeout=timeout)
            except (OSError, subprocess.TimeoutExpired):
                self.proc.kill()
                self.proc.wait()
        if self._log:
            self._log.close()
            self._log = None
        self.proc = None
