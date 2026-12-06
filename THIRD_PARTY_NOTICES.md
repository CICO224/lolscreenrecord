# Third-party notices

CLIPCO's own code is released under the MIT License (see `LICENSE`). The installer
also ships these separate components, each under its own license:

| Component | License | Notes |
| --- | --- | --- |
| [FFmpeg](https://ffmpeg.org) ("essentials" build by [Gyan Doshi](https://www.gyan.dev/ffmpeg/builds/)) | GPL v3 | Bundled unmodified as a separate program (`ffmpeg\ffmpeg.exe`); its license is in `ffmpeg\LICENSE.txt`. Source code: https://ffmpeg.org/download.html and the build's source links at https://www.gyan.dev/ffmpeg/builds/ |
| [Tauri](https://tauri.app) and its crates (tao, wry, …) | MIT OR Apache-2.0 | CLIPCO's app window, compiled into `CLIPCO.exe` |
| Other Rust crates compiled into `CLIPCO.exe` (about 330, e.g. axum, tokio, serde, rustls, windows) | Mostly MIT and/or Apache-2.0; a few under BSD-3-Clause, ISC, Zlib, Unicode-3.0, MPL-2.0 (unmodified), CDLA-Permissive-2.0 | The full list with licenses: `cargo metadata` in `app/`, or `Cargo.lock` |
| Microsoft WebView2 runtime | Microsoft software license | Not bundled: it ships with Windows 10/11 |

**Voice clipping** (off by default) downloads, the first time you turn it on, the
[Vosk](https://alphacephei.com/vosk) speech recognizer (`libvosk.dll` and its MinGW runtime
DLLs, from the official `vosk` 0.3.45 Windows wheel on PyPI) and the
`vosk-model-small-en-us-0.15` model, both Apache License 2.0, into
`%LOCALAPPDATA%\CLIPCO\voice`. They are not part of the installer; each download is checked
against a pinned SHA-256 hash before it's unpacked.

The optional **vision model** (off by default) downloads, the first time you turn it on, into
`%LOCALAPPDATA%\CLIPCO\vision`: the embeddable [Python](https://www.python.org) 3.13.17 (PSF License),
[ONNX Runtime](https://onnxruntime.ai) 1.32.0 (MIT) and [NumPy](https://numpy.org) 2.5.5 (BSD 3-Clause) from
PyPI, and the image half of OpenAI's [CLIP ViT-B/32](https://github.com/openai/CLIP) (MIT), as the quantized
ONNX export [Xenova/clip-vit-base-patch32](https://huggingface.co/Xenova/clip-vit-base-patch32) (MIT). They run
as a separate helper process after a game; each download is checked against a pinned SHA-256.

Champion, item, rune and summoner-spell images are loaded at runtime from Riot Games'
public [Data Dragon](https://developer.riotgames.com/docs/lol#data-dragon) service and
are not included in this repository.

CLIPCO isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot
Games or anyone officially involved in producing or managing Riot Games properties.
Riot Games and all associated properties are trademarks or registered trademarks of
Riot Games, Inc.
