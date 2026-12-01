# Third-party notices

CLIPCO's own code is released under the MIT License (see `LICENSE`). The installer
also ships these separate components, each under its own license:

| Component | License | Notes |
| --- | --- | --- |
| [FFmpeg](https://ffmpeg.org) ("essentials" build by [Gyan Doshi](https://www.gyan.dev/ffmpeg/builds/)) | GPL v3 | Bundled unmodified as a separate program (`ffmpeg\ffmpeg.exe`); its license is in `ffmpeg\LICENSE.txt`. Source code: https://ffmpeg.org/download.html and the build's source links at https://www.gyan.dev/ffmpeg/builds/ |
| [Python](https://www.python.org) runtime | PSF License | Embedded by PyInstaller |
| [pywebview](https://github.com/r0x0r/pywebview) | BSD 3-Clause | CLIPCO's app window |
| [pythonnet](https://github.com/pythonnet/pythonnet) / clr_loader | MIT | Used by pywebview |
| Microsoft WebView2 SDK (`Microsoft.Web.WebView2.*.dll`) | Microsoft WebView2 SDK license (redistributable) | Uses the WebView2 runtime that ships with Windows |
| [PyInstaller](https://pyinstaller.org) bootloader | GPL v2 with bootloader exception | Allows distributing the packaged app under any license |

Champion, item, rune and summoner-spell images are loaded at runtime from Riot Games'
public [Data Dragon](https://developer.riotgames.com/docs/lol#data-dragon) service and
are not included in this repository.

CLIPCO isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot
Games or anyone officially involved in producing or managing Riot Games properties.
Riot Games and all associated properties are trademarks or registered trademarks of
Riot Games, Inc.
