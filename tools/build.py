"""Build CLIPCO.exe and the installer.

    python tools/build.py --ffmpeg-dir <folder containing ffmpeg.exe>

Needs Rust and Inno Setup 6.
Output: dist/CLIPCO-Setup-<version>.exe (version from app/Cargo.toml).

Code signing (optional, removes the "unknown publisher" warning once you own a
code-signing certificate): set CLIPCO_SIGN_PFX (path to .pfx) and
CLIPCO_SIGN_PASSWORD. Needs signtool.exe from the Windows SDK.
"""

import argparse
import os
import shutil
import sys
from pathlib import Path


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
    args = ap.parse_args()
    import build_rust
    build_rust.build(Path(args.ffmpeg_dir))


if __name__ == "__main__":
    main()
