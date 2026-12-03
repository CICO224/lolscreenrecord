"""Voice clipping: say "clip that" (or "clip it") during a game to save a clip.

Speech is recognised on this PC by Vosk (https://alphacephei.com/vosk), nothing is sent
anywhere. The recogniser only knows a few phrases (a grammar), so other talk is heard as
"unknown" and ignored; it only listens to your microphone, and only while you're in a game.

Vosk isn't in the installer: its engine (libvosk.dll from the official Windows wheel on
PyPI) and the small English model (~40 MB) download the first time you turn this on, and
both are checked against pinned SHA-256 hashes before anything is unpacked. The DLL is
loaded with ctypes, so there are no extra Python packages.
"""

from __future__ import annotations

import ctypes
import hashlib
import json
import logging
import os
import shutil
import subprocess
import threading
import time
import urllib.request
import zipfile
from pathlib import Path

from .settings import DATA_DIR

log = logging.getLogger(__name__)

VOICE_DIR = DATA_DIR / "voice"
BIN_DIR = VOICE_DIR / "bin"
MODEL_DIR = VOICE_DIR / "model"
ENGINE = (["https://files.pythonhosted.org/packages/c0/4c/deb0861f7da9696f8a255f1731bb73e9412cca29c4b3888a3fcb2a930a59/"
          "vosk-0.3.45-py3-none-win_amd64.whl"],
          "6994ddc68556c7e5730c3b6f6bad13320e3519b13ce3ed2aa25a86724e7c10ac")
# The official model, from Cicora's own GitHub release, then a copy on Hugging Face, then alphacephei.com
# (slow). The hash is the official file's, so whichever answers, the bytes are the same.
MODEL = (["https://github.com/CICO224/lolscreenrecord/releases/download/model-vosk-small-en-us-0.15/"
          "vosk-model-small-en-us-0.15.zip",
          "https://huggingface.co/ambind/vosk-model-small-en-us-0.15/resolve/main/vosk-model-small-en-us-0.15_c_.zip",
          "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip"],
         "30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498")
RATE = 16000
# What it listens for ("clip co clip that" is how "ClipCo, clip that" was heard, from the app's old name). The other words are
# decoys: without them, anything that sounds a bit like "clip that" ("flip that", "keep that", "ship it")
# gets forced into it; with them, those land on the decoy and nothing happens. Anything else is "[unk]".
PHRASES = ["clip that", "clip it", "clip co clip that", "clip co clip it",
           "flip", "skip", "kill", "click", "ship", "keep", "slip", "lip", "chip", "dip", "tip", "trip",
           "grip", "clap", "clean", "kick", "that", "it", "this", "the", "[unk]"]
COOLDOWN = 4.0  # seconds between two voice clips
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def is_trigger(text: str) -> bool:
    """True if a recognised utterance asks for a clip: "clip" then "that"/"it" (at most one word
    between, e.g. "clip click that" when you talk straight on), anywhere in it."""
    words = text.lower().split()
    return any(w == "clip" and {"that", "it"} & set(words[i + 1:i + 3]) for i, w in enumerate(words))


def ready() -> bool:
    return (BIN_DIR / "libvosk.dll").exists() and (MODEL_DIR / "am").is_dir()


def _download(urls: list[str], sha256: str, dest: Path, progress) -> None:
    err = None
    for url in urls:
        try:
            return _download_one(url, sha256, dest, progress)
        except Exception as e:  # noqa: BLE001 -- try the next source
            log.warning("voice download from %s failed: %s", url, e)
            err = e
    raise err or RuntimeError("download failed")


def _download_one(url: str, sha256: str, dest: Path, progress) -> None:
    req = urllib.request.Request(url, headers={"User-Agent": "Cicora"})
    h = hashlib.sha256()
    tmp = dest.with_suffix(".part")
    with urllib.request.urlopen(req, timeout=60) as r, open(tmp, "wb") as f:
        total = int(r.headers.get("Content-Length") or 0)
        done = 0
        while chunk := r.read(1 << 16):
            f.write(chunk)
            h.update(chunk)
            done += len(chunk)
            if total:
                progress(done / total)
    if h.hexdigest() != sha256:
        tmp.unlink(missing_ok=True)
        raise ValueError(f"download of {url.rsplit('/', 1)[-1]} didn't match its checksum")
    tmp.replace(dest)


def _extract(zip_path: Path, dest: Path, keep=lambda name: True, strip: str = "") -> None:
    """Unpack the members `keep` accepts into dest, refusing paths that leave it."""
    root = dest.resolve()
    with zipfile.ZipFile(zip_path) as z:
        for info in z.infolist():
            name = info.filename
            if info.is_dir() or not keep(name):
                continue
            rel = name[len(strip):] if strip and name.startswith(strip) else name
            out = (dest / rel).resolve()
            if root not in out.parents:
                raise ValueError(f"unsafe path in archive: {name}")
            out.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as src, open(out, "wb") as dst:
                shutil.copyfileobj(src, dst)


class Setup:
    """Downloads the engine and model once, in the background."""

    def __init__(self):
        self.status = "ready" if ready() else "missing"  # missing | downloading | ready | error
        self.progress = 0.0
        self.error = ""
        self._lock = threading.Lock()

    def info(self) -> dict:
        return {"status": self.status, "progress": round(self.progress, 3), "error": self.error}

    def start(self, on_ready=None) -> None:
        with self._lock:
            if self.status in ("downloading", "ready"):
                if self.status == "ready" and on_ready:
                    on_ready()
                return
            self.status, self.progress, self.error = "downloading", 0.0, ""
        threading.Thread(target=self._run, args=(on_ready,), daemon=True, name="voice-setup").start()

    def _run(self, on_ready) -> None:
        try:
            VOICE_DIR.mkdir(parents=True, exist_ok=True)
            if not (BIN_DIR / "libvosk.dll").exists():
                whl = VOICE_DIR / "engine.zip"
                _download(*ENGINE, whl, lambda p: setattr(self, "progress", p * 0.25))
                tmp = VOICE_DIR / "bin.tmp"
                shutil.rmtree(tmp, ignore_errors=True)
                _extract(whl, tmp, keep=lambda n: n.startswith("vosk/") and n.endswith(".dll"), strip="vosk/")
                shutil.rmtree(BIN_DIR, ignore_errors=True)
                tmp.replace(BIN_DIR)
                whl.unlink(missing_ok=True)
            if not (MODEL_DIR / "am").is_dir():
                z = VOICE_DIR / "model.zip"
                _download(*MODEL, z, lambda p: setattr(self, "progress", 0.25 + p * 0.75))
                tmp = VOICE_DIR / "model.tmp"
                shutil.rmtree(tmp, ignore_errors=True)
                _extract(z, tmp, strip="vosk-model-small-en-us-0.15/")
                shutil.rmtree(MODEL_DIR, ignore_errors=True)
                tmp.replace(MODEL_DIR)
                z.unlink(missing_ok=True)
            self.status, self.progress = "ready", 1.0
            if on_ready:
                on_ready()
        except Exception as e:  # noqa: BLE001
            log.exception("voice setup failed")
            self.status, self.error = "error", str(e)[:200] or "download failed"


class _Vosk:
    """The few libvosk calls we need, through ctypes. The model is loaded once and kept."""
    _inst: "_Vosk | None" = None
    _lock = threading.Lock()

    @classmethod
    def get(cls) -> "_Vosk":
        with cls._lock:
            if cls._inst is None:
                cls._inst = cls()
            return cls._inst

    def __init__(self):
        if hasattr(os, "add_dll_directory"):
            self._dirs = os.add_dll_directory(str(BIN_DIR))
        lib = ctypes.CDLL(str(BIN_DIR / "libvosk.dll"))
        vp, cp = ctypes.c_void_p, ctypes.c_char_p
        lib.vosk_set_log_level.argtypes = [ctypes.c_int]
        lib.vosk_model_new.argtypes, lib.vosk_model_new.restype = [cp], vp
        lib.vosk_recognizer_new_grm.argtypes, lib.vosk_recognizer_new_grm.restype = [vp, ctypes.c_float, cp], vp
        lib.vosk_recognizer_accept_waveform.argtypes = [vp, cp, ctypes.c_int]
        lib.vosk_recognizer_accept_waveform.restype = ctypes.c_int
        lib.vosk_recognizer_result.argtypes, lib.vosk_recognizer_result.restype = [vp], cp
        lib.vosk_recognizer_reset.argtypes = [vp]
        lib.vosk_recognizer_free.argtypes = [vp]
        lib.vosk_set_log_level(-1)
        self.lib = lib
        self.model = None
        for enc in ("utf-8", "mbcs"):  # Kaldi opens files with narrow paths
            try:
                self.model = lib.vosk_model_new(str(MODEL_DIR).encode(enc))
            except (UnicodeEncodeError, LookupError):
                continue
            if self.model:
                break
        if not self.model:
            raise RuntimeError("couldn't load the speech model")

    def recognizer(self):
        rec = self.lib.vosk_recognizer_new_grm(self.model, float(RATE), json.dumps(PHRASES).encode())
        if not rec:
            raise RuntimeError("couldn't start the speech recognizer")
        return rec


class Listener:
    """Listens to one microphone until stop(); calls on_trigger() when you say "clip that"."""

    def __init__(self, ffmpeg: str, microphone: str, on_trigger):
        self.ffmpeg, self.mic, self.on_trigger = ffmpeg, microphone, on_trigger
        self.input = ["-f", "dshow", "-audio_buffer_size", "50", "-i", f"audio={microphone}"]
        self._stop = threading.Event()
        self._proc: subprocess.Popen | None = None
        self.error = ""
        self._thread = threading.Thread(target=self._run, daemon=True, name="voice")

    def start(self) -> "Listener":
        self._thread.start()
        return self

    def stop(self) -> None:
        self._stop.set()
        p = self._proc
        if p and p.poll() is None:
            p.terminate()

    def _run(self) -> None:
        vosk = rec = None
        try:
            vosk = _Vosk.get()
            rec = vosk.recognizer()
            self._proc = subprocess.Popen(
                [self.ffmpeg, "-hide_banner", "-loglevel", "error", *self.input,
                 "-ac", "1", "-ar", str(RATE), "-f", "s16le", "-"],
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                creationflags=NO_WINDOW)
            if self._stop.is_set():
                self._proc.terminate()
            last = 0.0
            while not self._stop.is_set():
                data = self._proc.stdout.read(3200)  # 0.1 s of audio
                if not data:
                    break
                if vosk.lib.vosk_recognizer_accept_waveform(rec, data, len(data)):  # end of an utterance
                    text = json.loads(vosk.lib.vosk_recognizer_result(rec) or b"{}").get("text", "")
                    if is_trigger(text) and time.monotonic() - last > COOLDOWN:
                        last = time.monotonic()
                        log.info("voice clip: %r", text)
                        try:
                            self.on_trigger()
                        except Exception:  # noqa: BLE001
                            log.exception("voice clip failed")
            if not self._stop.is_set():
                self.error = "The microphone stopped"
        except Exception as e:  # noqa: BLE001
            log.exception("voice listener failed")
            self.error = str(e)[:200]
        finally:
            if self._proc and self._proc.poll() is None:
                self._proc.terminate()
            if vosk and rec:
                vosk.lib.vosk_recognizer_free(rec)
