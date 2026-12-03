"""Vision model (optional): looks at a few frames of each highlight to judge how much is happening on
screen, and gives the personal keep model a "visual fingerprint" of each play to learn from.

It runs in a small helper process of its own, made only of official, checksum-verified downloads:
the embeddable Python 3.13 from python.org, ONNX Runtime and NumPy from PyPI, and MobileNetV2 (an
ImageNet image model, Apache 2.0) from the ONNX model zoo. CLIPCO starts it after a game, it analyses,
then exits, so its memory (measured: about 120 MB together with its frame grabber) is always freed and it never runs while you play.
Nothing is sent anywhere. About 55 MB to download, once, when you turn it on.
"""

from __future__ import annotations

import hashlib
import json
import logging
import shutil
import subprocess
import threading
import time
import zipfile
from pathlib import Path

from .settings import DATA_DIR
from .voice import _download, _extract

log = logging.getLogger(__name__)

VISION_DIR = DATA_DIR / "vision"
PY_DIR, LIB_DIR = VISION_DIR / "python", VISION_DIR / "lib"
MODEL = VISION_DIR / "mobilenetv2-12.onnx"
WORKER = VISION_DIR / "worker.py"
FILES = {  # (sources, sha256)
    "python": (["https://www.python.org/ftp/python/3.13.17/python-3.13.17-embed-amd64.zip"],
               "9e35319bffedab8b36ad44d8f377cb4f1733bcec257a0b6d04d94f01486ddb38"),
    "onnxruntime": (["https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/"
                     "onnxruntime-1.32.0-cp313-cp313-win_amd64.whl"],
                    "c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d"),
    "numpy": (["https://files.pythonhosted.org/packages/45/74/bb9161943fb65caf24e4bb04c788f5c7815e6cb78ac595e7f46781033c82/"
               "numpy-2.5.5-cp313-cp313-win_amd64.whl"],
              "e0608d1585557b68dcb6a70a41654f7536567960afad79d91752d2863b242b68"),
    "model": (["https://huggingface.co/onnxmodelzoo/mobilenetv2-12/resolve/main/mobilenetv2-12.onnx",
               "https://github.com/onnx/models/raw/main/validated/vision/classification/mobilenet/model/mobilenetv2-12.onnx"],
              "c0c3f76d93fa3fd6580652a45618618a220fced18babf65774ed169de0432ad5"),
}
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
BELOW_NORMAL = 0x4000

# The helper's own code. It reads a job (JSON) and writes results (JSON); see `analyze`.
WORKER_SOURCE = r'''
import ctypes, json, subprocess, sys
from ctypes import wintypes
import numpy as np
import onnxruntime as ort

FRAMES, SIZE = 6, 224
MEAN = np.array([0.485, 0.456, 0.406], np.float32).reshape(1, 3, 1, 1)
STD = np.array([0.229, 0.224, 0.225], np.float32).reshape(1, 3, 1, 1)


def peak_mb():
    class M(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD), ("PeakWorkingSetSize", ctypes.c_size_t),
                    ("WorkingSetSize", ctypes.c_size_t), ("a", ctypes.c_size_t), ("b", ctypes.c_size_t),
                    ("c", ctypes.c_size_t), ("d", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                    ("PeakPagefileUsage", ctypes.c_size_t)]
    m = M(); m.cb = ctypes.sizeof(m)
    gp = ctypes.windll.psapi.GetProcessMemoryInfo
    gp.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
    gp(wintypes.HANDLE(-1), ctypes.byref(m), m.cb)  # -1: this process
    return round(m.PeakWorkingSetSize / 1048576), round(m.PeakPagefileUsage / 1048576)


def frames(ffmpeg, path, at):
    r = subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-threads", "2", "-ss", f"{max(0.0, at):.2f}", "-i", path,
                        "-t", str(FRAMES), "-vf", f"fps=1,scale={SIZE}:{SIZE}", "-frames:v", str(FRAMES),
                        "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True, timeout=60,
                       creationflags=0x08000000)
    n = len(r.stdout) // (SIZE * SIZE * 3)
    return np.frombuffer(r.stdout[: n * SIZE * SIZE * 3], np.uint8).reshape(n, SIZE, SIZE, 3) if n else None


def main(job_path, out_path):
    job = json.load(open(job_path, encoding="utf-8"))
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 2            # gentle on the CPU
    opts.enable_cpu_mem_arena = False        # less memory held between runs
    sess = ort.InferenceSession(job["model"], opts, providers=["CPUExecutionProvider"])
    name = sess.get_inputs()[0].name
    proj = np.random.default_rng(7).standard_normal((1000, 64)).astype(np.float32) / 8  # fixed 1000 -> 64 projection
    out = {}
    for it in job["items"]:
        f = frames(job["ffmpeg"], it["path"], it["start"] + max(0.0, it["key"] - 2.0))
        if f is None:
            continue
        x = (f.astype(np.float32) / 255.0).transpose(0, 3, 1, 2)
        x = (x - MEAN) / STD
        logits = sess.run(None, {name: x})[0]                       # (n, 1000)
        p = np.exp(logits - logits.max(1, keepdims=True)); p /= p.sum(1, keepdims=True)
        emb = np.log(p.mean(0) + 1e-6) @ proj
        emb = emb / (np.linalg.norm(emb) + 1e-9)
        g = f.astype(np.float32).mean(3)                             # grey frames
        motion = float(np.abs(np.diff(g, axis=0)).mean() / 64.0) if len(g) > 1 else 0.0
        bright = g.reshape(len(g), -1).mean(1)
        flash = float(max(0.0, bright.max() - np.median(bright)) / 64.0)
        sat = f.astype(np.float32); sat = float((sat.max(3) - sat.min(3)).mean() / 255.0)
        out[it["id"]] = {"emb": [round(float(v), 4) for v in emb], "motion": round(min(1.0, motion), 4),
                         "flash": round(min(1.0, flash), 4), "color": round(sat, 4)}
    ws, commit = peak_mb()
    json.dump({"items": out, "peak_mb": ws, "peak_commit_mb": commit}, open(out_path, "w", encoding="utf-8"))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
'''


def ready() -> bool:
    return (PY_DIR / "python.exe").exists() and (LIB_DIR / "onnxruntime").is_dir() and \
        (LIB_DIR / "numpy").is_dir() and MODEL.exists()


class Setup:
    """Downloads the helper once, in the background (like voice clipping)."""

    def __init__(self):
        self.status = "ready" if ready() else "missing"  # missing | downloading | ready | error
        self.progress = 0.0
        self.error = ""
        self._lock = threading.Lock()

    def info(self) -> dict:
        return {"status": self.status, "progress": round(self.progress, 3), "error": self.error}

    def start(self) -> None:
        with self._lock:
            if self.status in ("downloading", "ready"):
                return
            self.status, self.progress, self.error = "downloading", 0.0, ""
        threading.Thread(target=self._run, daemon=True, name="vision-setup").start()

    def _run(self) -> None:
        try:
            VISION_DIR.mkdir(parents=True, exist_ok=True)
            steps = [("python", 0.0, 0.2), ("onnxruntime", 0.2, 0.5), ("numpy", 0.5, 0.75), ("model", 0.75, 1.0)]
            for key, a, b in steps:
                urls, sha = FILES[key]
                tmp = VISION_DIR / f"{key}.download"
                if key == "model":
                    if MODEL.exists():
                        continue
                    _download(urls, sha, tmp, lambda p: setattr(self, "progress", a + p * (b - a)))
                    tmp.replace(MODEL)
                    continue
                target = PY_DIR if key == "python" else LIB_DIR / ("onnxruntime" if key == "onnxruntime" else "numpy")
                if target.exists():
                    continue
                _download(urls, sha, tmp, lambda p: setattr(self, "progress", a + p * (b - a)))
                if key == "python":
                    t = VISION_DIR / "python.tmp"
                    shutil.rmtree(t, ignore_errors=True)
                    _extract(tmp, t)
                    pth = next(t.glob("python3*._pth"))  # let it find our libraries
                    pth.write_text(pth.read_text() + "\n..\\lib\n", encoding="utf-8")
                    t.replace(PY_DIR)
                else:
                    t = VISION_DIR / "lib.tmp"
                    shutil.rmtree(t, ignore_errors=True)
                    _extract(tmp, t, keep=lambda n: n.split("/")[0] in ("onnxruntime", "numpy", "numpy.libs"))
                    LIB_DIR.mkdir(parents=True, exist_ok=True)
                    for d in t.iterdir():
                        if not (LIB_DIR / d.name).exists():
                            d.replace(LIB_DIR / d.name)
                    shutil.rmtree(t, ignore_errors=True)
                tmp.unlink(missing_ok=True)
            WORKER.write_text(WORKER_SOURCE, encoding="utf-8")
            self.status, self.progress = "ready", 1.0
        except Exception as e:  # noqa: BLE001
            log.exception("vision setup failed")
            self.status, self.error = "error", str(e)[:200] or "download failed"


def analyze(ffmpeg: str, items: list[dict], timeout: float = 600) -> tuple[dict, int]:
    """Run the helper on items [{"id", "path", "start", "key"}]: returns ({id: features}, peak MB).
    Low priority, so a running game (or anything else) always comes first."""
    if not ready() or not items:
        return {}, 0
    if not WORKER.exists() or WORKER.read_text(encoding="utf-8") != WORKER_SOURCE:
        WORKER.write_text(WORKER_SOURCE, encoding="utf-8")  # keep the helper's code in step with this version
    stamp = f"{int(time.time() * 1000)}"
    job, out = VISION_DIR / f"job-{stamp}.json", VISION_DIR / f"out-{stamp}.json"
    job.write_text(json.dumps({"ffmpeg": ffmpeg, "model": str(MODEL),
                               "items": [{"id": str(i["id"]), "path": str(i["path"]), "start": float(i.get("start") or 0),
                                          "key": float(i.get("key") or 0)} for i in items]}), encoding="utf-8")
    try:
        import os
        env = {**os.environ, "OPENBLAS_NUM_THREADS": "1", "OMP_NUM_THREADS": "2", "MKL_NUM_THREADS": "1"}
        # one or two threads: NumPy's math library otherwise sets aside a buffer for every CPU thread
        r = subprocess.run([str(PY_DIR / "python.exe"), "-I", str(WORKER), str(job), str(out)], capture_output=True,
                           text=True, timeout=timeout, creationflags=NO_WINDOW | BELOW_NORMAL, cwd=str(VISION_DIR), env=env)
        if r.returncode != 0:
            log.warning("vision helper failed: %s", (r.stderr or "")[-500:])
            return {}, 0
        res = json.loads(out.read_text(encoding="utf-8"))
        log.info("vision: %d highlights, peak %s MB in use, %s MB reserved", len(res.get("items", {})),
                 res.get("peak_mb"), res.get("peak_commit_mb"))
        return res.get("items", {}), int(res.get("peak_mb") or 0)
    except Exception:  # noqa: BLE001
        log.exception("vision helper")
        return {}, 0
    finally:
        job.unlink(missing_ok=True)
        out.unlink(missing_ok=True)
