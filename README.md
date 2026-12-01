<img src="assets/icon.svg" width="64" height="64" alt="">

# CLIPCO

Automatically records your League of Legends highlights. It runs quietly in the tray
and only captures while a match is live: just the League window and League's own sound.

- **Full game + editor.** Every game is recorded in full and the key moments are marked on its
  timeline: multikills, shutdowns, solo kills, low-HP outplays, whole teamfights (with aces),
  objective steals, close escapes and the winning push. Open the editor, pick the moments you want,
  nudge their start/end, and export one highlight video (with an optional title card). Pick
  nothing and you simply keep the full game. Prefer small files? Switch to **Clips only** mode.
- **Matches like op.gg.** A row per game with mode, result, duration, your champion, spells, runes,
  items, KDA, kill participation and CS, plus all 10 players. Expand it for the full scoreboard
  with MVP/ACE and team objectives. Click any player's name to open their op.gg profile.
- **Instant replay.** Press <kbd>Alt+F10</kbd> in game to save the last 30 seconds. A chime confirms it.
- **Edit & share.** Trim clips, copy them to paste into Discord, make a Discord-ready (<10 MB) copy,
  frame a vertical 9:16 video for TikTok/Shorts, or upload and copy a link.
- **Library.** Search, favorites, dates (match played, clipped, and the in-game time), a storage
  overview with one-click cleanup, and auto-delete of old clips (favorites are always kept).
- **Light on resources.** Captures on the GPU with hardware encoding: about 1% CPU while recording,
  about 20 MB RAM when idle.

## Install

Download `CLIPCO-Setup-<version>.exe` from [Releases](https://github.com/CICO224/lolscreenrecord/releases) and run it. It installs per user (no admin needed), adds Start Menu and
desktop shortcuts, and can start CLIPCO at sign-in. Use **Borderless** or **Windowed** mode in
League; exclusive fullscreen can't be captured.

## Build

```powershell
python -m venv .venv-build; .venv-build\Scripts\pip install pyinstaller
winget install JRSoftware.InnoSetup
python tools/build.py --ffmpeg-dir <folder with ffmpeg.exe>   # e.g. a Gyan "essentials" build
```

The version comes from `lolrec/__init__.py`.

**Releasing.** Bump `__version__` in `lolrec/__init__.py`, commit, then push a tag:
`git tag v1.5.0 && git push origin v1.5.0`. The *Release* workflow tests, builds the installer on
Windows and publishes it to GitHub Releases. Installed copies check `UPDATE_REPO` every 6 hours,
show "Update now", verify the download's SHA-256 against the release, install silently and restart.

**CI.** Every push runs the unit and security tests, a UI script check and an installer-script
compile (`.github/workflows/ci.yml`).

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

## Security

CLIPCO's window talks to a small API on `127.0.0.1` only. It refuses requests from other
websites (`Sec-Fetch-Site`), DNS-rebinding hosts and oversized bodies; every action needs a custom
header that browsers won't send cross-site; file access is limited to your clips folder. Updates
are only downloaded from GitHub over HTTPS and checked against the published SHA-256. Uploading a
clip (catbox.moe) only happens after you confirm. See `tests/test_security.py`.

## License

MIT (see `LICENSE`). The installer bundles FFmpeg (GPL v3) and other components under their own
licenses (see `THIRD_PARTY_NOTICES.md`). CLIPCO isn't endorsed by Riot Games.
