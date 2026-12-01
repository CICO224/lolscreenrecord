<img src="assets/icon.svg" width="64" height="64" alt="">

# LoL Recorder

Automatically records your League of Legends highlights: kills, multikills, deaths
and instant replays. It can also record full games. Runs quietly in the background
and only captures while a match is live.

- **Smart highlights.** Every moment is scored and only the exciting ones are kept:
  multikills, shutdowns, solo kills, low-HP outplays, whole teamfights (with aces), objective
  steals, close escapes and the winning push. Clips get names like "Double kill · Teamfight won 3–1".
  Pick **Best only**, **Balanced** or **Everything**.
- **Highlight reel.** After each game, the best plays are stitched into one video.
- **Instant replay.** Press <kbd>Alt+F10</kbd> in game to save the last 30 seconds.
- **Full games.** Optionally record the whole match. It shares the same encoder, so it costs no extra CPU.
- **Library.** Browse, play, rename and delete clips in a macOS-style window.
- **Light on resources.** Captures on the GPU with hardware encoding: about 1% CPU while recording,
  about 20 MB RAM when idle, and nothing is captured outside games.

## Install

1. Python 3.10+ and FFmpeg: `winget install Gyan.FFmpeg`
2. `python tools/install.py` creates **LoL Recorder** shortcuts in the Start Menu and on the Desktop.
3. Open the app and play. Use **Borderless** or **Windowed** mode in League,
   because exclusive fullscreen can't be captured.

Turn on **Settings → Open at login** to have it start hidden with Windows.
Closing the window keeps recording; use **Settings → Quit** to stop it.

## How it works

| Piece | File |
| --- | --- |
| Polls the game's Live Client Data API (`https://127.0.0.1:2999`) for kill events | `lolrec/api.py` |
| FFmpeg capture: `ddagrab` (or AMD `vsrc_amf`) → AMF / NVENC / QSV, x264 fallback | `lolrec/ffmpeg.py` |
| Game audio via WASAPI loopback (pure ctypes), streamed to FFmpeg | `lolrec/audio.py` |
| Ring buffer of 2 s MPEG-TS segments; clips are cut with stream copy (instant, no re-encode) | `lolrec/replay.py` |
| Highlight scoring (events + your HP) and grouping moments into clips | `lolrec/highlights.py` |
| Engine: game lifecycle, saving clips, highlight reels, storage limit | `lolrec/engine.py` |
| Global hotkey (`RegisterHotKey`) | `lolrec/hotkey.py` |
| Localhost API + UI (shown in a chromeless Edge app window) | `lolrec/server.py`, `lolrec/ui/` |

No third-party Python packages are needed.

Command line:

```powershell
python -m lolrec               # open the app
python -m lolrec --background  # start hidden
python -m lolrec events        # just print the live kill feed
```

Settings live in `%APPDATA%\LoL Recorder`, logs in `%LOCALAPPDATA%\LoL Recorder\app.log`,
and videos in `Videos\LoL Recorder` by default.

Tests: `python -m unittest discover tests`
