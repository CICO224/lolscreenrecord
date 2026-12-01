"""Double-click to open LoL Recorder (runs without a console window)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from lolrec.app import main  # noqa: E402

main(sys.argv[1:])
