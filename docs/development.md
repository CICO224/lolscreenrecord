# Developing CLIPCO

CLIPCO is a Rust app built with [Tauri 2](https://tauri.app). The app is in `app/`, and its UI is plain
HTML/CSS/JS in `lolrec/ui/`, built into the exe. You need Windows 10+, Rust (MSVC) and the Visual Studio Build Tools.

```powershell
cd app; cargo run          # run from source
cargo test                 # tests
python tools/check_ui.py   # UI syntax check
python tools/build.py --ffmpeg-dir <folder with ffmpeg.exe>   # installer (needs Inno Setup)
```

## Releasing

Set the same version in `app/Cargo.toml` and `app/tauri.conf.json`, then push a tag like
`v1.22.0`. GitHub Actions builds the installer and publishes it. A tag like `v1.22.0-beta.1` goes to the Beta
channel only. Installed copies update themselves and check the installer's SHA-256 before running it.

## Security

The UI talks to a local API on `127.0.0.1` only, which refuses other websites and look-alike hosts
(see `app/src/server.rs`). Found a problem? Please open an issue.

## Supporters

To thank a supporter by name, add them to [`supporters.json`](../supporters.json). Every copy of CLIPCO picks it
up within 6 hours.

## History

The original Python version (up to 1.20) is in the git history (tag `v1.20.0` and earlier). `lolrec/` now only
holds the UI and the songs.

## License

[PolyForm Noncommercial 1.0.0](../LICENSE): free to use, fork and change, but not to sell or make money from.
Versions up to 1.21.8 were released under MIT.
