"""The Smart clipper's video: tighter cuts, length target, beat sync, and learning what you like.
Run:  python -m unittest discover tests"""

import tempfile
import unittest
from pathlib import Path

from lolrec import smart
from lolrec.smart import Part, Taste


def part(length=20.0, key=15.0, score=5.0, at=0.0, manual=False, before=0.0, after=0.0):
    return Part(Path("x.mp4"), 0.0, length, key, score, "kill", ["kill"], manual, at, before, after)


class Tighten(unittest.TestCase):
    def test_trims_to_the_loud_part(self):
        # 20 s: quiet, then loud from 9 s to 17 s, quiet again; the key second is 13 s
        curve = [-50.0] * 90 + [-20.0] * 80 + [-50.0] * 30
        a, b = smart.tighten(curve, 13.0, 20.0)
        self.assertAlmostEqual(a, 5.0, delta=0.2)   # 4 s lead-in before the action
        self.assertAlmostEqual(b, 19.0, delta=0.2)  # 2 s after it
        self.assertLessEqual(a, 13 - 6)
        self.assertGreaterEqual(b, 13 + 3)

    def test_never_more_than_half_the_build_up(self):
        curve = [-50.0] * 280 + [-20.0] * 20 + [-50.0] * 50   # 35 s, loud only right at the play (28 s)
        a, b = smart.tighten(curve, 28.0, 35.0)
        self.assertLessEqual(a, 14.0)

    def test_quiet_game_keeps_the_play(self):
        a, b = smart.tighten([-60.0] * 200, 15.0, 20.0)
        self.assertLessEqual(a, 9.0)
        self.assertGreaterEqual(b, 18.0)
        self.assertGreaterEqual(b - a, 8.0)

    def test_short_curve_is_left_alone(self):
        self.assertEqual(smart.tighten([-20.0] * 5, 1.0, 20.0), (0.0, 20.0))


class DeadScreens(unittest.TestCase):
    def test_flags_shop_death_and_menus(self):
        normal = (85.0, 23.0, 33.0)
        rows = [(90, 22, 35), (35, 12, 8), (69, 11, 13), (52, 26, 31), (100, 30, 40), (60, 22, 9)]
        self.assertEqual(smart.dead_flags(rows, normal), [False, True, True, False, False, True])

    def test_default_length_is_two_minutes(self):
        from lolrec.settings import DEFAULTS
        self.assertEqual(DEFAULTS["smart_length"], 120)
        self.assertFalse(DEFAULTS["smart_assists"])


class Length(unittest.TestCase):
    def test_keeps_the_best_and_your_own_clips_in_order(self):
        parts = [part(20, score=2, at=1), part(20, score=9, at=2), part(20, score=1, at=3, manual=True),
                 part(20, score=7, at=4)]
        out = smart.fit_length(parts, 60)
        self.assertEqual([p.at for p in out], [2, 3, 4])  # yours (1) + the two best, in game order
        self.assertIs(smart.fit_length(parts, 0), parts)  # no limit


class Beat(unittest.TestCase):
    def test_drops_found(self):
        peaks = ([0.05] * 50 * 4 + [0.9] * 50 * 4) * 3  # quiet 4 s, loud 4 s, three times
        drops = smart.song_drops(peaks)  # strongest first
        self.assertEqual(sorted(round(d) for d in drops[:3]), [4, 12, 20])

    def test_cuts_land_on_drops(self):
        drops = [3.0, 13.0, 21.0, 33.0, 41.0]
        parts = [part(9.5, key=6, after=10, before=5), part(8.5, key=5, after=10, before=5),
                 part(11, key=7, after=10, before=5)]
        d0, hits = smart.beat_sync(parts, drops, card=3.0)
        self.assertGreaterEqual(hits, 2)
        t, ends = 3.0, []
        for p in parts:
            t += p.length
            ends.append(round(t - 3.0 + d0, 2))  # where each cut falls in the song
        self.assertGreaterEqual(sum(any(abs(e - d) < 0.05 for d in drops) for e in ends), hits)
        for p in parts:  # the play itself is never cut
            self.assertGreaterEqual(p.key, 0)
            self.assertLessEqual(p.key + 2, p.length + 1e-6)


class Learn(unittest.TestCase):
    def test_likes_and_dislikes(self):
        t = Taste(Path(tempfile.mkdtemp()) / "taste.json")
        self.assertEqual(t.factor("kill"), 1.0)
        for _ in range(6):
            t.note("objective", +1)
            t.note("escape", -1)
        self.assertGreater(t.factor("objective"), 1.2)
        self.assertLess(t.factor("escape"), 0.8)
        self.assertLessEqual(t.factor("objective"), 1.6)
        self.assertGreaterEqual(t.factor(["escape", "objective"]), t.factor("objective"))  # the best of them
        t2 = Taste(t.path)  # remembered
        self.assertEqual(t2.factor("objective"), t.factor("objective"))
        t.reset()
        self.assertEqual(t.factor("objective"), 1.0)


if __name__ == "__main__":
    unittest.main()


class KeepModelTests(unittest.TestCase):
    def test_learns_your_taste(self):
        import random
        random.seed(3)
        t = Taste(Path(tempfile.mkdtemp()) / "taste.json")
        self.assertIsNone(t.keep_chance({"kind": "kill", "score": 5}))  # not enough examples yet
        for i in range(40):  # you keep objectives and busy fights, delete quiet escapes
            kind = random.choice(["objective", "escape", "fight"])
            motion = random.random()
            liked = kind == "objective" or (kind == "fight" and motion > .5)
            t.add_example({"kind": kind, "score": random.uniform(3, 10), "duration": 20,
                           "vis": {"motion": motion, "flash": 0.05, "color": 0.15}}, +1 if liked else -1, key=str(i))
        t.retrain()
        info = t.model_info()
        self.assertTrue(info["trained"])
        self.assertEqual(info["examples"], 40)
        obj = t.keep_chance({"kind": "objective", "score": 5, "duration": 20})
        esc = t.keep_chance({"kind": "escape", "score": 5, "duration": 20})
        self.assertGreater(obj, 0.6)
        self.assertLess(esc, 0.4)
        busy = t.keep_chance({"kind": "fight", "score": 5, "duration": 20, "vis": {"motion": .9, "flash": .05, "color": .15}})
        calm = t.keep_chance({"kind": "fight", "score": 5, "duration": 20, "vis": {"motion": .1, "flash": .05, "color": .15}})
        self.assertGreater(busy, calm)

    def test_latest_opinion_wins_and_remembered(self):
        p = Path(tempfile.mkdtemp()) / "taste.json"
        t = Taste(p)
        t.add_example({"kind": "kill", "score": 5}, +1, key="clip.mp4")
        t.add_example({"kind": "kill", "score": 5}, -1, key="clip.mp4")
        self.assertEqual(Taste(p).model_info()["examples"], 1)
        self.assertEqual(Taste(p).model_info()["liked"], 0)
