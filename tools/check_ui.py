"""CI check: every UI script parses (`node --check`), and index.html loads exactly the
scripts and stylesheets that exist in lolrec/ui, with start.js last."""

import re
import subprocess
import sys
from pathlib import Path

UI = Path(__file__).resolve().parent.parent / "lolrec" / "ui"
html = (UI / "index.html").read_text(encoding="utf-8")
problems = []
if re.search(r"<script>", html):
    problems.append("index.html has an inline <script>; put the code in a .js file in lolrec/ui")
scripts = re.findall(r'<script src="/ui/([\w.-]+\.js)"></script>', html)
styles = re.findall(r'<link rel="stylesheet" href="/ui/([\w.-]+\.css)">', html)
problems += [f"missing file: {n}" for n in scripts + styles if not (UI / n).is_file()]
problems += [f"not loaded by index.html: {p.name}" for p in UI.glob("*.js") if p.name not in scripts]
problems += [f"not loaded by index.html: {p.name}" for p in UI.glob("*.css") if p.name not in styles]
if not scripts or scripts[-1] != "start.js":
    problems.append("start.js must be the last script (it starts the app once everything is defined)")
for name in scripts:
    r = subprocess.run(["node", "--check", str(UI / name)], capture_output=True, text=True)
    if r.returncode != 0:
        problems.append(f"{name}: {r.stderr.strip()}")
if problems:
    sys.exit("\n".join(problems))
size = sum((UI / n).stat().st_size for n in scripts)
print(f"UI OK: {len(scripts)} scripts ({size:,} bytes), {len(styles)} stylesheets")
