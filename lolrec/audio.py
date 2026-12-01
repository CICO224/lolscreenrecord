"""Game/desktop audio via WASAPI loopback (pure ctypes, no dependencies).

Most PCs have no "Stereo Mix" device, so FFmpeg can't record what you hear on
its own. This captures the default output device in loopback mode and streams
raw PCM to FFmpeg over a localhost TCP socket. When nothing is playing WASAPI
delivers no packets, so we pad with silence to keep audio in sync with video.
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


CLSID_MMDeviceEnumerator = GUID.parse("BCDE0395-E52F-467C-8E3D-C4579291692E")
IID_IMMDeviceEnumerator = GUID.parse("A95664D2-9614-4F35-A746-DE8DB63617E6")
IID_IAudioClient = GUID.parse("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2")
IID_IAudioCaptureClient = GUID.parse("C8ADBD64-E71E-48A0-A4DE-185C395CD317")

CLSCTX_ALL = 23
AUDCLNT_SHAREMODE_SHARED = 0
AUDCLNT_STREAMFLAGS_LOOPBACK = 0x00020000
AUDCLNT_BUFFERFLAGS_SILENT = 0x2
WAVE_FORMAT_IEEE_FLOAT = 3
WAVE_FORMAT_EXTENSIBLE = 0xFFFE


def _com(obj: c_void_p, index: int, *argtypes):
    """Return a callable for vtable slot `index` of COM object `obj`."""
    vtbl = ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0]
    proto = ctypes.WINFUNCTYPE(ctypes.HRESULT, c_void_p, *argtypes)
    fn = proto(vtbl[index])
    return lambda *args: fn(obj, *args)


def _release(obj: c_void_p) -> None:
    if obj:
        vtbl = ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0]
        ctypes.WINFUNCTYPE(c_uint32, c_void_p)(vtbl[2])(obj)


class LoopbackStream:
    """Serves loopback PCM to one TCP client (FFmpeg).

    Usage: s = LoopbackStream(); s.open(); give s.ffmpeg_input_args() to
    FFmpeg; FFmpeg connects and audio flows until s.close().
    """

    def __init__(self):
        self.sample_rate = 48000
        self.channels = 2
        self.sample_fmt = "f32le"
        self.port = 0
        self._server: socket.socket | None = None
        self._thread: threading.Thread | None = None
        self._stop = threading.Event()
        self._probed = threading.Event()
        self.error: str | None = None

    def open(self, probe_timeout: float = 3.0) -> None:
        self._server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self._server.bind(("127.0.0.1", 0))
        self._server.listen(1)
        self._server.settimeout(0.5)
        self.port = self._server.getsockname()[1]
        self._stop.clear()
        self._thread = threading.Thread(target=self._run, name="loopback", daemon=True)
        self._thread.start()
        # Wait until the device format is known so FFmpeg gets the right args.
        self._probed.wait(probe_timeout)
        if self.error:
            raise RuntimeError(self.error)

    def ffmpeg_input_args(self) -> list[str]:
        return ["-f", self.sample_fmt,
                "-ar", str(self.sample_rate), "-ac", str(self.channels),
                "-i", f"tcp://127.0.0.1:{self.port}"]

    def close(self) -> None:
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=3)
        if self._server:
            self._server.close()
            self._server = None

    # -- capture thread ------------------------------------------------------
    def _run(self) -> None:
        _ole32.CoInitializeEx(None, 0)
        enum = dev = client = capture = c_void_p()
        fmt_ptr = POINTER(WAVEFORMATEX)()
        conn = None
        try:
            enum = c_void_p()
            _ole32.CoCreateInstance(byref(CLSID_MMDeviceEnumerator), None, CLSCTX_ALL,
                                    byref(IID_IMMDeviceEnumerator), byref(enum))
            dev = c_void_p()
            _com(enum, 4, ctypes.c_int, ctypes.c_int, POINTER(c_void_p))(0, 0, byref(dev))  # eRender, eConsole
            client = c_void_p()
            _com(dev, 3, POINTER(GUID), wintypes.DWORD, c_void_p, POINTER(c_void_p))(
                byref(IID_IAudioClient), CLSCTX_ALL, None, byref(client))
            _com(client, 8, POINTER(POINTER(WAVEFORMATEX)))(byref(fmt_ptr))
            fmt = fmt_ptr.contents
            tag = fmt.wFormatTag
            if tag == WAVE_FORMAT_EXTENSIBLE:
                tag = ctypes.cast(fmt_ptr, POINTER(WAVEFORMATEXTENSIBLE)).contents.SubFormat.d1
            bits = fmt.wBitsPerSample
            self.sample_fmt = "f32le" if tag == WAVE_FORMAT_IEEE_FLOAT else {16: "s16le", 24: "s24le", 32: "s32le"}[bits]
            self.sample_rate, self.channels = fmt.nSamplesPerSec, fmt.nChannels
            block = fmt.nBlockAlign

            _com(client, 3, ctypes.c_int, wintypes.DWORD, ctypes.c_longlong, ctypes.c_longlong,
                 POINTER(WAVEFORMATEX), c_void_p)(
                AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, fmt_ptr, None)
            capture = c_void_p()
            _com(client, 14, POINTER(GUID), POINTER(c_void_p))(byref(IID_IAudioCaptureClient), byref(capture))
            get_next = _com(capture, 5, POINTER(c_uint32))
            get_buf = _com(capture, 3, POINTER(c_void_p), POINTER(c_uint32), POINTER(wintypes.DWORD),
                           POINTER(c_uint64), POINTER(c_uint64))
            rel_buf = _com(capture, 4, c_uint32)
        except Exception as exc:  # noqa: BLE001 -- surface any COM failure as "no game audio"
            self.error = f"Game audio unavailable: {exc}"
            self._probed.set()
            self._cleanup(enum, dev, client, capture, fmt_ptr)
            return
        self._probed.set()

        # Wait for FFmpeg to connect.
        while not self._stop.is_set():
            try:
                conn, _ = self._server.accept()
                break
            except (socket.timeout, OSError):
                continue
        if conn is None:
            self._cleanup(enum, dev, client, capture, fmt_ptr)
            return

        _com(client, 10)()  # Start
        start = time.perf_counter()
        written = 0
        packet, data, flags = c_uint32(), c_void_p(), wintypes.DWORD()
        try:
            while not self._stop.is_set():
                chunks = []
                get_next(byref(packet))
                while packet.value:
                    frames = c_uint32()
                    get_buf(byref(data), byref(frames), byref(flags), None, None)
                    n = frames.value
                    if flags.value & AUDCLNT_BUFFERFLAGS_SILENT or not data:
                        chunks.append(bytes(n * block))
                    else:
                        chunks.append(ctypes.string_at(data, n * block))
                    rel_buf(n)
                    written += n
                    get_next(byref(packet))
                # Nothing playing -> no packets; pad with silence to keep sync.
                expected = int((time.perf_counter() - start) * self.sample_rate)
                if expected - written > self.sample_rate // 20:
                    gap = expected - written
                    chunks.append(bytes(gap * block))
                    written += gap
                if chunks:
                    conn.sendall(b"".join(chunks))
                time.sleep(0.01)
        except OSError:
            pass  # FFmpeg went away
        finally:
            try:
                _com(client, 11)()  # Stop
            except OSError:
                pass
            conn.close()
            self._cleanup(enum, dev, client, capture, fmt_ptr)

    @staticmethod
    def _cleanup(enum, dev, client, capture, fmt_ptr) -> None:
        for obj in (capture, client, dev, enum):
            _release(obj)
        if fmt_ptr:
            _ole32.CoTaskMemFree(fmt_ptr)
        _ole32.CoUninitialize()
