"""Build Cicora.exe and the installer.

    python tools/build.py --ffmpeg-dir <folder containing ffmpeg.exe>

Needs PyInstaller (pip install pyinstaller) and Inno Setup 6.
Output: dist/Cicora-Setup-<version>.exe (and the same file as CLIPCO-Setup-<version>.exe, for old updaters)

Code signing (optional, removes the "unknown publisher" warning once you own a
code-signing certificate): set CLIPCO_SIGN_PFX (path to .pfx) and
CLIPCO_SIGN_PASSWORD. Needs signtool.exe from the Windows SDK.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = re.search(r'__version__ = "([^"]+)"', (ROOT / "lolrec/__init__.py").read_text()).group(1)
NUM_VERSION = re.match(r"[\d.]+", VERSION).group(0).rstrip(".")  # "1.20.0" of "1.20.0-beta.1" (file version info)
BUILD = ROOT / "build"
APP_DIR = BUILD / "dist" / "Cicora"

VERSION_INFO = f"""
VSVersionInfo(
  ffi=FixedFileInfo(filevers=({NUM_VERSION.replace('.', ', ')}, 0), prodvers=({NUM_VERSION.replace('.', ', ')}, 0),
                    mask=0x3f, flags=0x0, OS=0x40004, fileType=0x1, subtype=0x0, date=(0, 0)),
  kids=[
    StringFileInfo([StringTable('040904B0', [
      StringStruct('CompanyName', 'Cicora'),
      StringStruct('FileDescription', 'Cicora'),
      StringStruct('FileVersion', '{VERSION}'),
      StringStruct('InternalName', 'Cicora'),
      StringStruct('OriginalFilename', 'Cicora.exe'),
      StringStruct('ProductName', 'Cicora'),
      StringStruct('ProductVersion', '{VERSION}')])]),
    VarFileInfo([VarStruct('Translation', [1033, 1200])])
  ]
)
"""


def find_iscc() -> str:
    for p in (Path(os.environ.get("LOCALAPPDATA", "")) / "Programs/Inno Setup 6/ISCC.exe",
              Path(r"C:\Program Files (x86)\Inno Setup 6\ISCC.exe"),
              Path(r"C:\Program Files\Inno Setup 6\ISCC.exe")):
        if p.exists():
            return str(p)
    sys.exit("Inno Setup 6 not found (winget install JRSoftware.InnoSetup)")


def find_signtool() -> str | None:
    kits = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / "Windows Kits/10/bin"
    hits = sorted(kits.glob("*/x64/signtool.exe"))
    return str(hits[-1]) if hits else shutil.which("signtool")


def sign_command() -> str | None:
    pfx, pw = os.environ.get("CLIPCO_SIGN_PFX"), os.environ.get("CLIPCO_SIGN_PASSWORD", "")
    if not pfx:
        return None
    tool = find_signtool()
    if not tool:
        sys.exit("CLIPCO_SIGN_PFX is set but signtool.exe wasn't found (install the Windows SDK)")
    return (f'"{tool}" sign /f "{pfx}" /p "{pw}" /fd SHA256 '
            f'/tr http://timestamp.digicert.com /td SHA256')


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg-dir", required=True, help="folder with ffmpeg.exe (and LICENSE)")
    ap.add_argument("--pyinstaller", default=str(ROOT / ".venv-build/Scripts/pyinstaller.exe"))
    args = ap.parse_args()
    ffmpeg_dir = Path(args.ffmpeg_dir)
    if not (ffmpeg_dir / "ffmpeg.exe").exists():
        sys.exit(f"ffmpeg.exe not found in {ffmpeg_dir}")

    shutil.rmtree(BUILD, ignore_errors=True)
    BUILD.mkdir()
    (BUILD / "version_info.txt").write_text(VERSION_INFO, encoding="utf-8")

    subprocess.run([
        args.pyinstaller, "--noconfirm", "--clean", "--windowed",
        "--name", "Cicora",
        "--icon", str(ROOT / "assets/icon.ico"),
        "--version-file", str(BUILD / "version_info.txt"),
        "--add-data", f"{ROOT / 'lolrec/ui'}{os.pathsep}lolrec/ui",
        "--add-data", f"{ROOT / 'lolrec/music'}{os.pathsep}lolrec/music",
        # Cicora's own window (pywebview + WebView2 via pythonnet) is imported lazily
        "--hidden-import", "lolrec.window", "--hidden-import", "clr",
        "--collect-all", "webview", "--collect-all", "clr_loader", "--collect-all", "pythonnet",
        "--distpath", str(BUILD / "dist"), "--workpath", str(BUILD / "work"),
        "--specpath", str(BUILD),
        str(ROOT / "Cicora.pyw"),
    ], check=True)

    # Next to the exe: app icon (tray/notifications) and the bundled FFmpeg.
    shutil.copy2(ROOT / "assets/icon.ico", APP_DIR / "icon.ico")
    (APP_DIR / "ffmpeg").mkdir(exist_ok=True)
    shutil.copy2(ffmpeg_dir / "ffmpeg.exe", APP_DIR / "ffmpeg" / "ffmpeg.exe")
    for lic in (ffmpeg_dir / "LICENSE", ffmpeg_dir.parent / "LICENSE"):
        if lic.exists():
            shutil.copy2(lic, APP_DIR / "ffmpeg" / "LICENSE.txt")
            break

    sign = sign_command()
    if sign:  # sign the app itself, then let Inno Setup sign installer + uninstaller
        subprocess.run(f'{sign} "{APP_DIR / "Cicora.exe"}"', check=True)
    iscc = [find_iscc(), f"/DAppVersion={VERSION}", f"/DAppNumVersion={NUM_VERSION}"]
    if sign:
        iscc += ["/DSignTool", f"/Sclipco={sign} $p"]
    subprocess.run([*iscc, str(ROOT / "installer/Cicora.iss")], check=True)
    out = ROOT / "dist" / f"Cicora-Setup-{VERSION}.exe"
    # The same installer under the app's old name: CLIPCO 1.18 and older only update from "CLIPCO-Setup-*".
    shutil.copy2(out, ROOT / "dist" / f"CLIPCO-Setup-{VERSION}.exe")
    print(f"\nInstaller: {out} ({out.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
