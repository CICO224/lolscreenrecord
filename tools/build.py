"""Build LoL Recorder.exe and the installer.

    python tools/build.py --ffmpeg-dir <folder containing ffmpeg.exe>

Needs PyInstaller (pip install pyinstaller) and Inno Setup 6.
Output: dist/LoL-Recorder-Setup-<version>.exe
"""

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = "1.0.0"
BUILD = ROOT / "build"
APP_DIR = BUILD / "dist" / "LoL Recorder"

VERSION_INFO = f"""
VSVersionInfo(
  ffi=FixedFileInfo(filevers=({VERSION.replace('.', ', ')}, 0), prodvers=({VERSION.replace('.', ', ')}, 0),
                    mask=0x3f, flags=0x0, OS=0x40004, fileType=0x1, subtype=0x0, date=(0, 0)),
  kids=[
    StringFileInfo([StringTable('040904B0', [
      StringStruct('CompanyName', 'LoL Recorder'),
      StringStruct('FileDescription', 'LoL Recorder'),
      StringStruct('FileVersion', '{VERSION}'),
      StringStruct('InternalName', 'LoL Recorder'),
      StringStruct('OriginalFilename', 'LoL Recorder.exe'),
      StringStruct('ProductName', 'LoL Recorder'),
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
        "--name", "LoL Recorder",
        "--icon", str(ROOT / "assets/icon.ico"),
        "--version-file", str(BUILD / "version_info.txt"),
        "--add-data", f"{ROOT / 'lolrec/ui'}{os.pathsep}lolrec/ui",
        "--distpath", str(BUILD / "dist"), "--workpath", str(BUILD / "work"),
        "--specpath", str(BUILD),
        str(ROOT / "LoL Recorder.pyw"),
    ], check=True)

    # Next to the exe: app icon (tray/notifications) and the bundled FFmpeg.
    shutil.copy2(ROOT / "assets/icon.ico", APP_DIR / "icon.ico")
    (APP_DIR / "ffmpeg").mkdir(exist_ok=True)
    shutil.copy2(ffmpeg_dir / "ffmpeg.exe", APP_DIR / "ffmpeg" / "ffmpeg.exe")
    for lic in (ffmpeg_dir / "LICENSE", ffmpeg_dir.parent / "LICENSE"):
        if lic.exists():
            shutil.copy2(lic, APP_DIR / "ffmpeg" / "LICENSE.txt")
            break

    subprocess.run([find_iscc(), f"/DAppVersion={VERSION}", str(ROOT / "installer/LoLRecorder.iss")],
                   check=True)
    out = ROOT / "dist" / f"LoL-Recorder-Setup-{VERSION}.exe"
    print(f"\nInstaller: {out} ({out.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
