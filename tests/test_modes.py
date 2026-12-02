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

    def run_window(self, meta, full=True, auto=True, **opts):
        e = object.__new__(Engine)
        e.settings = settings({"rec_full": full, "rec_clips": True, "rec_auto": auto, "sensitivity": "balanced", **opts})
        e.session = types.SimpleNamespace(mode="editor" if full else "clips")
        marks, files = [], []
        e._add_moment = lambda a, b, m: marks.append(m["kind"])
        e._save_auto = lambda a, b, m: files.append(m["kind"])
        e._on_window(0, 10, {"kind": "kill", "score": 0, "force": False, **meta})
        return marks, files

    def test_full_and_smart_clipper_together(self):
        self.assertEqual(self.run_window({"score": 6}), (["kill"], ["kill"]))

    def test_quiet_moment_only_marked(self):
        self.assertEqual(self.run_window({"score": 1}), (["kill"], []))

    def test_deaths_marked_but_saved_only_when_asked(self):
        death = {"kind": "death", "score": 2, "force": True}
        self.assertEqual(self.run_window(death), (["death"], []))
        self.assertEqual(self.run_window(death, clip_deaths=True), (["death"], ["death"]))

    def test_full_game_only(self):
        self.assertEqual(self.run_window({"score": 9}, auto=False), (["kill"], []))

    def test_only_kills(self):
        only = dict(clip_kills=True, clip_fights=False, clip_objectives=False, clip_escapes=False)
        self.assertEqual(self.run_window({"score": 9, "kinds": ["kill"]}, **only), (["kill"], ["kill"]))
        # a teamfight where you got kills counts; one without your kills, or a Baron, doesn't
        self.assertEqual(self.run_window({"kind": "fight", "score": 9, "kinds": ["fight", "kill"]}, **only)[1], ["fight"])
        self.assertEqual(self.run_window({"kind": "fight", "score": 9, "kinds": ["fight"]}, **only), (["fight"], []))
        self.assertEqual(self.run_window({"kind": "objective", "score": 9, "kinds": ["objective"]}, **only), (["objective"], []))

    def test_smart_clipper_only(self):
        self.assertEqual(self.run_window({"score": 9}, full=False), ([], ["kill"]))


if __name__ == "__main__":
    unittest.main()
