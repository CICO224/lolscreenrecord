<p align="center">
  <img src="assets/icon.svg" width="96" height="96" alt="Cicora icon">
</p>

<h1 align="center">Cicora</h1>

<p align="center">
  <b>Your League of Legends highlights, captured automatically.</b><br>
  Records every game quietly in the background, finds the best moments for you, and lets you turn them into a highlight video in a couple of clicks.<br>
  <sub>Formerly CLIPCO.</sub>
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

1. **[Download Cicora-Setup.exe](https://github.com/CICO224/lolscreenrecord/releases/latest)** and run it.
   No admin rights needed. If Windows says *"Windows protected your PC"*, click **More info → Run anyway**
   (the installer isn't code-signed yet).
2. In League, set **Video → Window Mode** to **Borderless** or **Windowed**.
3. Play. Cicora waits in the tray, starts recording when your match loads, and stops when it ends.

That's it. After the game you'll get a notification with your result and best play. Prefer to
decide game by game? Set **Settings → After each game → Ask me** and Cicora asks whether to keep
each recording.

## Features

**Three modes, use any mix** (Settings → Recording):
- **Full game** records the whole match, with markers for its key moments and for every clip you save, ready for the editor.
- **Clips** saves your highlights as clips, plus a clip whenever you press the shortcut or say "clip that".
- **Smart clipper** makes a **highlight video for you after each game**: your best plays and the clips you saved,
  with the title card and your default music. All three are on by default.

The Smart clipper's videos get **tighter cuts** (each play trimmed to the action using the game's sound), a
**length target** (about 30 s, 1 min or 2 min, keeping your best plays), and are **cut to the beat** (plays end
on the song's drops). It **learns what you like** from your favorites, exports and deletes, and every Monday
it makes a **Best of the week** montage of your top plays. All of it runs on your PC.
Two optional AI features, both on your PC: a **personal keep model** (trained in milliseconds on the plays you
rate, once there are 20) and a **vision model** (MobileNetV2, ~120 MB while it runs after a game, never during
one) that sees how much is happening on screen. Turn the vision model off on a weaker PC.

**Clips** and the **Smart clipper** each have their own settings: how picky to be, and which plays count. For
example, Clips can save **only kills** while the Smart clipper's video also has teamfights and objectives.
Clips you save yourself always count.

**🎙️ Voice clipping (beta):** say **"clip that"** or **"ClipCo, clip that"** in game and it saves a
clip, like the shortcut. Speech is recognized on your PC by [Vosk](https://alphacephei.com/vosk),
which only knows a few phrases, so other talk (and sound-alikes like "flip that") is ignored. It
only listens to your microphone and only during games. Turn it on in Settings → Shortcut & voice; the
recognizer (about 70 MB) downloads the first time.

### 🎬 Full game + highlight editor
Every game is recorded in full and its moments are laid out as blocks on a timeline: multikills,
shutdowns, solo kills, low-HP outplays, whole teamfights you were part of (with aces), objective steals, close
escapes, the winning push, your assists, and every death as its own moment. Filter to **only kills**,
**only deaths**, **only teamfights**…, tick the moments you want, and export one highlight video.
The best moments come pre-picked. **Pick nothing and you still have the full game.**
The Editor opens on your games grouped by day, as big cards with your champion, result, mode and KDA.

- **Edit precisely:** drag a moment's edges or type its start, end or length; step frame by frame,
  slow down to 0.25×, loop, split, duplicate, rename, re-categorize, and undo anything
  (<kbd>Ctrl</kbd>+<kbd>Z</kbd>). Keyboard shortcuts for all of it (change any of them in
  Settings → Editor shortcuts), and a fullscreen mode.
- **One video or one each:** with several moments picked, export them as one video or as **one
  video per moment**. One by one, the editor takes you through each moment so you can set its
  music and format; or tick *Use the same format for all* and they all export in one go.
- **Edit any clip:** right-click a clip in Clips → *Edit in Editor*.
- **Compact exports:** finished videos are encoded for quality per megabyte, about a third of the
  recording's size with no visible difference. (While a game is running, exports use the graphics
  card instead, so they never cost you frames.)
- **Title card** with your champion's splash art in the **skin you played** (or pick another), the
  **game mode**, result, KDA and date, and, if you want, your **rank** (*Show rank*, ranked games only).
  Pick the default song, music and game volume, and whether your rank shows, in Settings → Editor.

<img src="docs/screenshots/editor.png" alt="Highlight editor" width="860">

### 🎵 Music, synced live
A second, collapsible **Preview** player plays your highlight video exactly as it will export, with
the music underneath, so you hear every change as you make it.

- Four built-in tracks, or **add your own songs**.
- **⚡ Drop on best play** finds the song's drop from its waveform and lines it up with your best
  moment (beta). **♪ Beat sync** (beta) cuts your moments on the song's drops, trimming or lengthening them a little. Click again to try the next drop, or drag the song yourself: left plays a later part of it, right brings it in later, and its ⚡ drops snap onto your plays. The "whole song" strip under it picks which part plays.
- **Lower music on big plays**: the music dips when the game gets loud (kills, ults, fights).
- Music and game volume sliders change what you hear **while it plays**. Exports are
  loudness-normalized so they sound right everywhere.
- **Landscape 16:9 or vertical 9:16** for TikTok, Shorts and Reels, with the crop shown in the
  preview (drag it to keep the action in frame).

<img src="docs/screenshots/preview.png" alt="Preview with music sync" width="860">

### 📊 Matches, like op.gg
A row for every game with the queue (Ranked Solo/Duo, Flex, Normal, ARAM, Arena…), result,
duration, your champion, spells, runes, items, KDA, kill participation and CS, plus all ten players.
**Filter** by queue, champion, or wins and losses, with a summary of your win rate, average KDA and
most-played champions. Click a match for the full scoreboard with MVP/ACE badges and team
objectives. **Click any player's name to open their op.gg profile.**

### ⚡ Smart highlights
Moments are scored, so **Best only**, **Balanced** or **Everything** decides what's worth keeping.
Press <kbd>Alt</kbd>+<kbd>F10</kbd> in game to mark a moment yourself (a soft chime confirms it).

<img src="docs/screenshots/now.png" alt="Now page" width="860">

### ✂️ Edit and share
Everything is sorted by what Cicora made: **Highlight videos**, **Smart clips**, **My clips**, **Full games** and
**Reels**, grouped by day (Today, Yesterday, Monday…), with a filter for the kind of play. Trim clips, **copy** one and paste it straight into Discord, make a **Discord-ready** copy that fits
under 10 MB, frame a **vertical 9:16** video for TikTok/Shorts, or **upload and copy a link**.
Sort clips into **folders** (drag them in), rename them right on the card, and right-click any clip
for everything else.

<img src="docs/screenshots/clips.png" alt="Clips library" width="860">

### 🎨 Feels at home
Light and dark mode, eight accent colors or **any hex color** (the logo follows it), and your choice of **macOS-style** or **Windows-style**
window buttons. Every slider moves smoothly when you drag it and in 5% steps with the arrow keys. A **Compact** layout fits more on screen.
Cicora lives in the tray, starts with Windows if you want it to, and updates itself. Pick **Stable** (tested releases) or **Beta** (new features first) under Settings › About.

Settings stay simple: each section shows the essentials, with **More options** for the rest, presets like *Short & punchy* with **Custom** for full control, a dot on anything you changed and **Reset to recommended**. Press **Ctrl+K** to jump anywhere or do anything by typing.

<img src="docs/screenshots/settings.png" alt="Settings" width="860">

### 🪶 Light on your PC
- Records with your **graphics card** (AMD, NVIDIA or Intel), using about 1% CPU while in game.
- About **25 MB of memory** in the tray; nothing is recorded outside matches.
- Optional: **close the window when a game starts** (recording carries on in the tray), or turn off the
  window's graphics acceleration to save about 170 MB while it's open.
- Captures **only the League window** and **only League's sound**, so Discord, music and other
  apps stay out of your clips.

## FAQ

<details>
<summary><b>Can I get banned for using it? Is it safe with Riot Vanguard?</b></summary>

Cicora is built to stay well away from anything an anti-cheat looks for. It works like OBS or a
replay app:

- **Video:** standard Windows screen capture (Windows Graphics Capture of the League window).
- **Sound:** Windows' per-app audio capture, so only League's sound is recorded.
- **Game events:** Riot's **Live Client Data API**, the read-only data the game itself serves on your
  PC while you play (kills, scoreboard, game clock).
- **Queue, rank and match history:** read-only requests to the **League client's local API**, the
  same local API that many popular League companion apps use.

It never reads or writes game memory, injects code, changes game files, presses keys or clicks for
you, or draws anything over the game, and it shows you nothing during a match that the game doesn't.
Riot's October 2026 change that blocks unknown apps from reading game memory doesn't touch Cicora,
because it doesn't read game memory at all.

No third-party app can promise you can never be banned. Only Riot decides that. But Cicora doesn't do
any of the things Riot's anti-cheat and third-party rules target. Cicora isn't affiliated with or
endorsed by Riot Games.
</details>

<details>
<summary><b>My recording is black.</b></summary>

League is probably in **Fullscreen**. Switch to **Borderless** (recommended) or **Windowed** in
League's video settings.
</details>

<details>
<summary><b>How much disk space does it use?</b></summary>

A full game takes about 2 GB per 30 minutes on *Standard* quality, and about twice that on *High*.
Set a **storage limit** (any size you like, or no limit) in Settings → Storage, and choose what
happens when it's full: by default Cicora deletes nothing and, after the game, **asks you what to
delete** (it suggests the oldest, biggest or clips-only videos that would bring you back under the
limit). Or let it delete automatically: **oldest first**, **biggest first**, or **clips only**.
Favorites are never deleted.
Prefer tiny files? Turn off **Full game** in Settings → Recording; Cicora then only keeps short clips.
</details>

<details>
<summary><b>Where are my videos?</b></summary>

`Videos\Cicora` by default. Change it in Settings → Storage → Save location; Cicora can move your
existing clips for you.
</details>

<details>
<summary><b>Does it send my data anywhere?</b></summary>

No. Your videos stay on your PC. Cicora only goes online to download champion/item icons and splash
art from Riot's Data Dragon, to check GitHub for updates, and to upload a clip **when you ask it to**
(it asks first). What it reads from the League client (queue, rank, recent matches) stays on your PC.
</details>

<details>
<summary><b>Why does Windows warn me when installing?</b></summary>

The installer isn't code-signed yet, which costs money every year. You can check the file against
the SHA-256 shown on the release page, or build it yourself (see below).
</details>

## For developers

Cicora is Python with no third-party runtime packages for the recorder itself; the app window uses
[pywebview](https://github.com/r0x0r/pywebview) (WebView2). Requires Windows 10 2004+ and Python 3.12+.

```powershell
python -m lolrec                 # run from source (opens the window; falls back to Edge without pywebview)
python -m lolrec events          # just print the live kill feed
python -m unittest discover tests
python tools/check_ui.py         # every UI script parses and index.html loads them all
```

**Build the installer**

```powershell
python -m venv .venv-build; .venv-build\Scripts\pip install pyinstaller pywebview
winget install JRSoftware.InnoSetup
python tools/build.py --ffmpeg-dir <folder with ffmpeg.exe>   # e.g. a Gyan "essentials" build
```

**Release.** Bump `__version__` in `lolrec/__init__.py`, commit, then push a tag:
`git tag v1.15.0 && git push origin main v1.15.0`. The *Release* workflow tests, builds the installer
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
| League client (read-only): queue, rank, match history | `lolrec/lcu.py` |
| Engine: game lifecycle, moments, matches, storage, updates | `lolrec/engine.py` |
| Editor exports, trims, Discord/vertical copies, title cards, music mix and ducking | `lolrec/edit.py` |
| Built-in music tracks (`tools/make_music.py` makes the synthesized ones) | `lolrec/music/` |
| Localhost API (127.0.0.1 only) | `lolrec/server.py` |
| The UI: markup in `index.html`, one stylesheet and one script per page (see below) | `lolrec/ui/` |
| App window, tray, hotkey, notifications | `lolrec/window.py`, `lolrec/tray.py`, `lolrec/hotkey.py` |
| Icons (Data Dragon), op.gg links, share links, updater | `lolrec/ddragon.py`, `lolrec/riot.py`, `lolrec/share.py`, `lolrec/updater.py` |

**The UI** (`lolrec/ui/`) is plain HTML, CSS and JavaScript with no build step. The files share one
global scope and load in order, with `start.js` last, so start-up code only runs once everything exists:

| Page | Styles | Script |
| --- | --- | --- |
| Shared: helpers, navigation, toasts, dialogs, the Now page | `base.css` | `core.js` |
| App window title bar and resize edges | (in `base.css`) | `window.js` |
| Matches | `matches.css` | `matches.js` |
| Clips, the clip viewer, the right-click menu | `clips.css` | `clips.js` |
| Editor: timeline, moments, playback | `editor.css` | `editor.js` |
| Editor: music, Preview window, title card options, export | (in `editor.css`) | `preview.js` |
| Settings | `settings.css` | `settings.js` |

To add a page or feature, put its code in the matching file, or add a new `.js`/`.css` and list it in
`index.html` (before `start.js`). `tools/check_ui.py` fails CI if a file isn't loaded or doesn't parse.

Screenshots in this README come from `tools/make_demo.py`: synthetic videos and made-up players.
</details>

<details>
<summary><b>Security</b></summary>

The window talks to a small API on `127.0.0.1` only. It refuses requests from other websites
(`Sec-Fetch-Site`), DNS-rebinding and look-alike hosts and oversized bodies; every action needs a
custom header that browsers won't send cross-site; file access is limited to your clips and music
folders (names like `..` are refused); numbers from the page are range-checked before they reach
FFmpeg; a malformed request gets an error instead of breaking the server; profile links are built
server-side for op.gg only. The League client's password never leaves Cicora. Updates are only downloaded from GitHub over HTTPS and must match the
release's published SHA-256. See `tests/test_security.py`. Found a problem? Please open an issue.
</details>

## License

Cicora is [MIT-licensed](LICENSE). The installer bundles FFmpeg (GPL v3) and other components under
their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Cicora isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone
officially involved in producing or managing Riot Games properties. League of Legends and Riot Games
are trademarks or registered trademarks of Riot Games, Inc.
