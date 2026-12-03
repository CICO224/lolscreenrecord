"""Upload a clip to get a share link (catbox.moe: free, no account, links don't expire)."""

from __future__ import annotations

import os
import uuid
import urllib.request
from pathlib import Path

UPLOAD_URL = os.environ.get("CLIPCO_UPLOAD_URL", "https://catbox.moe/user/api.php")
MAX_BYTES = 200 * 1000 * 1000  # catbox's limit
SERVICE = "catbox.moe"


class _MultipartFile:
    """Streams a multipart/form-data body without loading the video into memory."""

    def __init__(self, fields: dict, file_field: str, path: Path):
        self.boundary = uuid.uuid4().hex
        b = self.boundary
        head = b"".join(
            f'--{b}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n'.encode()
            for k, v in fields.items())
        head += (f'--{b}\r\nContent-Disposition: form-data; name="{file_field}"; '
                 f'filename="clip.mp4"\r\nContent-Type: video/mp4\r\n\r\n').encode()
        self.head, self.tail, self.path = head, f"\r\n--{b}--\r\n".encode(), path
        self.length = len(head) + path.stat().st_size + len(self.tail)

    def __iter__(self):
        yield self.head
        with open(self.path, "rb") as f:
            while chunk := f.read(1 << 20):
                yield chunk
        yield self.tail


def upload(path: Path) -> str:
    """Upload and return the public link. Raises ValueError/OSError on failure."""
    size = path.stat().st_size
    if size > MAX_BYTES:
        raise ValueError(f"Clip is {size / 1e6:.0f} MB; uploads are limited to 200 MB. "
                         "Make a Discord-ready copy first, then upload that.")
    body = _MultipartFile({"reqtype": "fileupload"}, "fileToUpload", path)
    req = urllib.request.Request(UPLOAD_URL, data=iter(body), method="POST", headers={
        "Content-Type": f"multipart/form-data; boundary={body.boundary}",
        "Content-Length": str(body.length),
        "User-Agent": "Cicora",
    })
    with urllib.request.urlopen(req, timeout=600) as r:
        link = r.read().decode("utf-8", "replace").strip()
    if not link.startswith("https://"):
        raise OSError(f"Upload failed: {link[:200]}")
    return link
