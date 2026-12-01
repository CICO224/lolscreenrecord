"""Create Start Menu and Desktop shortcuts for LoL Recorder.

    python tools/install.py            # create shortcuts
    python tools/install.py --remove   # remove them (and the login entry)
"""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from lolrec.settings import APP_NAME, set_launch_at_login  # noqa: E402

LOCATIONS = [
    Path(os.environ["APPDATA"]) / r"Microsoft\Windows\Start Menu\Programs",
    Path(os.environ["USERPROFILE"]) / "Desktop",
]


def ps_quote(s: str) -> str:
    return "'" + str(s).replace("'", "''") + "'"


def create(lnk: Path) -> None:
    exe = Path(sys.executable)
    pythonw = exe.with_name("pythonw.exe")
    target = pythonw if pythonw.exists() else exe
    script = (
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut(" + ps_quote(lnk) + ");"
        f"$s.TargetPath = {ps_quote(target)};"
        f"$s.Arguments = {ps_quote(chr(34) + str(ROOT / 'LoL Recorder.pyw') + chr(34))};"
        f"$s.WorkingDirectory = {ps_quote(ROOT)};"
        f"$s.IconLocation = {ps_quote(str(ROOT / 'assets' / 'icon.ico') + ',0')};"
        "$s.Description = 'Records League of Legends highlights';"
        "$s.Save()")
    subprocess.run(["powershell", "-NoProfile", "-Command", script], check=True)
    print(f"created {lnk}")


def main() -> None:
    remove = "--remove" in sys.argv
    for folder in LOCATIONS:
        lnk = folder / f"{APP_NAME}.lnk"
        if remove:
            lnk.unlink(missing_ok=True)
            print(f"removed {lnk}")
        elif folder.exists():
            create(lnk)
    if remove:
        set_launch_at_login(False)


if __name__ == "__main__":
    main()
