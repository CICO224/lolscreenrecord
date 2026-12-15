"""Build a demo library (synthetic videos, made-up players) for README screenshots.

    python tools/make_demo.py <folder> --ffmpeg <ffmpeg.exe>

Nothing in it comes from a real game or a real desktop.
"""

import argparse
import json
import random
import subprocess
import time
from pathlib import Path


def make_thumbnail(ffmpeg: str, video: Path, thumb: Path, at: float) -> None:
    thumb.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-ss", f"{max(0, at):.2f}",
                    "-i", str(video), "-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "5", str(thumb)],
                   capture_output=True, timeout=30)


FONT = "C\\:/Windows/Fonts/segoeuib.ttf"
PALETTES = ["0x1d3557:0x457b9d:0xa8dadc", "0x2b2d42:0x8d99ae:0xef233c", "0x3a0ca3:0x4361ee:0x4cc9f0",
            "0x14213d:0xfca311:0xe5e5e5", "0x283618:0x606c38:0xdda15e", "0x22223b:0x9a8c98:0xf2e9e4"]


def video(ff: str, out: Path, seconds: int, palette: str, label: str) -> None:
    c = palette.split(":")
    vf = (f"gradients=s=1280x720:d={seconds}:speed=0.015:c0={c[0]}:c1={c[1]}:c2={c[2]}:n=3,"
          f"drawtext=fontfile='{FONT}':text='{label}':fontsize=34:fontcolor=white@0.75:x=(w-tw)/2:y=h-90,"
          f"drawtext=fontfile='{FONT}':text='%{{pts\\:hms}}':fontsize=22:fontcolor=white@0.5:x=40:y=40")
    subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", vf,
                    "-f", "lavfi", "-t", str(seconds), "-i", "anullsrc=r=48000:cl=stereo",
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "32", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-shortest", "-movflags", "+faststart", str(out)], check=True)


def player(name, champ, raw, team, pos, spells, keystone, sec, items, k, d, a, cs, w, lvl, me=False):
    return {"name": name, "tag": "DEMO", "champion": champ, "champion_id": raw, "team": team, "position": pos,
            "level": lvl, "bot": False, "k": k, "d": d, "a": a, "cs": cs, "wards": w,
            "items": (items + [None] * 7)[:6] + [3363 if pos != "UTILITY" else 3364],
            "spells": list(spells), "keystone": keystone, "secondary": sec, "me": me}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("folder")
    ap.add_argument("--ffmpeg", required=True)
    args = ap.parse_args()
    out = Path(args.folder)
    out.mkdir(parents=True, exist_ok=True)
    ff = args.ffmpeg
    now = time.time()
    random.seed(7)

    FL, IG, TP, SM, EX, HE = "SummonerFlash", "SummonerDot", "SummonerTeleport", "SummonerSmite", "SummonerExhaust", "SummonerHeal"
    board = [
        player("Nova", "Ahri", "Ahri", "ORDER", "MIDDLE", (FL, IG), 8112, 8200, [6655, 3020, 3157, 4645, 3089], 11, 2, 9, 214, 18, 16, True),
        player("Ironwall", "Garen", "Garen", "ORDER", "TOP", (FL, TP), 8010, 8400, [6631, 3047, 3053, 3742], 4, 3, 6, 231, 11, 16),
        player("Thicket", "Vi", "Vi", "ORDER", "JUNGLE", (FL, SM), 8010, 8100, [6692, 3111, 3071, 6333], 6, 4, 12, 168, 24, 15),
        player("Sparkshot", "Jinx", "Jinx", "ORDER", "BOTTOM", (FL, HE), 8008, 8000, [3031, 3006, 3094, 3036, 3046], 9, 3, 8, 262, 14, 15),
        player("Lumen", "Leona", "Leona", "ORDER", "UTILITY", (FL, EX), 8439, 8300, [3190, 3047, 3109, 3050], 1, 5, 21, 38, 61, 13),
        player("Glacier", "Malphite", "Malphite", "CHAOS", "TOP", (FL, TP), 8437, 8200, [3068, 3047, 3075, 3143], 2, 6, 5, 198, 10, 14),
        player("Shadowstep", "Lee Sin", "LeeSin", "CHAOS", "JUNGLE", (FL, SM), 8010, 8100, [6692, 3111, 3071], 5, 7, 6, 141, 19, 14),
        player("Echo", "Zed", "Zed", "CHAOS", "MIDDLE", (FL, IG), 8112, 8000, [6692, 3158, 6694, 3814], 7, 8, 3, 189, 9, 15),
        player("Quiver", "Kai'Sa", "Kaisa", "CHAOS", "BOTTOM", (FL, HE), 8008, 8100, [6672, 3006, 3124, 3115], 4, 6, 7, 233, 12, 14),
        player("Anchor", "Thresh", "Thresh", "CHAOS", "UTILITY", (FL, EX), 8439, 8300, [3190, 3117, 3109], 0, 4, 12, 31, 57, 12),
    ]
    games, index = {}, {}

    # match 1: Full game + editor, with key moments
    g1 = "20261202-201500"
    started1 = now - 2.2 * 3600
    full = out / "2026-12-02 20.15 Game - Ahri.mp4"
    video(ff, full, 150, PALETTES[2], "CLIPCO demo footage")
    t0 = started1 + 30
    moments = [
        (14, 30, "Solo kill on Zed", "kill", 4, 302), (40, 62, "Double kill · Teamfight won 3–1", "kill", 18, 845),
        (70, 82, "Close escape", "escape", 3, 1012), (90, 108, "Dragon steal", "objective", 10, 1290),
        (118, 140, "Ace · Teamfight won 4–0", "fight", 21, 1620),
    ]
    games[g1] = {"started": started1, "champion": "Ahri", "champion_id": "Ahri", "player": "Nova", "mode": "CLASSIC",
                 "region": "euw", "result": "win", "game_seconds": 1745, "kills": 11, "deaths": 2, "assists": 9,
                 "cs": 214, "wards": 18, "level": 16, "items": [{"id": i, "name": str(i)} for i in board[0]["items"] if i],
                 "video": full.name, "video_t0": t0,
                 "board": {"players": board, "teams": {"ORDER": {"kills": 31, "towers": 9, "inhibitors": 2, "dragons": 3, "barons": 1, "heralds": 1, "grubs": 4},
                                                        "CHAOS": {"kills": 18, "towers": 3, "inhibitors": 0, "dragons": 1, "barons": 0, "heralds": 0, "grubs": 2}}},
                 "timeline": [{"t": 60 * m, "k": min(11, m // 3), "d": min(2, m // 12), "a": min(9, m // 4), "cs": m * 7} for m in range(1, 30)],
                 "moments": [{"id": f"m{i}", "start": t0 + a, "end": t0 + b, "key": t0 + b - 4, "title": t, "kind": k,
                              "score": sc, "tags": [], "game_time": gt, "picked": i in (1, 3, 4)}
                             for i, (a, b, t, k, sc, gt) in enumerate(moments)]}
    index[full.name] = {"created": started1 + 1800, "title": "Full game", "kind": "game", "champion": "Ahri",
                        "duration": 150, "game": g1}

    # matches 2 and 3: older, with clips
    for n, (champ, raw, res, kda, cs, mins, pal, gk, hours) in enumerate([
            ("Jinx", "Jinx", "lose", (6, 7, 9), 241, 31, 1, "20261201-213000", 22),
            ("Lee Sin", "LeeSin", "win", (8, 4, 14), 163, 26, 4, "20261130-190500", 49)]):
        started = now - hours * 3600
        b2 = [dict(p, me=False) for p in board]
        mine = 3 if champ == "Jinx" else 6
        b2[mine] = dict(b2[mine], me=True, name="Nova", k=kda[0], d=kda[1], a=kda[2])
        if champ == "Lee Sin":
            for p in b2:
                p["team"] = "ORDER" if p["team"] == "CHAOS" else "CHAOS"
        games[gk] = {"started": started, "champion": champ, "champion_id": raw, "player": "Nova", "mode": "CLASSIC",
                     "region": "euw", "result": res, "game_seconds": mins * 60, "kills": kda[0], "deaths": kda[1],
                     "assists": kda[2], "cs": cs, "level": 15, "items": [],
                     "board": {"players": b2, "teams": {"ORDER": {"kills": 22, "towers": 4, "dragons": 2, "barons": 0},
                                                         "CHAOS": {"kills": 27, "towers": 8, "dragons": 3, "barons": 1}}}}
        for j, (title, kind, score) in enumerate([("Triple kill · Teamfight won 3–2", "kill", 19), ("Baron secured", "objective", 6)]):
            day = time.strftime("%Y-%m-%d", time.localtime(started))
            f = out / f"{day} {20 + j}.{10 + n}.00 {title.split(' ·')[0]} - {champ}.mp4"
            video(ff, f, 12, PALETTES[(pal + j) % len(PALETTES)], title)
            index[f.name] = {"created": started + 600 * (j + 1), "title": title, "kind": kind, "champion": champ,
                             "duration": 12, "score": score, "game": gk, "game_time": 900 + 300 * j}

    # an exported highlight video
    hl = out / "2026-12-02 22.40.00 Highlights - Ahri.mp4"
    video(ff, hl, 40, PALETTES[5], "Highlights")
    index[hl.name] = {"created": now - 1800, "title": "Highlights (3 moments)", "kind": "reel", "champion": "Ahri",
                      "duration": 40, "game": g1, "fav": True}

    index["_games"] = games
    (out / ".library.json").write_text(json.dumps(index, indent=1), encoding="utf-8")
    for name in index:
        if name.endswith(".mp4"):
            make_thumbnail(ff, out / name, out / ".thumbs" / f"{Path(name).stem}.jpg", 4)
    print(f"demo library: {len(index) - 1} videos, {len(games)} matches in {out}")


if __name__ == "__main__":
    main()
