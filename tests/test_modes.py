"""Recording modes (Full game / Clips / Smart clipper, any mix) and editor defaults.
Run:  python -m unittest discover tests"""

import json
import tempfile
import types
import unittest
from pathlib import Path

from lolrec.engine import Engine
from lolrec.settings import Settings


def settings(stored=None):
    d = tempfile.mkdtemp()
    p = Path(d) / "settings.json"
    if stored is not None:
        p.write_text(json.dumps(stored))
    return Settings(p)


class ModeSettings(unittest.TestCase):
    def test_smart_clipper_starts_from_your_clip_choices(self):
        s = settings({"rec_full": True, "sensitivity": "best", "clip_kills": True, "clip_fights": False, "clip_deaths": True})
        self.assertEqual((s["smart_sensitivity"], s["smart_kills"], s["smart_fights"], s["smart_deaths"]), ("best", True, False, True))
        s.update({"smart_fights": True})
        self.assertFalse(s["clip_fights"])  # separate from now on

    def test_new_install_has_all_three_on(self):
        s = settings()
        self.assertTrue(s["rec_full"] and s["rec_clips"] and s["rec_auto"])
        self.assertEqual(s["mode"], "editor")

    def test_old_choices_carry_over(self):
        s = settings({"mode": "editor"})
        self.assertEqual((s["rec_full"], s["rec_clips"], s["rec_auto"]), (True, False, False))
        s = settings({"mode": "clips"})
        self.assertEqual((s["rec_full"], s["rec_clips"], s["rec_auto"]), (False, True, True))
        self.assertEqual(s["mode"], "clips")

    def test_at_least_one_stays_on(self):
        s = settings()
        s.update({"rec_full": False, "rec_clips": False})
        self.assertEqual(s["mode"], "clips")
        s.update({"rec_auto": False})
        self.assertTrue(s["rec_auto"])

    def test_editor_defaults_validated(self):
        s = settings()
        s.update({"editor_music_volume": 500, "editor_game_volume": -3, "editor_rank": 0})
        self.assertEqual((s["editor_music_volume"], s["editor_game_volume"], s["editor_rank"]), (100, 0, False))
        s.update({"editor_music": "x" * 300})
        self.assertEqual(s["editor_music"], "")


class Windows(unittest.TestCase):
    """What a finished highlight window turns into, per mode."""

    def engine(self, full=True, auto=True, **opts):
        e = object.__new__(Engine)
        e.settings = settings({"rec_full": full, "rec_clips": True, "rec_auto": auto, "sensitivity": "balanced", **opts})
        e.session = types.SimpleNamespace(mode="editor" if full else "clips")
        from lolrec.smart import Taste
        e.taste = Taste(Path(tempfile.mkdtemp()) / "taste.json")
        return e

    def run_window(self, meta, full=True, auto=True, clips=True, **opts):
        e = self.engine(full, auto, rec_clips=clips, **opts)
        marks, files, kept = [], [], []
        e._add_moment = lambda a, b, m: marks.append(m["kind"])
        e._save_auto = lambda a, b, m, smart=False: files.append((m["kind"], smart))
        e._smart_keep = lambda session, a, b, m: kept.append(m["kind"])
        e._on_window(0, 10, {"kind": "kill", "score": 0, "force": False, **meta})
        return marks, files, kept

    def test_full_game_marks_every_moment(self):
        self.assertEqual(self.run_window({"score": 1}, clips=False, auto=False), (["kill"], [], []))
        # the Smart clipper picks from the markers once the full game is saved: nothing kept aside
        self.assertEqual(self.run_window({"score": 9}, clips=False), (["kill"], [], []))

    def test_clips_saves_highlights_as_files(self):
        self.assertEqual(self.run_window({"score": 9}, full=False, auto=False), ([], [("kill", False)], []))
        self.assertEqual(self.run_window({"score": 1}, full=False, auto=False), ([], [], []))  # too quiet
        self.assertEqual(self.run_window({"score": 9}), (["kill"], [("kill", False)], []))  # full game too

    def test_smart_clipper_uses_the_clip_files_or_keeps_copies(self):
        self.assertEqual(self.run_window({"score": 9}, full=False), ([], [("kill", True)], []))
        self.assertEqual(self.run_window({"score": 9}, full=False, clips=False), ([], [], ["kill"]))

    def test_what_goes_in_the_video(self):
        e = self.engine()
        self.assertTrue(e._smart_wants({"kind": "manual", "score": None}))   # your own clips, always
        self.assertTrue(e._smart_wants({"kind": "kill", "score": 6, "kinds": ["kill"]}))
        self.assertFalse(e._smart_wants({"kind": "kill", "score": 1, "kinds": ["kill"]}))
        self.assertFalse(e._smart_wants({"kind": "death", "score": 2, "kinds": ["death"]}))
        self.assertTrue(self.engine(clip_deaths=True)._smart_wants({"kind": "death", "score": 2, "kinds": ["death"]}))

    def test_only_kills(self):
        e = self.engine(smart_kills=True, smart_fights=False, smart_objectives=False, smart_escapes=False)
        self.assertTrue(e._smart_wants({"kind": "kill", "score": 9, "kinds": ["kill"]}))
        self.assertTrue(e._smart_wants({"kind": "fight", "score": 9, "kinds": ["fight", "kill"]}))  # a fight you got kills in
        self.assertFalse(e._smart_wants({"kind": "fight", "score": 9, "kinds": ["fight"]}))
        self.assertFalse(e._smart_wants({"kind": "objective", "score": 9, "kinds": ["objective"]}))
        self.assertTrue(e._smart_wants({"kind": "manual", "score": None}))

    def test_clips_and_smart_clipper_pick_separately(self):
        # Clips: only kills, picky. Smart clipper: everything.
        opts = dict(clip_kills=True, clip_fights=False, clip_objectives=False, clip_escapes=False, sensitivity="best",
                    smart_sensitivity="everything", smart_kills=True, smart_fights=True, smart_objectives=True,
                    smart_escapes=True)
        baron = {"kind": "objective", "score": 4, "kinds": ["objective"]}
        kill = {"kind": "kill", "score": 3, "kinds": ["kill"]}
        triple = {"kind": "kill", "score": 9, "kinds": ["kill"]}
        self.assertEqual(self.run_window(baron, full=False, **opts), ([], [], ["objective"]))   # video only
        self.assertEqual(self.run_window(kill, full=False, **opts), ([], [], ["kill"]))         # not "best": video only
        self.assertEqual(self.run_window(triple, full=False, **opts), ([], [("kill", True)], []))  # a clip, in the video too
        e = self.engine(full=False, **opts)
        self.assertEqual(e._collect_threshold(False), 0.5)  # finds what the less picky one wants

    def test_video_settings_come_from_editor_defaults(self):
        e = self.engine(editor_music="rise", editor_music_volume=40, editor_game_volume=80, editor_rank=True)
        o = e._smart_settings({"queue_name": "Ranked Solo/Duo"})
        self.assertEqual((o["intro"], o["music"]["id"], o["music"]["volume"], o["music"]["game"], o["show_rank"]),
                         (True, "rise", 0.4, 0.8, True))
        self.assertFalse(e._smart_settings({"queue_name": "ARAM"})["show_rank"])
        self.assertIsNone(self.engine()._smart_settings({})["music"])


class CloseInGame(unittest.TestCase):
    def test_closes_the_window_when_asked(self):
        from unittest import mock
        import lolrec.app as app
        sent = []
        with mock.patch.object(app, "existing_window", return_value=1234),                 mock.patch("ctypes.windll.user32.PostMessageW", side_effect=lambda *a: sent.append(a)):
            Engine._close_window()
        self.assertEqual(sent, [(1234, 0x0010, 0, 0)])  # WM_CLOSE to CLIPCO's window
        with mock.patch.object(app, "existing_window", return_value=None),                 mock.patch("ctypes.windll.user32.PostMessageW", side_effect=lambda *a: sent.append(a)):
            Engine._close_window()
        self.assertEqual(len(sent), 1)  # no window open: nothing to do

    def test_defaults(self):
        s = settings()
        self.assertEqual((s["close_in_game"], s["window_gpu"]), (False, True))


if __name__ == "__main__":
    unittest.main()


class Usage(unittest.TestCase):
    def test_tree_counts_this_process_and_children(self):
        import os
        import subprocess
        import sys
        import time
        from lolrec.ffmpeg import TreeStats
        child = subprocess.Popen([sys.executable, "-c", "import time; x = bytearray(30 * 1024 * 1024); time.sleep(5)"])
        try:
            time.sleep(1.5)
            t = TreeStats()
            alone = t._private_ws(t._handle(os.getpid()))
            r = t.sample({"app": os.getpid(), "window": None})
            self.assertGreater(r["memory"], alone + 20)  # the child's 30 MB is counted too
            self.assertEqual(set(r["parts"]), {"app", "recorder", "window"})
        finally:
            child.kill()


class ClipProjects(unittest.TestCase):
    def test_videos_from_a_clip_belong_to_its_game(self):
        import tempfile
        from lolrec.replay import Library
        d = Path(tempfile.mkdtemp())
        (d / "clip.mp4").write_bytes(b"x")
        e = Engine.__new__(Engine)
        e.library, e.ffmpeg = Library(d), None
        e.library.add(d / "clip.mp4", title="Pentakill", kind="kill", duration=12, game="20261203-120000")
        key = e.clip_project("clip.mp4")
        g = next(x for x in e.library.games_all() if x["key"] == key)
        self.assertEqual((g["edit_of"], g["of_game"]), ("clip.mp4", "20261203-120000"))
