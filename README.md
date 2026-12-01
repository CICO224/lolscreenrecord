<p align="center">
  <img src="assets/icon.svg" width="96" height="96" alt="CLIPCO icon">
</p>

<h1 align="center">CLIPCO</h1>

<p align="center">
  <b>Your League of Legends highlights, captured automatically.</b><br>
  Records every game quietly in the background, finds the best moments for you, and lets you turn them into a highlight video in a couple of clicks.
</p>

<p align="center">
  <a href="https://github.com/CICO224/lolscreenrecord/releases/latest"><b>⬇ Download for Windows</b></a>
  &nbsp;·&nbsp;
  <a href="#features">Features</a>
  &nbsp;·&nbsp;
  <a href="#faq">FAQ</a>
  &nbsp;·&nbsp;
  <a href="#for-developers">Developers</a>
</p>

<p align="center">
  <a href="https://github.com/CICO224/lolscreenrecord/actions/workflows/ci.yml"><img src="https://github.com/CICO224/lolscreenrecord/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/CICO224/lolscreenrecord/releases/latest"><img src="https://img.shields.io/github/v/release/CICO224/lolscreenrecord?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4" alt="Windows 10/11">
</p>

<p align="center">
  <img src="docs/screenshots/matches.png" alt="Matches page with an op.gg-style scoreboard" width="860">
</p>

## Get started

1. **[Download CLIPCO-Setup.exe](https://github.com/CICO224/lolscreenrecord/releases/latest)** and run it.
   No admin rights needed. If Windows says *"Windows protected your PC"*, click **More info → Run anyway**
   (the installer isn't code-signed yet).
2. In League, set **Video → Window Mode** to **Borderless** or **Windowed**.
3. Play. CLIPCO waits in the tray, starts recording when your match loads, and stops when it ends.

That's it. After the game you'll get a notification with your result and best play. Prefer to
decide game by game? Set **Settings → After each game → Ask me** and CLIPCO asks whether to keep
each recording.

## Features

### 🎬 Full game + highlight editor
Every game is recorded in full and its moments are laid out as blocks on a timeline: multikills,
shutdowns, solo kills, low-HP outplays, whole teamfights (with aces), objective steals, close
escapes, the winning push, and your assists and deaths too. Filter to **only kills**, **only
deaths**, **only teamfights**…, tick the moments you want, drag their edges to trim, zoom in, and
export one highlight video with an optional title card. The best moments come pre-picked.
**Pick nothing and you still have the full game.** Open the editor any time from the sidebar;
your recent games are right there.

<img src="docs/screenshots/editor.png" alt="Highlight editor" width="860">

### 📊 Matches, like op.gg
A row for every game with the mode, result, duration, your champion, spells, runes, items, KDA,
kill participation and CS, plus all ten players. Expand it for the full scoreboard with MVP/ACE
badges and team objectives. **Click any player's name to open their op.gg profile.**

### ⚡ Smart highlights
Moments are scored, so **Best only**, **Balanced** or **Everything** decides what's worth keeping.
Press <kbd>Alt</kbd>+<kbd>F10</kbd> in game to mark a moment yourself (a soft chime confirms it).

<img src="docs/screenshots/now.png" alt="Now page" width="860">

### ✂️ Edit and share
Trim clips, **copy** one and paste it straight into Discord, make a **Discord-ready** copy that fits
under 10 MB, frame a **vertical 9:16** video for TikTok/Shorts, or **upload and copy a link**.
Right-click any clip for everything else.

<img src="docs/screenshots/clips.png" alt="Clips library" width="860">

### 🎨 Feels at home
Light and dark mode, eight accent colors, and your choice of **macOS-style** or **Windows-style**
window buttons. CLIPCO lives in the tray, starts with Windows if you want it to, and updates itself.

<img src="docs/screenshots/settings.png" alt="Settings" width="860">

### 🪶 Light on your PC
- Records with your **graphics card** (AMD, NVIDIA or Intel), using about 1% CPU while in game.
- About **25 MB of memory** in the tray; nothing is recorded outside matches.
- Captures **only the League window** and **only League's sound**, so Discord, music and other
  apps stay out of your clips.

## FAQ

<details>
<summary><b>Is it safe to use with Riot Vanguard?</b></summary>

CLIPCO only uses Riot's official **Live Client Data API** (the local game data that tools like
overlays use) and standard Windows screen and audio capture, the same way OBS works. It doesn't
read game memory, inject anything or modify game files. That said, CLIPCO isn't affiliated with
or endorsed by Riot Games.
</details>

<details>
<summary><b>My recording is black.</b></summary>

League is probably in **Fullscreen**. Switch to **Borderless** (recommended) or **Windowed** in
League's video settings.
</details>

<details>
<summary><b>How much disk space does it use?</b></summary>

A full game takes about 2 GB per 30 minutes on *Standard* quality, and about twice that on *High*.
Set a **storage limit** (any size you like, or no limit) and **auto-delete** in Settings → Storage;
favorites are never deleted.
Prefer tiny files? Choose **Clips only** mode, which only keeps short clips of your highlights.
</details>

<details>
<summary><b>Where are my videos?</b></summary>

`Videos\CLIPCO` by default. Change it in Settings → Storage → Save location; CLIPCO can move your
existing clips for you.
</details>

<details>
<summary><b>Does it send my data anywhere?</b></summary>

No. Your videos stay on your PC. CLIPCO only goes online to download champion/item icons from
Riot's Data Dragon, to check GitHub for updates, and to upload a clip **when you ask it to**
(it asks first).
</details>

<details>
<summary><b>Why does Windows warn me when installing?</b></summary>

The installer isn't code-signed yet, which costs money every year. You can check the file against
the SHA-256 shown on the release page, or build it yourself (see below).
</details>

## For developers

CLIPCO is Python with no third-party runtime packages for the recorder itself; the app window uses
[pywebview](https://github.com/r0x0r/pywebview) (WebView2). Requires Windows 10 2004+ and Python 3.12+.

```powershell
python -m lolrec                 # run from source (opens the window; falls back to Edge without pywebview)
python -m lolrec events          # just print the live kill feed
python -m unittest discover tests
python tools/check_ui.py         # the UI's script parses
```

**Build the installer**

```powershell
python -m venv .venv-build; .venv-build\Scripts\pip install pyinstaller pywebview
winget install JRSoftware.InnoSetup
python tools/build.py --ffmpeg-dir <folder with ffmpeg.exe>   # e.g. a Gyan "essentials" build
```

**Release.** Bump `__version__` in `lolrec/__init__.py`, commit, then push a tag:
`git tag v1.6.0 && git push origin main v1.6.0`. The *Release* workflow tests, builds the installer
on Windows and publishes it; installed copies offer the update within six hours and verify its
SHA-256 before installing.

**Code signing.** With a code-signing certificate, set `CLIPCO_SIGN_PFX` and `CLIPCO_SIGN_PASSWORD`
and `tools/build.py` signs the app, installer and uninstaller.

<details>
<summary><b>How it works</b></summary>

| Piece | File |
| --- | --- |
| Live Client Data API: events, scoreboard, HP, game clock | `lolrec/api.py` |
| Capture: Windows Graphics Capture of the League window → AMF / NVENC / QSV (x264 fallback) | `lolrec/ffmpeg.py` |
| League-only audio via WASAPI process loopback (pure ctypes) | `lolrec/audio.py` |
| 2-second MPEG-TS segments; full games and clips are joined without re-encoding | `lolrec/replay.py` |
| Highlight scoring and grouping moments | `lolrec/highlights.py` |
| Engine: game lifecycle, moments, matches, storage, updates | `lolrec/engine.py` |
| Editor exports, trims, Discord/vertical copies, title cards | `lolrec/edit.py` |
| Localhost API (127.0.0.1 only) and the UI | `lolrec/server.py`, `lolrec/ui/` |
| App window, tray, hotkey, notifications | `lolrec/window.py`, `lolrec/tray.py`, `lolrec/hotkey.py` |
| Icons (Data Dragon), op.gg links, share links, updater | `lolrec/ddragon.py`, `lolrec/riot.py`, `lolrec/share.py`, `lolrec/updater.py` |

Screenshots in this README come from `tools/make_demo.py`: synthetic videos and made-up players.
</details>

<details>
<summary><b>Security</b></summary>

The window talks to a small API on `127.0.0.1` only. It refuses requests from other websites
(`Sec-Fetch-Site`), DNS-rebinding hosts and oversized bodies; every action needs a custom header that
browsers won't send cross-site; file access is limited to your clips folder; profile links are built
server-side for op.gg only. Updates are only downloaded from GitHub over HTTPS and must match the
release's published SHA-256. See `tests/test_security.py`. Found a problem? Please open an issue.
</details>

## License

CLIPCO is [MIT-licensed](LICENSE). The installer bundles FFmpeg (GPL v3) and other components under
their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

CLIPCO isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone
officially involved in producing or managing Riot Games properties. League of Legends and Riot Games
are trademarks or registered trademarks of Riot Games, Inc.
