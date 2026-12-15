"""Build CLIPCO.exe (Rust + Tauri, in app/) and its installer.

    python tools/build.py --ffmpeg-dir <folder containing ffmpeg.exe>

Needs Rust (MSVC) and Inno Setup 6. Output: dist/CLIPCO-Setup-<version>.exe, where the version is
app/Cargo.toml's.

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
APP = ROOT / "app"
STAGE = ROOT / "build" / "rust"
VERSION = re.search(
    r'^version = "(.+)"', (APP / "Cargo.toml").read_text(encoding="utf-8"), re.M
)[1]
NUM_VERSION = re.match(r"[\d.]+", VERSION)[0].rstrip(
    "."
)  # "1.20.0" of "1.20.0-beta.1" (file version info)


def find_iscc() -> str:
    for p in (
        Path(os.environ.get("LOCALAPPDATA", "")) / "Programs/Inno Setup 6/ISCC.exe",
        Path(r"C:\Program Files (x86)\Inno Setup 6\ISCC.exe"),
        Path(r"C:\Program Files\Inno Setup 6\ISCC.exe"),
    ):
        if p.exists():
            return str(p)
    sys.exit("Inno Setup 6 not found (winget install JRSoftware.InnoSetup)")


def find_signtool() -> str | None:
    kits = (
        Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
        / "Windows Kits/10/bin"
    )
    hits = sorted(kits.glob("*/x64/signtool.exe"))
    return str(hits[-1]) if hits else shutil.which("signtool")


def sign_command() -> str | None:
    pfx, pw = (
        os.environ.get("CLIPCO_SIGN_PFX"),
        os.environ.get("CLIPCO_SIGN_PASSWORD", ""),
    )
    if not pfx:
        return None
    tool = find_signtool()
    if not tool:
        sys.exit(
            "CLIPCO_SIGN_PFX is set but signtool.exe wasn't found (install the Windows SDK)"
        )
    return (
        f'"{tool}" sign /f "{pfx}" /p "{pw}" /fd SHA256 '
        f"/tr http://timestamp.digicert.com /td SHA256"
    )


def check_versions() -> None:
    conf = re.search(
        r'"version":\s*"([^"]+)"', (APP / "tauri.conf.json").read_text(encoding="utf-8")
    )[1]
    if conf != VERSION:
        sys.exit(
            f"app/tauri.conf.json's version {conf} doesn't match app/Cargo.toml's {VERSION}"
        )


def build(ffmpeg_dir: Path) -> None:
    if not (ffmpeg_dir / "ffmpeg.exe").exists():
        sys.exit(f"ffmpeg.exe not found in {ffmpeg_dir}")
    check_versions()
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo.exe")
    if os.environ.get("CI"):  # the release build on GitHub runs the Rust tests first
        subprocess.run([cargo, "test"], cwd=APP, check=True)
    subprocess.run([cargo, "build", "--release"], cwd=APP, check=True)

    shutil.rmtree(STAGE, ignore_errors=True)
    (STAGE / "ffmpeg").mkdir(parents=True)
    shutil.copy2(APP / "target" / "release" / "clipco.exe", STAGE / "CLIPCO.exe")
    shutil.copy2(ROOT / "assets" / "icon.ico", STAGE / "icon.ico")
    shutil.copytree(ROOT / "lolrec" / "music", STAGE / "music")
    shutil.copy2(ffmpeg_dir / "ffmpeg.exe", STAGE / "ffmpeg" / "ffmpeg.exe")
    for lic in (ffmpeg_dir / "LICENSE", ffmpeg_dir.parent / "LICENSE"):
        if lic.exists():
            shutil.copy2(lic, STAGE / "ffmpeg" / "LICENSE.txt")
            break

    sign = sign_command()
    if sign:  # sign the app itself, then let Inno Setup sign installer + uninstaller
        subprocess.run(f'{sign} "{STAGE / "CLIPCO.exe"}"', check=True)
    iscc = [find_iscc(), f"/DAppVersion={VERSION}", f"/DAppNumVersion={NUM_VERSION}"]
    if sign:
        iscc += ["/DSignTool", f"/Sclipco={sign} $p"]
    subprocess.run([*iscc, str(ROOT / "installer" / "CLIPCO.iss")], check=True)
    out = ROOT / "dist" / f"CLIPCO-Setup-{VERSION}.exe"
    print(f"\nInstaller: {out} ({out.stat().st_size / 1e6:.1f} MB)")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--ffmpeg-dir", required=True, help="folder with ffmpeg.exe (and LICENSE)"
    )
    build(Path(ap.parse_args().ffmpeg_dir))


if __name__ == "__main__":
    main()
