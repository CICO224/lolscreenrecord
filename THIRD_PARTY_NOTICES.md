# Third-party notices

Cicora's own code is released under the MIT License (see `LICENSE`). The installer
also ships these separate components, each under its own license:

| Component | License | Notes |
| --- | --- | --- |
| [FFmpeg](https://ffmpeg.org) ("essentials" build by [Gyan Doshi](https://www.gyan.dev/ffmpeg/builds/)) | GPL v3 | Bundled unmodified as a separate program (`ffmpeg\ffmpeg.exe`); its license is in `ffmpeg\LICENSE.txt`. Source code: https://ffmpeg.org/download.html and the build's source links at https://www.gyan.dev/ffmpeg/builds/ |
| [Python](https://www.python.org) runtime | PSF License | Embedded by PyInstaller |
| [pywebview](https://github.com/r0x0r/pywebview) | BSD 3-Clause | Cicora's app window |
| [pythonnet](https://github.com/pythonnet/pythonnet) / clr_loader | MIT | Used by pywebview |
| Microsoft WebView2 SDK (`Microsoft.Web.WebView2.*.dll`) | Microsoft WebView2 SDK license (redistributable) | Uses the WebView2 runtime that ships with Windows |
| [PyInstaller](https://pyinstaller.org) bootloader | GPL v2 with bootloader exception | Allows distributing the packaged app under any license |

**Voice clipping** (off by default) downloads, the first time you turn it on, the
[Vosk](https://alphacephei.com/vosk) speech recognizer (`libvosk.dll` and its MinGW runtime
DLLs, from the official `vosk` 0.3.45 Windows wheel on PyPI) and the
`vosk-model-small-en-us-0.15` model, both Apache License 2.0, into
`%LOCALAPPDATA%\CLIPCO\voice`. They are not part of the installer; each download is checked
against a pinned SHA-256 hash before it's unpacked.

The optional **vision model** (off by default) downloads, the first time you turn it on, into
`%LOCALAPPDATA%\CLIPCO\vision`: the embeddable [Python](https://www.python.org) 3.13.17 (PSF License),
[ONNX Runtime](https://onnxruntime.ai) 1.32.0 (MIT) and [NumPy](https://numpy.org) 2.5.5 (BSD 3-Clause) from
PyPI, and MobileNetV2 from the [ONNX model zoo](https://github.com/onnx/models) (Apache License 2.0). They run
as a separate helper process after a game; each download is checked against a pinned SHA-256.

Champion, item, rune and summoner-spell images are loaded at runtime from Riot Games'
public [Data Dragon](https://developer.riotgames.com/docs/lol#data-dragon) service and
are not included in this repository.

Cicora isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot
Games or anyone officially involved in producing or managing Riot Games properties.
Riot Games and all associated properties are trademarks or registered trademarks of
Riot Games, Inc.
