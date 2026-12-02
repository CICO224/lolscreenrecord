"""Voice clipping: what counts as "clip that", and the download safety checks.
Run:  python -m unittest discover tests"""

import hashlib
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

from lolrec import voice


class Trigger(unittest.TestCase):
    def test_phrases(self):
        for t in ("clip that", "clip it", "clip co clip that", "[unk] that [unk] clip that [unk]", "clip that [unk]", "clip click that [unk]"):
            self.assertTrue(voice.is_trigger(t), t)
        for t in ("", "[unk]", "flip that", "clip", "that clip", "keep that", "ship"):
            self.assertFalse(voice.is_trigger(t), t)

    def test_grammar_has_decoys_and_unknown(self):
        self.assertIn("[unk]", voice.PHRASES)
        self.assertIn("flip", voice.PHRASES)


class Downloads(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())

    def test_bad_checksum_is_refused_and_next_source_tried(self):
        good = b"model bytes"
        bodies = iter([b"tampered", good])

        class R:
            def __init__(self):
                self.data = next(bodies); self.headers = {}
            def read(self, n):
                d, self.data = self.data[:n], self.data[n:]; return d
            def __enter__(self): return self
            def __exit__(self, *a): pass
        dest = self.tmp / "m.zip"
        with mock.patch("urllib.request.urlopen", lambda *a, **k: R()):
            voice._download(["https://a", "https://b"], hashlib.sha256(good).hexdigest(), dest, lambda p: None)
        self.assertEqual(dest.read_bytes(), good)
        bodies = iter([b"x", b"y"])
        with mock.patch("urllib.request.urlopen", lambda *a, **k: R()), self.assertRaises(ValueError):
            voice._download(["https://a", "https://b"], hashlib.sha256(good).hexdigest(), self.tmp / "n.zip", lambda p: None)
        self.assertFalse((self.tmp / "n.zip").exists())

    def test_zip_slip_refused(self):
        z = self.tmp / "evil.zip"
        with zipfile.ZipFile(z, "w") as f:
            f.writestr("model/am/final.mdl", "ok")
            f.writestr("model/../../escape.txt", "no")
        with self.assertRaises(ValueError):
            voice._extract(z, self.tmp / "out", strip="model/")
        self.assertFalse((self.tmp / "escape.txt").exists())

    def test_engine_keeps_only_dlls(self):
        z = self.tmp / "w.zip"
        with zipfile.ZipFile(z, "w") as f:
            f.writestr("vosk/libvosk.dll", "dll")
            f.writestr("vosk/__init__.py", "code")
        voice._extract(z, self.tmp / "bin", keep=lambda n: n.startswith("vosk/") and n.endswith(".dll"), strip="vosk/")
        self.assertEqual(sorted(p.name for p in (self.tmp / "bin").iterdir()), ["libvosk.dll"])


if __name__ == "__main__":
    unittest.main()
