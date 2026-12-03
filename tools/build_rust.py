"""Build the Rust + Tauri version of CLIPCO and its installer (the same Inno Setup script and AppId as the
Python version, so it installs over it and keeps every setting, clip and game).

    python tools/build_rust.py --ffmpeg-dir <folder containing ffmpeg.exe>

Output: dist/CLIPCO-Setup-<version>.exe, where the version is app/Cargo.toml's.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build import find_iscc  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "app"
STAGE = ROOT / "build" / "rust"
VERSION = re.search(r'^version = "(.+)"', (APP / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
NUM_VERSION = re.match(r"[\d.]+", VERSION)[0].rstrip(".")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg-dir", required=True, help="folder with ffmpeg.exe (and LICENSE)")
    args, _ = ap.parse_known_args()
    build(Path(args.ffmpeg_dir))


def build(ffmpeg_dir: Path) -> None:
    if not (ffmpeg_dir / "ffmpeg.exe").exists():
        sys.exit(f"ffmpeg.exe not found in {ffmpeg_dir}")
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
    subprocess.run([find_iscc(), f"/DAppVersion={VERSION}", f"/DAppNumVersion={NUM_VERSION}", "/DRustBuild",
                    str(ROOT / "installer" / "CLIPCO.iss")], check=True)
    out = ROOT / "dist" / f"CLIPCO-Setup-{VERSION}.exe"
    print(f"\nInstaller: {out} ({out.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
