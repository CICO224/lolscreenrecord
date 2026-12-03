"""Storage limit policies, editor shortcut settings and batch exports.
Run:  python -m unittest discover tests"""

import os
import tempfile
import time
import types
import unittest
from pathlib import Path

from lolrec.replay import Library
from lolrec.server import _batch
from lolrec.settings import Settings

MB = 1000 * 1000


class StorageLimit(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.lib = Library(Path(self.tmp.name))
        now = time.time()
        # name, MB, kind, age in days
        for i, (name, mb, kind, age) in enumerate([("old clip", 1, "kill", 5), ("old game", 6, "game", 4),
                                                   ("reel", 2, "reel", 3), ("new clip", 1, "kill", 1),
                                                   ("fav clip", 3, "kill", 6)]):
            p = Path(self.tmp.name) / f"{name}.mp4"
            p.write_bytes(b"\0" * (mb * MB))
            os.utime(p, (now - age * 86400, now - age * 86400))
            self.lib.add(p, title=name, kind=kind)
        self.lib.set_meta("fav clip.mp4", fav=True)

    def tearDown(self):
        self.tmp.cleanup()

    def left(self):
        return sorted(p.stem for p in Path(self.tmp.name).glob("*.mp4"))

    def test_over_limit_deletes_nothing(self):
        self.assertEqual(self.lib.over_limit(10 * MB), 3 * MB)
        self.assertEqual(self.lib.over_limit(0), 0)
        self.assertEqual(len(self.left()), 5)

    def test_oldest_first(self):
        self.assertEqual(self.lib.enforce_limit(10 * MB, "oldest"), 0)
        self.assertEqual(self.left(), ["fav clip", "new clip", "reel"])  # old clip, then old game

    def test_biggest_first(self):
        self.assertEqual(self.lib.enforce_limit(10 * MB, "biggest"), 0)
        self.assertEqual(self.left(), ["fav clip", "new clip", "old clip", "reel"])

    def test_clips_only_keeps_games_and_reels(self):
        over = self.lib.enforce_limit(10 * MB, "oldest", clips_only=True)
        self.assertEqual(self.left(), ["fav clip", "old game", "reel"])
        self.assertEqual(over, 1 * MB)  # still over: only favorites, games and reels left

    def test_keep_protects_the_video_just_saved(self):
        self.lib.enforce_limit(10 * MB, "biggest", keep={"old game.mp4"})
        self.assertIn("old game", self.left())
        self.assertIn("fav clip", self.left())


class EditorKeysSetting(unittest.TestCase):
    def test_only_small_json_maps_are_kept(self):
        with tempfile.TemporaryDirectory() as d:
            s = Settings(Path(d) / "settings.json")
            self.assertEqual(s.update({"editor_keys": '{"play": "k", "del": ""}'}), {"editor_keys": '{"play": "k", "del": ""}'})
            for bad in ("nope", "[1]", '{"play": 5}', '{"play": "' + "x" * 30 + '"}'):
                self.assertEqual(s.update({"editor_keys": bad}), {}, bad)
            self.assertEqual(s.update({"storage_full": "biggest"}), {"storage_full": "biggest"})
            self.assertEqual(s.update({"storage_full": "everything"}), {})


class Batch(unittest.TestCase):
    def test_batch_values(self):
        self.assertEqual(_batch([2, 5]), (2, 5))
        for bad in (None, [0, 5], [6, 5], [1], [1.0, 2], [True, 2], "1/2", [1, 9999]):
            self.assertIsNone(_batch(bad), bad)


if __name__ == "__main__":
    unittest.main()


class GameSizeEstimate(unittest.TestCase):
    def engine(self, items, quality="standard", fps=30):
        from lolrec.engine import Engine
        e = Engine.__new__(Engine)
        e.library = types.SimpleNamespace(items=lambda: items)
        e.settings = {"quality": quality, "fps": fps}
        return e

    def test_measured_from_recent_full_games(self):
        items = [{"kind": "game", "duration": 1200, "size": 3_600_000_000, "created": 2},
                 {"kind": "game", "duration": 1800, "size": 5_400_000_000, "created": 1},
                 {"kind": "game", "duration": 60, "size": 1, "created": 3},  # a remake: too short to count
                 {"kind": "kill", "duration": 20, "size": 50_000_000, "created": 4}]
        r = self.engine(items).game_size_estimate()
        self.assertEqual((r["measured"], r["seconds"], r["bytes"]), (2, 1500, 4_500_000_000))

    def test_guess_before_any_games(self):
        r = self.engine([], "high", 60).game_size_estimate()
        self.assertEqual((r["measured"], r["seconds"]), (0, 1800))
        self.assertAlmostEqual(r["bytes"] / 1024**3, 2.0 * 1.6 * 1800 / 1024, places=2)
