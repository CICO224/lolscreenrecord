"""CI check: the UI's inline JavaScript must parse (uses `node --check`)."""

import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
html = (ROOT / "lolrec" / "ui" / "index.html").read_text(encoding="utf-8")
scripts = re.findall(r"<script>(.*?)</script>", html, re.S)
if not scripts:
    sys.exit("no inline <script> found in index.html")
with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False, encoding="utf-8") as f:
    f.write("\n".join(scripts))
result = subprocess.run(["node", "--check", f.name], capture_output=True, text=True)
Path(f.name).unlink(missing_ok=True)
if result.returncode != 0:
    sys.exit(result.stderr)
print(f"UI script OK ({sum(len(s) for s in scripts):,} chars)")
