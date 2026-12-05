<p align="center">
  <img src="assets/icon.svg" width="96" height="96" alt="CLIPCO icon">
</p>

<h1 align="center">CLIPCO</h1>

<p align="center">
  <b>Your League of Legends highlights, captured automatically.</b><br>
  CLIPCO records your games in the background, finds your best plays and turns them into a highlight video for you.
</p>

<p align="center">
  <a href="https://github.com/CICO224/lolscreenrecord/releases/latest"><b>⬇ Download for Windows</b></a>
  &nbsp;·&nbsp; <a href="#features">Features</a>
  &nbsp;·&nbsp; <a href="#how-it-compares">Compare</a>
  &nbsp;·&nbsp; <a href="#faq">FAQ</a>
  &nbsp;·&nbsp; <a href="#for-developers">Developers</a>
  &nbsp;·&nbsp; <a href="https://trakteer.id/richson_limec">♥ Support</a>
</p>

<p align="center">
  <a href="https://github.com/CICO224/lolscreenrecord/actions/workflows/ci.yml"><img src="https://github.com/CICO224/lolscreenrecord/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/CICO224/lolscreenrecord/releases/latest"><img src="https://img.shields.io/github/v/release/CICO224/lolscreenrecord?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-orange" alt="Built with Rust and Tauri">
</p>

<p align="center">
  <img src="docs/screenshots/clips.png" alt="CLIPCO's library: every game in its own folder, by day" width="860">
</p>

## Get started

1. **[Download CLIPCO-Setup.exe](https://github.com/CICO224/lolscreenrecord/releases/latest)** and run it. No admin rights needed.
2. In League, set **Video → Window Mode** to **Borderless** or **Windowed**.
3. Play. CLIPCO waits in the tray, records when your match loads, and tells you your best play when it ends.

## Features

- **Records automatically.** Starts when a match loads and stops when it ends. Choose which game modes count
  (Ranked, Normals, ARAM, Arena…).
- **Finds your plays.** Multikills, shutdowns, outplays, teamfights, steals and escapes, read from the game's own
  events. Save anything else with <kbd>Alt</kbd>+<kbd>F10</kbd> or by saying **"clip that"**.
- **Makes the video for you.** After each game, the **Smart clipper** cuts your best plays into a highlight video
  with a title card and music, cut to the beat. It learns which plays you like.
- **Highlight editor.** Every game on a timeline with its key moments. Pick moments, trim them, add music, and
  export as landscape or vertical (TikTok, Shorts, Reels).
- **Review mode.** Watch a full game back with every kill, death, objective and teamfight marked, and jump straight to it.
- **Library.** Clips sorted into a folder per game, then by year, month and day. Copy a clip straight into
  Discord, or make a copy small enough to send there.
- **Matches.** An op.gg-style history with the full scoreboard for every game you played.
- **Light.** Records with your graphics card (AMD, NVIDIA or Intel) at about 1% CPU, and uses about 18 MB of
  memory while it waits in the tray.
- **Private.** Everything stays on your PC. It records only the League window and only League's sound.

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/editor.png" alt="Highlight editor with the game's moments on a timeline"></td>
    <td width="50%"><img src="docs/screenshots/review.png" alt="Review mode with the What happened list"></td>
  </tr>
  <tr>
    <td align="center"><sub>Highlight editor</sub></td>
    <td align="center"><sub>Review mode</sub></td>
  </tr>
</table>

## How it compares

| | **CLIPCO** | NVIDIA App | OBS Studio | Outplayed |
| --- | --- | --- | --- | --- |
| Price | Free, open source | Free | Free, open source | Free with ads, paid Premium |
| Graphics cards | AMD, NVIDIA, Intel | NVIDIA only | Any | Any |
| Records each match by itself | ✅ | Instant Replay must be on | ❌ You press Record | ✅ |
| Finds your League plays | ✅ | Only in games NVIDIA Highlights supports | ❌ | ✅ |
| Makes a highlight video for you | ✅ | ❌ | ❌ | – |
| Needs another app running | No | No | No | Overwolf |
| Memory while idle | **~18 MB** (measured) | ~210 MB ¹ | ~350–500 MB ² | Not reported ³ |
| Replay buffer kept in | On disk | – | Memory (~225 MB per minute at 30 Mbps) ⁴ | Memory, by default ⁵ |

CLIPCO only does League; the others are better for other games. OBS is better for streaming, and the NVIDIA App
works in any game.

<sub>
Screenshots use demo videos and made-up players. CLIPCO's numbers come from Task Manager on a real PC. The others are third-party or user reports, not our own
measurements, and they vary with each PC and its settings. – means we couldn't confirm it either way. Checked December 2026.<br>
¹ <a href="https://hardforum.com/threads/nvidia-app-v1-0-review.2037871/">HardForum review</a>: about 150 MB across the app's processes, plus about 60 MB for its background service.<br>
² <a href="https://weaverclip.video/tools/obs-replay-buffer-calculator">WeaverClip's estimate</a>, before any replay buffer. OBS forum users report 1.4 GB+ with browser sources (<a href="https://obsproject.com/forum/threads/obs-studio-using-1-4gb-ram-normal.171725/">thread</a>).<br>
³ No figure for Outplayed found. Overwolf asks for 8 GB of RAM, and 16 GB is recommended (<a href="https://support.overwolf.com/support/solutions/articles/9000184425-performance-issues-fps-cpu-memory-">Overwolf</a>). One user reported Overwolf using 2 GB+ with a different Overwolf app (<a href="https://ideas.overwolf.com/ideas/OWPLAT-I-901">Overwolf ideas board</a>).<br>
⁴ Bitrate × length: 30 Mbps for 60 s is 225 MB (<a href="https://obsproject.com/forum/threads/replay-buffer-maximum-memory-supported.167531/">OBS forum</a>).<br>
⁵ <a href="https://overwolf.freshdesk.com/support/solutions/articles/9000284626-outplayed-faq">Outplayed FAQ</a>.
</sub>

## FAQ

<details>
<summary><b>Can I get banned? Is it safe with Vanguard?</b></summary>

CLIPCO works like OBS. It uses standard Windows screen and audio capture, plus the read-only data that League
itself serves on your PC: the Live Client Data API, and the League client's local API for queue, rank and history.
It never reads or writes game memory, injects code, or draws over the game. Only Riot can promise anything about
bans, but CLIPCO does none of the things their anti-cheat targets.
</details>

<details>
<summary><b>My recording is black.</b></summary>

League is in **Fullscreen**. Switch to **Borderless** or **Windowed** in League's video settings.
</details>

<details>
<summary><b>How much disk space does it use?</b></summary>

About 2 GB per 30-minute game on Standard quality. Set a limit in **Settings → Storage**. It shows how many games
fit, and asks you (or decides automatically) what to delete when you're over it. Favorites are never deleted.
</details>

<details>
<summary><b>Does it send my data anywhere?</b></summary>

No. CLIPCO only goes online for champion icons (Riot's Data Dragon) and update checks and the supporters list (GitHub). It uploads a clip
only when you ask it to.
</details>

<details>
<summary><b>Why does Windows warn me when installing?</b></summary>

The installer isn't code-signed yet. Click **More info → Run anyway**. You can check the file against the
SHA-256 on the release page.
</details>

## Support CLIPCO

CLIPCO is free, open source and has no ads. If it saves your best plays, you can
**[support it on Trakteer](https://trakteer.id/richson_limec)**, and supporters are thanked by name in
**Settings → About**. To add a name, add it to [`supporters.json`](supporters.json); every copy of CLIPCO
picks it up within 6 hours.

## For developers

CLIPCO is a Rust app built with [Tauri 2](https://tauri.app). The app is in `app/`, and its UI is plain
HTML/CSS/JS in `app/ui/`, built into the exe. You need Windows 10+, Rust (MSVC) and the Visual Studio Build Tools.

```powershell
cd app; cargo run          # run from source
cargo test                 # tests
cargo fmt --check; cargo clippy --all-targets -- -D warnings   # what CI checks too
python tools/build.py --ffmpeg-dir <folder with ffmpeg.exe>   # installer (needs Inno Setup)
```

**Releasing:** `app/Cargo.toml` is the only place the version lives (the installer, the Tauri bundle and the
release workflow all read it). Bump it, then push a tag like `v1.22.0`; the workflow refuses tags that don't match. GitHub Actions builds the installer and publishes it. A tag like `v1.22.0-beta.1`
goes to the Beta channel only. Installed copies update themselves and check the installer's SHA-256 before running it.

**Security:** the UI talks to a local API on `127.0.0.1` only, which refuses other websites and look-alike hosts
(see `app/src/server.rs`). Found a problem? Please open an issue.

**Known limitations:**
- The installer isn't code-signed yet, so Windows SmartScreen warns about an unknown publisher.
- The updater checks the installer's SHA-256 against the digest GitHub lists for the same release. That catches
  corrupted or incomplete downloads, but not a compromised release (whoever can replace the installer can replace
  its digest too). Code signing would close that gap.

The original Python version (up to 1.20) is preserved at the `python-legacy` git tag.

## License

[MIT](LICENSE). The installer bundles FFmpeg (GPL v3) and other components under their own licenses; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

CLIPCO isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially
involved in producing or managing Riot Games properties. League of Legends and Riot Games are trademarks or
registered trademarks of Riot Games, Inc.
