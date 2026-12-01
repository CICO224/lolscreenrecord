<img src="assets/icon.svg" width="64" height="64" alt="">

# CLIPCO

Automatically records your League of Legends highlights. It runs quietly in the tray
and only captures while a match is live: just the League window and League's own sound.

- **Smart highlights.** Every moment is scored and only the exciting ones are kept:
  multikills, shutdowns, solo kills, low-HP outplays, whole teamfights (with aces), objective
  steals, close escapes and the winning push. Clips get names like "Double kill · Teamfight won 3–1".
  Pick **Best only**, **Balanced** or **Everything**.
- **Highlight reels.** After each game the best plays are stitched together automatically. On the
  Matches page, **Make highlight reel…** lets you pick the plays and their order and add a title card.
- **Matches.** Every game gets a card with the result, champion, items, KDA, CS/min, level, vision,
  a KDA trend chart, and all its clips.
- **Instant replay.** Press <kbd>Alt+F10</kbd> in game to save the last 30 seconds. A chime confirms it.
- **Edit & share.** Trim clips, copy them to paste into Discord, make a Discord-ready (<10 MB) copy,
  frame a vertical 9:16 video for TikTok/Shorts, or upload and copy a link.
- **Library.** Search, favorites, dates (match played, clipped, and the in-game time), a storage
  overview with one-click cleanup, and auto-delete of old clips (favorites are always kept).
- **Light on resources.** Captures on the GPU with hardware encoding: about 1% CPU while recording,
  about 20 MB RAM when idle.

## Install

Run `CLIPCO-Setup-<version>.exe`. It installs per user (no admin needed), adds Start Menu and
desktop shortcuts, and can start CLIPCO at sign-in. Use **Borderless** or **Windowed** mode in
League; exclusive fullscreen can't be captured.

## Build

```powershell
python -m venv .venv-build; .venv-build\Scripts\pip install pyinstaller
winget install JRSoftware.InnoSetup
python tools/build.py --ffmpeg-dir <folder with ffmpeg.exe>   # e.g. a Gyan "essentials" build
```

The version comes from `lolrec/__init__.py`.

**Automatic updates.** Set `UPDATE_REPO = "owner/repo"` in `lolrec/__init__.py`, then publish each
build as a GitHub Release tagged `v<version>` with `CLIPCO-Setup-<version>.exe` attached. Installed
copies check every 6 hours, show "Update now", install silently and restart in the tray.

**Code signing.** Signing removes Windows' "unknown publisher" warning. You need a code-signing
certificate (bought from a certificate authority) and `signtool.exe` from the Windows SDK. Set
`CLIPCO_SIGN_PFX` (path to the .pfx) and `CLIPCO_SIGN_PASSWORD`, and `tools/build.py` signs the
app, the installer and the uninstaller.

## How it works

| Piece | File |
| --- | --- |
| Polls the game's Live Client Data API (`https://127.0.0.1:2999`) for events, stats and HP | `lolrec/api.py` |
| Capture: Windows Graphics Capture of the League window (or the screen) → AMF / NVENC / QSV, x264 fallback | `lolrec/ffmpeg.py` |
| League-only audio via WASAPI process loopback (pure ctypes), streamed to FFmpeg | `lolrec/audio.py` |
| Ring buffer of 2 s MPEG-TS segments; clips are cut with stream copy (instant, no re-encode) | `lolrec/replay.py` |
| Highlight scoring and grouping moments into clips | `lolrec/highlights.py` |
| Engine: game lifecycle, clips, reels, match stats, storage, updates | `lolrec/engine.py` |
| Trim, Discord/vertical exports, custom reels with title cards | `lolrec/edit.py` |
| Champion/item icons (Riot Data Dragon, cached) | `lolrec/ddragon.py` |
| Share links (catbox.moe), automatic updates (GitHub Releases) | `lolrec/share.py`, `lolrec/updater.py` |
| Tray icon and notifications, hotkey, Windows helpers | `lolrec/tray.py`, `lolrec/hotkey.py`, `lolrec/winutil.py` |
| Localhost API + UI (shown in a chromeless Edge app window) | `lolrec/server.py`, `lolrec/ui/` |

No third-party Python packages are needed at runtime.

For development: `python -m lolrec` opens the app, and `python -m lolrec events` just prints the
live kill feed.

Settings live in `%APPDATA%\CLIPCO`, logs in `%LOCALAPPDATA%\CLIPCO\app.log`, and videos in
`Videos\CLIPCO` by default.

Tests: `python -m unittest discover tests`
