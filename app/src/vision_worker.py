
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
