"""Game audio via WASAPI loopback (pure ctypes, no dependencies).

Two modes:
  * process loopback (pid given): only the sound of one process tree, e.g.
    the League game, so Discord, music and browser audio are left out.
    Needs Windows 10 2004+ (ActivateAudioInterfaceAsync).
  * system loopback (no pid): everything playing on the default output.

Raw PCM is streamed to FFmpeg over a localhost TCP socket. When nothing is
playing WASAPI delivers no packets, so we pad with silence to keep audio in
sync with video.
"""

from __future__ import annotations

import ctypes
import logging
import socket
import threading
import time
from ctypes import POINTER, byref, c_uint32, c_uint64, c_void_p, wintypes

log = logging.getLogger(__name__)

_ole32 = ctypes.OleDLL("ole32")
_ole32.CoTaskMemFree.restype = None
_ole32.CoTaskMemFree.argtypes = [c_void_p]
_kernel32 = ctypes.windll.kernel32
_kernel32.CreateEventW.restype = wintypes.HANDLE
_kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]


class GUID(ctypes.Structure):
    _fields_ = [("d1", c_uint32), ("d2", ctypes.c_uint16), ("d3", ctypes.c_uint16),
                ("d4", ctypes.c_ubyte * 8)]

    @classmethod
    def parse(cls, s: str) -> "GUID":
        h = s.replace("-", "")
        return cls(int(h[0:8], 16), int(h[8:12], 16), int(h[12:16], 16),
                   (ctypes.c_ubyte * 8)(*bytes.fromhex(h[16:])))


class WAVEFORMATEX(ctypes.Structure):
    _pack_ = 1
    _fields_ = [("wFormatTag", wintypes.WORD), ("nChannels", wintypes.WORD),
                ("nSamplesPerSec", wintypes.DWORD), ("nAvgBytesPerSec", wintypes.DWORD),
                ("nBlockAlign", wintypes.WORD), ("wBitsPerSample", wintypes.WORD),
                ("cbSize", wintypes.WORD)]


class WAVEFORMATEXTENSIBLE(ctypes.Structure):
    _pack_ = 1
    _fields_ = [("Format", WAVEFORMATEX), ("wValidBitsPerSample", wintypes.WORD),
                ("dwChannelMask", wintypes.DWORD), ("SubFormat", GUID)]


class _BLOB(ctypes.Structure):
    _fields_ = [("cbSize", ctypes.c_ulong), ("pBlobData", c_void_p)]


class _PROPVARIANT(ctypes.Structure):
    _fields_ = [("vt", ctypes.c_ushort), ("r1", ctypes.c_ushort), ("r2", ctypes.c_ushort),
                ("r3", ctypes.c_ushort), ("blob", _BLOB)]


class _ACTIVATION_PARAMS(ctypes.Structure):
    _fields_ = [("ActivationType", ctypes.c_int), ("TargetProcessId", wintypes.DWORD),
                ("ProcessLoopbackMode", ctypes.c_int)]


CLSID_MMDeviceEnumerator = GUID.parse("BCDE0395-E52F-467C-8E3D-C4579291692E")
IID_IMMDeviceEnumerator = GUID.parse("A95664D2-9614-4F35-A746-DE8DB63617E6")
IID_IAudioClient = GUID.parse("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2")
IID_IAudioCaptureClient = GUID.parse("C8ADBD64-E71E-48A0-A4DE-185C395CD317")
IID_IUnknown = GUID.parse("00000000-0000-0000-C000-000000000046")
IID_IAgileObject = GUID.parse("94EA2B94-E9CC-49E0-C0FF-EE64CA8F5B90")
IID_ICompletionHandler = GUID.parse("41D949AB-9862-444A-80F6-C261334DA5EB")

CLSCTX_ALL = 23
AUDCLNT_SHAREMODE_SHARED = 0
AUDCLNT_STREAMFLAGS_LOOPBACK = 0x00020000
AUDCLNT_STREAMFLAGS_EVENTCALLBACK = 0x00040000
AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM = 0x80000000
AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY = 0x08000000
AUDCLNT_BUFFERFLAGS_SILENT = 0x2
WAVE_FORMAT_IEEE_FLOAT = 3
WAVE_FORMAT_EXTENSIBLE = 0xFFFE
VT_BLOB = 65
E_NOINTERFACE = -2147467262


def _com(obj: c_void_p, index: int, *argtypes):
    """Return a callable for vtable slot `index` of COM object `obj`."""
    vtbl = ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0]
    proto = ctypes.WINFUNCTYPE(ctypes.HRESULT, c_void_p, *argtypes)
    fn = proto(vtbl[index])
    return lambda *args: fn(obj, *args)


def _release(obj) -> None:
    if obj:
        vtbl = ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0]
        ctypes.WINFUNCTYPE(c_uint32, c_void_p)(vtbl[2])(obj)


class _CompletionHandler:
    """Minimal agile COM object implementing
    IActivateAudioInterfaceCompletionHandler, built by hand with ctypes."""

    def __init__(self):
        self.done = threading.Event()
        self.operation = None
        qi = ctypes.WINFUNCTYPE(ctypes.c_long, c_void_p, POINTER(GUID), POINTER(c_void_p))
        ref = ctypes.WINFUNCTYPE(ctypes.c_ulong, c_void_p)
        completed = ctypes.WINFUNCTYPE(ctypes.c_long, c_void_p, c_void_p)
        self._fns = [qi(self._query), ref(lambda this: 1), ref(lambda this: 1),
                     completed(self._completed)]
        self._vtbl = (c_void_p * 4)(*(ctypes.cast(f, c_void_p) for f in self._fns))
        self._obj = (c_void_p * 1)(ctypes.cast(self._vtbl, c_void_p))
        self.ptr = ctypes.cast(self._obj, c_void_p)

    def _query(self, this, riid, ppv):
        wanted = bytes(riid.contents)
        if wanted in (bytes(IID_IUnknown), bytes(IID_IAgileObject), bytes(IID_ICompletionHandler)):
            ppv[0] = this
            return 0
        ppv[0] = None
        return E_NOINTERFACE

    def _completed(self, this, operation):
        self.operation = operation
        self.done.set()
        return 0


def _activate_process_loopback(pid: int) -> c_void_p:
    """IAudioClient capturing only `pid` and its child processes."""
    params = _ACTIVATION_PARAMS(1, pid, 0)  # PROCESS_LOOPBACK, INCLUDE_TARGET_PROCESS_TREE
    pv = _PROPVARIANT(vt=VT_BLOB)
    pv.blob.cbSize = ctypes.sizeof(params)
    pv.blob.pBlobData = ctypes.cast(ctypes.pointer(params), c_void_p)
    handler = _CompletionHandler()
    op = c_void_p()
    activate = ctypes.OleDLL("Mmdevapi").ActivateAudioInterfaceAsync
    activate.argtypes = [ctypes.c_wchar_p, POINTER(GUID), c_void_p, c_void_p, POINTER(c_void_p)]
    activate("VAD\\Process_Loopback", byref(IID_IAudioClient), ctypes.cast(byref(pv), c_void_p),
             handler.ptr, byref(op))
    if not handler.done.wait(5):
        _release(op)
        raise RuntimeError("process audio activation timed out")
    hr, client = ctypes.c_long(), c_void_p()
    _com(op, 3, POINTER(ctypes.c_long), POINTER(c_void_p))(byref(hr), byref(client))
    _release(op)
    if hr.value < 0 or not client:
        raise OSError(f"process audio activation failed (0x{hr.value & 0xFFFFFFFF:08X})")
    return client


class LoopbackStream:
    """Serves loopback PCM to one TCP client (FFmpeg).

    Usage: s = LoopbackStream(pid); s.open(); give s.ffmpeg_input_args() to
    FFmpeg; FFmpeg connects and audio flows until s.close().
    """

    def __init__(self, pid: int | None = None):
        self.pid = pid
        self.sample_rate = 48000
        self.channels = 2
        self.sample_fmt = "f32le"
        self.port = 0
        self._server: socket.socket | None = None
        self._thread: threading.Thread | None = None
        self._stop = threading.Event()
        self._probed = threading.Event()
        self.error: str | None = None

    def open(self, probe_timeout: float = 6.0) -> None:
        self._server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self._server.bind(("127.0.0.1", 0))
        self._server.listen(1)
        self._server.settimeout(0.5)
        self.port = self._server.getsockname()[1]
        self._stop.clear()
        self._thread = threading.Thread(target=self._run, name="loopback", daemon=True)
        self._thread.start()
        # Wait until the device format is known so FFmpeg gets the right args.
        if not self._probed.wait(probe_timeout):
            self.error = "Audio device didn't respond"
        if self.error:
            self.close()
            raise RuntimeError(self.error)

    def ffmpeg_input_args(self) -> list[str]:
        return ["-f", self.sample_fmt, "-ar", str(self.sample_rate), "-ac", str(self.channels),
                "-i", f"tcp://127.0.0.1:{self.port}"]

    def close(self) -> None:
        self._stop.set()
        if self._thread and self._thread is not threading.current_thread():
            self._thread.join(timeout=3)
        if self._server:
            self._server.close()
            self._server = None

    # -- capture thread ------------------------------------------------------
    def _open_system(self):
        enum, dev, client = c_void_p(), c_void_p(), c_void_p()
        try:
            _ole32.CoCreateInstance(byref(CLSID_MMDeviceEnumerator), None, CLSCTX_ALL,
                                    byref(IID_IMMDeviceEnumerator), byref(enum))
            _com(enum, 4, ctypes.c_int, ctypes.c_int, POINTER(c_void_p))(0, 0, byref(dev))
            _com(dev, 3, POINTER(GUID), wintypes.DWORD, c_void_p, POINTER(c_void_p))(
                byref(IID_IAudioClient), CLSCTX_ALL, None, byref(client))
        finally:
            _release(dev)
            _release(enum)
        fmt_ptr = POINTER(WAVEFORMATEX)()
        _com(client, 8, POINTER(POINTER(WAVEFORMATEX)))(byref(fmt_ptr))
        fmt = fmt_ptr.contents
        tag = fmt.wFormatTag
        if tag == WAVE_FORMAT_EXTENSIBLE:
            tag = ctypes.cast(fmt_ptr, POINTER(WAVEFORMATEXTENSIBLE)).contents.SubFormat.d1
        fmt_name = "f32le" if tag == WAVE_FORMAT_IEEE_FLOAT else {
            16: "s16le", 24: "s24le", 32: "s32le"}[fmt.wBitsPerSample]
        return client, fmt_ptr, fmt_name, fmt.nSamplesPerSec, fmt.nChannels, fmt.nBlockAlign, \
            AUDCLNT_STREAMFLAGS_LOOPBACK

    def _open_process(self):
        client = _activate_process_loopback(self.pid)
        fmt = WAVEFORMATEX(WAVE_FORMAT_IEEE_FLOAT, 2, 48000, 48000 * 8, 8, 32, 0)
        self._own_fmt = fmt  # keep alive
        flags = (AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                 | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY)
        return client, ctypes.pointer(fmt), "f32le", 48000, 2, 8, flags

    def _run(self) -> None:
        _ole32.CoInitializeEx(None, 0)  # MTA
        client = capture = c_void_p()
        fmt_ptr = None
        owned_fmt = False
        event = None
        conn = None
        try:
            if self.pid:
                client, fmt_ptr, fmt_name, rate, ch, block, flags = self._open_process()
            else:
                client, fmt_ptr, fmt_name, rate, ch, block, flags = self._open_system()
                owned_fmt = True
            self.sample_fmt, self.sample_rate, self.channels = fmt_name, rate, ch
            _com(client, 3, ctypes.c_int, wintypes.DWORD, ctypes.c_longlong, ctypes.c_longlong,
                 POINTER(WAVEFORMATEX), c_void_p)(
                AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, fmt_ptr, None)
            if flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK:
                event = _kernel32.CreateEventW(None, False, False, None)
                _com(client, 13, wintypes.HANDLE)(event)
            capture = c_void_p()
            _com(client, 14, POINTER(GUID), POINTER(c_void_p))(byref(IID_IAudioCaptureClient),
                                                               byref(capture))
            get_next = _com(capture, 5, POINTER(c_uint32))
            get_buf = _com(capture, 3, POINTER(c_void_p), POINTER(c_uint32), POINTER(wintypes.DWORD),
                           POINTER(c_uint64), POINTER(c_uint64))
            rel_buf = _com(capture, 4, c_uint32)
        except Exception as exc:  # noqa: BLE001 -- any COM failure means "no game audio"
            self.error = f"Game audio unavailable: {exc}"
            self._probed.set()
            self._cleanup(client, capture, fmt_ptr if owned_fmt else None, event)
            return
        self._probed.set()

        while not self._stop.is_set():  # wait for FFmpeg to connect
            try:
                conn, _ = self._server.accept()
                break
            except (socket.timeout, OSError):
                continue
        if conn is None:
            self._cleanup(client, capture, fmt_ptr if owned_fmt else None, event)
            return

        _com(client, 10)()  # Start
        start = time.perf_counter()
        written = 0
        last_data = start
        IDLE = 0.25  # pad with silence only once nothing has arrived for this long
        packet, data, flags_out = c_uint32(), c_void_p(), wintypes.DWORD()
        try:
            while not self._stop.is_set():
                if event:
                    _kernel32.WaitForSingleObject(event, 20)
                else:
                    time.sleep(0.01)
                chunks = []
                get_next(byref(packet))
                while packet.value:
                    frames = c_uint32()
                    get_buf(byref(data), byref(frames), byref(flags_out), None, None)
                    n = frames.value
                    if flags_out.value & AUDCLNT_BUFFERFLAGS_SILENT or not data:
                        chunks.append(bytes(n * block))
                    else:
                        chunks.append(ctypes.string_at(data, n * block))
                    rel_buf(n)
                    written += n
                    get_next(byref(packet))
                now = time.perf_counter()
                if chunks:
                    last_data = now
                # Nothing playing -> no packets; pad with silence to keep sync. Only when the
                # stream has really gone quiet: packets that are merely late (a busy CPU, a
                # Python pause) still arrive, and padding before them would cut gaps into the
                # sound and slowly push it out of sync with the video.
                expected = int((now - start) * self.sample_rate)
                if now - last_data > IDLE and expected - written > self.sample_rate // 20:
                    gap = expected - written
                    chunks.append(bytes(gap * block))
                    written += gap
                if chunks:
                    conn.sendall(b"".join(chunks))
        except OSError:
            pass  # FFmpeg went away
        finally:
            try:
                _com(client, 11)()  # Stop
            except OSError:
                pass
            conn.close()
            self._cleanup(client, capture, fmt_ptr if owned_fmt else None, event)

    @staticmethod
    def _cleanup(client, capture, fmt_ptr, event) -> None:
        _release(capture)
        _release(client)
        if fmt_ptr:
            _ole32.CoTaskMemFree(fmt_ptr)
        if event:
            _kernel32.CloseHandle(event)
        _ole32.CoUninitialize()
