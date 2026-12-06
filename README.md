<p align="center">
  <img src="assets/icon.svg" width="96" height="96" alt="CLIPCO icon">
</p>

<h1 align="center">CLIPCO</h1>

<p align="center">
  <b>Your League of Legends highlights, captured automatically.</b><br>
  CLIPCO records your games in the background, finds your best plays and makes the highlight video for you.
</p>

<p align="center">
  <a href="https://github.com/CICO224/lolscreenrecord/releases/latest"><b>⬇ Download for Windows</b></a>
  &nbsp;·&nbsp; <a href="https://trakteer.id/richson_limec">♥ Support</a>
</p>

<p align="center">
  <a href="https://github.com/CICO224/lolscreenrecord/releases/latest"><img src="https://img.shields.io/github/v/release/CICO224/lolscreenrecord?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-PolyForm%20Noncommercial-blue" alt="PolyForm Noncommercial license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4" alt="Windows 10/11">
</p>

<p align="center">
  <img src="docs/screenshots/clips.png" alt="CLIPCO's library: every game in its own folder, by day" width="860">
</p>

## What you get

- **Records by itself.** Starts when a match loads, stops when it ends. Save any moment with <kbd>Alt</kbd>+<kbd>F10</kbd> or by saying **"clip that"**.
- **Finds your plays.** Kills, multikills, teamfights, steals and escapes are saved as clips for you.
- **Makes the video.** The Smart clipper cuts your best plays into a highlight video with music. ♥ Like the plays you enjoy and it learns your taste.
- **Review your games.** Watch a full game with every kill, death and fight marked. Add notes and draw on it.
- **Match history.** Stats, trends, play sessions and a deaths timeline for every game, op.gg style.
- **Light and private.** Records with your graphics card at about 1% CPU. Nothing leaves your PC unless you upload a clip.

## Get started

1. **[Download CLIPCO-Setup.exe](https://github.com/CICO224/lolscreenrecord/releases/latest)** and run it. No admin rights needed.
2. In League, set **Video → Window Mode** to **Borderless** or **Windowed**.
3. Play. CLIPCO waits in the tray and shows your best play when the game ends.

## Good to know

- **Windows 10/11 and League only.** For other games, use OBS or the NVIDIA App.
- **Disk space:** about 2 GB per 30-minute game. Set a limit in Settings → Storage. Favorites are never deleted.
- **Vanguard:** CLIPCO records like OBS does and reads only the data League itself serves on your PC. It never touches game memory or draws over the game.
- **Windows warning on install:** the installer isn't code-signed yet. Click **More info → Run anyway**.
- **Online:** only for champion icons, updates, and the optional voice and vision add-ons (downloaded once when you turn them on).

## Fork it, but don't sell it

CLIPCO's code is public, and you're welcome to fork it, change it and share your version for free.
**You may not sell it or make money from it**: no paid versions, ads, subscriptions or paid features.
Asking for donations is fine. This is what the [PolyForm Noncommercial license](LICENSE) allows.
Versions up to 1.21.8 were released under MIT.

If CLIPCO saves your best plays, you can **[support it on Trakteer](https://trakteer.id/richson_limec)**.
Supporters are thanked by name in Settings → About.

## For developers

A Rust + [Tauri 2](https://tauri.app) app in `app/`, with a plain HTML/CSS/JS UI in `lolrec/ui/`.
Run it with `cd app; cargo run`. Building, releasing and security notes are in [docs/development.md](docs/development.md).

---

<sub>The installer bundles FFmpeg (GPL v3) and other components under their own licenses; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). CLIPCO isn't endorsed by Riot Games and doesn't reflect the views
or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties.
League of Legends and Riot Games are trademarks or registered trademarks of Riot Games, Inc.</sub>
