"""Scenario tests for highlight detection.  Run:  python -m unittest discover tests"""

import time
import unittest

from lolrec.highlights import THRESHOLDS, Collector, Detector
from lolrec.settings import DEFAULTS

PLAYERS = [
    {"riotId": "Me#EUW", "riotIdGameName": "Me", "championName": "Ahri", "team": "ORDER"},
    {"riotId": "Ally#EUW", "riotIdGameName": "Ally", "championName": "Leona", "team": "ORDER"},
    {"riotId": "Ally2#EUW", "riotIdGameName": "Ally2", "championName": "Jinx", "team": "ORDER"},
    {"riotId": "Zed#KR", "riotIdGameName": "Zed", "championName": "Zed", "team": "CHAOS"},
    {"riotId": "Bob#EUW", "riotIdGameName": "Bob", "championName": "Kai'Sa", "team": "CHAOS"},
    {"riotId": "Carl#EUW", "riotIdGameName": "Carl", "championName": "Thresh", "team": "CHAOS"},
]


def kill(killer, victim, assisters=()):
    return {"EventName": "ChampionKill", "KillerName": killer, "VictimName": victim,
            "Assisters": list(assisters)}


class Scenario:
    def __init__(self, sensitivity="balanced", **opts):
        self.opts = {**DEFAULTS, **opts}
        self.det = Detector("Me#EUW", PLAYERS, self.opts)
        self.saved = []
        self.col = Collector(lambda a, b, meta: self.saved.append((a, b, meta)), pre=15, post=0.2,
                             threshold=THRESHOLDS[sensitivity], max_seconds=170,
                             merge_gap=0.3, fights=self.opts["clip_fights"])
        self.t = 1000.0

    def ev(self, event, dt=1.0):
        self.t += dt
        m = self.det.on_event(event, self.t)
        if m:
            self.col.add(m)
        return m

    def hp(self, ratio, dt=0.5):
        self.t += dt
        m = self.det.on_health(ratio, self.t)
        if m:
            self.col.add(m)

    def done(self):
        time.sleep(1.2)  # let the merge timer (0.3 s) fire, with room for a busy machine
        self.col.flush()
        return [meta for _, _, meta in self.saved]


class HighlightTests(unittest.TestCase):
    def test_solo_kill(self):
        s = Scenario()
        s.ev(kill("Me", "Zed"))
        clips = s.done()
        self.assertEqual([c["title"] for c in clips], ["Solo kill on Zed"])

    def test_plain_kill_filtered_in_best_mode(self):
        s = Scenario("best")
        s.ev(kill("Me", "Zed", ["Ally"]))
        self.assertEqual(s.done(), [])

    def test_unrelated_fight_ignored(self):
        s = Scenario("everything")
        s.ev(kill("Ally", "Zed"))
        s.ev(kill("Bob", "Ally2"))
        self.assertEqual(s.done(), [])

    def test_teamfight_with_ace(self):
        s = Scenario("best")
        s.ev(kill("Bob", "Ally2"), dt=0)                 # fight starts without you
        s.ev(kill("Ally", "Carl", ["Me"]), dt=0.05)      # your assist opens the window
        s.ev(kill("Me", "Bob", ["Ally"]), dt=0.05)
        s.ev(kill("Me", "Zed"), dt=0.05)
        s.ev({"EventName": "Multikill", "KillerName": "Me", "KillStreak": 2}, dt=0)
        s.ev({"EventName": "Ace", "Acer": "Me", "AcingTeam": "ORDER"}, dt=0.05)
        clips = s.done()
        self.assertEqual(len(clips), 1)
        self.assertEqual(clips[0]["title"], "Double kill · Teamfight won 3–1")
        self.assertIn("Ace", clips[0]["tags"])
        self.assertGreaterEqual(clips[0]["score"], 15)

    def test_fight_you_were_not_in_is_not_a_teamfight(self):
        s = Scenario("everything")
        s.ev({"EventName": "TurretKilled", "KillerName": "Me"}, dt=0)   # you take a tower
        s.ev(kill("Ally", "Carl", ["Ally2"]), dt=0.05)                  # a fight elsewhere
        s.ev(kill("Bob", "Ally2"), dt=0.05)
        s.ev(kill("Ally", "Zed"), dt=0.05)
        s.ev(kill("Ally", "Bob"), dt=0.05)
        s.ev({"EventName": "Ace", "Acer": "Ally", "AcingTeam": "ORDER"}, dt=0.05)
        clips = s.done()
        self.assertEqual(len(clips), 1)
        self.assertNotIn("fight", clips[0]["kinds"])
        self.assertFalse(any("Teamfight" in t or t == "Ace" for t in clips[0]["tags"]))

    def test_kill_then_later_death_are_separate_clips(self):
        s = Scenario("everything", clip_deaths=True)
        s.col.merge_gap = 30  # the window would still be open when you die
        s.ev(kill("Me", "Zed"))
        s.ev({"EventName": "Ace", "Acer": "Me", "AcingTeam": "ORDER"}, dt=0)
        s.ev(kill("Bob", "Me"), dt=10)
        s.col.flush()
        time.sleep(0.3)
        clips = sorted(s.saved, key=lambda c: c[0])
        self.assertEqual([c[2]["kinds"] for c in clips], [["fight", "kill"], ["death"]])
        self.assertLess(clips[0][0], clips[1][0])

    def test_death_in_a_teamfight_is_its_own_moment(self):
        s = Scenario("everything", clip_deaths=True)
        s.col.merge_gap = 30
        s.ev(kill("Bob", "Ally2"), dt=0)
        s.ev(kill("Ally", "Carl", ["Me"]), dt=0.5)
        s.ev(kill("Zed", "Me"), dt=0.5)                 # you die mid-fight
        s.ev(kill("Ally", "Zed"), dt=0.5)               # the fight goes on without you
        s.ev(kill("Ally", "Bob", ["Ally2"]), dt=0.5)
        s.col.flush()
        kinds = [c[2]["kinds"] for c in sorted(s.saved, key=lambda c: c[0])]
        self.assertIn(["death"], kinds)
        self.assertFalse(any("death" in k for k in kinds if k != ["death"]))

    def test_shutdown_uses_backlog_streak(self):
        s = Scenario("best")
        s.det.prime([kill("Zed", "Ally"), kill("Zed", "Ally2"), kill("Zed", "Ally")])
        s.ev(kill("Me", "Zed", ["Ally"]))
        clips = s.done()
        self.assertEqual(clips[0]["title"], "Shutdown on Zed")

    def test_outplay_at_low_hp(self):
        s = Scenario("best")
        s.hp(0.9)
        s.hp(0.12)
        s.ev(kill("Me", "Zed", ["Ally"]), dt=0.5)
        self.assertTrue(s.done()[0]["title"].startswith("Outplay on Zed"))

    def test_close_escape(self):
        s = Scenario()
        s.hp(0.8)
        s.hp(0.1)
        for _ in range(9):
            s.hp(0.1)
        clips = s.done()
        self.assertEqual([c["title"] for c in clips], ["Close escape"])

    def test_no_escape_when_you_die(self):
        s = Scenario()
        s.hp(0.8)
        s.hp(0.1)
        s.hp(0.0)
        for _ in range(9):
            s.hp(1.0)
        self.assertEqual(s.done(), [])

    def test_next_window_does_not_reuse_moments(self):
        s = Scenario()
        s.ev(kill("Me", "Zed"), dt=0)
        s.ev({"EventName": "Multikill", "KillerName": "Me", "KillStreak": 2}, dt=0)
        time.sleep(1.2)  # first clip saved
        s.hp(0.8, dt=1)
        s.hp(0.1, dt=0.5)
        for _ in range(9):
            s.hp(0.1)
        titles = [c["title"] for c in s.done()]
        self.assertEqual(titles, ["Double kill · Solo kill on Zed", "Close escape"])

    def test_dragon_steal(self):
        s = Scenario("best")
        s.ev({"EventName": "DragonKill", "KillerName": "Me", "Stolen": "True", "Assisters": []})
        self.assertEqual(s.done()[0]["title"], "Dragon steal")

    def test_death_only_with_toggle(self):
        self.assertEqual(Scenario().ev(kill("Zed", "Me")).involved, False)
        s = Scenario(clip_deaths=True)
        s.ev(kill("Zed", "Me"))
        self.assertEqual(s.done()[0]["kind"], "death")


if __name__ == "__main__":
    unittest.main()
