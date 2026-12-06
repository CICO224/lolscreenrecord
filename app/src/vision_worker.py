"""CLIPCO's vision helper: looks at a few frames of each play with CLIP (ViT-B/32 image encoder) and reports a
fingerprint of what's on screen plus how busy, flashy or grey (dead) it looks, leaving out frames where the
scoreboard or shop covers the game. Runs on this PC only."""

import ctypes, json, os, subprocess, sys
from ctypes import wintypes
import numpy as np
import onnxruntime as ort

MODEL_ID = "clip-b32"
FRAMES, SIZE = 6, 224
MEAN = np.array([0.48145466, 0.4578275, 0.40821073], np.float32).reshape(1, 3, 1, 1)
STD = np.array([0.26862954, 0.26130258, 0.27577711], np.float32).reshape(1, 3, 1, 1)
EMB = 128  # the fingerprint: 512 numbers projected to 128 (a fixed projection, so fingerprints stay comparable)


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
    """One frame a second, scaled so the short side is 224 and cropped to the middle square (as CLIP was trained)."""
    try:
        r = subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-threads", "2", "-ss", f"{max(0.0, at):.2f}", "-i", path,
                            "-t", str(FRAMES), "-vf", f"fps=1,scale=-2:{SIZE}:flags=bicubic,crop={SIZE}:{SIZE}", "-frames:v", str(FRAMES),
                            "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True, timeout=60,
                           creationflags=0x08000000)
    except (subprocess.TimeoutExpired, OSError):
        return None
    n = len(r.stdout) // (SIZE * SIZE * 3)
    return np.frombuffer(r.stdout[: n * SIZE * SIZE * 3], np.uint8).reshape(n, SIZE, SIZE, 3) if n else None


def closer(embs, pair):
    """Per frame: how much closer it is to the first of a pair than the second, on CLIP's own scale (0: no
    difference; around +-5 is a clear call). Not squashed into 0..1, which saturates."""
    t = np.array(pair, np.float32)                            # (2, 512)
    return 100.0 * (embs @ t[0] - embs @ t[1])


def screen_scores(embs, prompts):
    """How busy, flashy and grey (dead) the frames look, from the description pairs."""
    out = {}
    for name, g in prompts["groups"].items():
        d = closer(embs, g["emb"])
        out[name] = round(float(d.max() if name == "flashy" else d.mean()), 3)
    return out


def overlays(embs, prompts):
    """Frames where the scoreboard (Tab) or the shop covers the game. Compared with real pictures of them, not
    words: on recordings every one of these scored above 0 and gameplay, death screens and tooltips below."""
    return closer(embs, prompts["pictures"]["overlay"]["emb"]) > 0.0


def main(job_path, out_path):
    job = json.load(open(job_path, encoding="utf-8"))
    prompts = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "prompts.json"), encoding="utf-8"))
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 2            # gentle on the CPU
    opts.enable_cpu_mem_arena = False        # less memory held between runs
    sess = ort.InferenceSession(job["model"], opts, providers=["CPUExecutionProvider"])
    name = sess.get_inputs()[0].name
    proj = np.random.default_rng(7).standard_normal((512, EMB)).astype(np.float32) / np.sqrt(EMB)
    out = {}
    for n, it in enumerate(job["items"]):
        print(f"progress {n} {len(job['items'])}", flush=True)  # for CLIPCO's progress bar
        f = frames(job["ffmpeg"], it["path"], it["start"] + max(0.0, it["key"] - 2.0))
        if f is None:
            continue
        x = (f.astype(np.float32) / 255.0).transpose(0, 3, 1, 2)
        x = (x - MEAN) / STD
        e = sess.run(None, {name: x})[0]                           # (n, 512)
        e = e / (np.linalg.norm(e, axis=1, keepdims=True) + 1e-9)
        # the scoreboard or shop opening isn't action: those frames are left out, so they neither make a spike
        # nor count against the play (it's judged on the frames around them)
        game = ~overlays(e, prompts)
        res = {"model": MODEL_ID, "seen": round(float(game.mean()), 3)}
        if game.any():
            emb = e[game].mean(0) @ proj
            emb = emb / (np.linalg.norm(emb) + 1e-9)
            fg = f[game].astype(np.float32)
            g = fg.mean(3)                                             # grey frames
            bright = g.reshape(len(g), -1).mean(1)
            res.update({"emb": [round(float(v), 4) for v in emb], "color": round(float((fg.max(3) - fg.min(3)).mean() / 255.0), 4),
                        **screen_scores(e[game], prompts)})
            # motion only between neighbouring frames that both show the game
            pairs = [i for i in range(len(game) - 1) if game[i] and game[i + 1]]
            if pairs:
                gall = f.astype(np.float32).mean(3)
                motion = float(np.mean([np.abs(gall[i + 1] - gall[i]).mean() for i in pairs]) / 64.0)
                flash = float(max(0.0, bright.max() - np.median(bright)) / 64.0)
                res.update({"motion": round(min(1.0, motion), 4), "flash": round(min(1.0, flash), 4)})
        out[it["id"]] = res
    ws, commit = peak_mb()
    json.dump({"items": out, "peak_mb": ws, "peak_commit_mb": commit}, open(out_path, "w", encoding="utf-8"))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
