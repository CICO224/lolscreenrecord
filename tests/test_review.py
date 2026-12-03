"""Review's timeline: kills and objectives logged during a game, and older games' from the League client.
Run:  python -m unittest discover tests"""

import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

from lolrec import lcu
from lolrec.engine import Engine
from lolrec.replay import Library


def engine():
    e = Engine.__new__(Engine)  # just the event-log parts, no capture or threads
    e.player = "Me#EUW"
    e.champions = {"me": "Ahri", "ally": "Lee Sin", "foe": "Zed", "foe2": "Jinx"}
    e._teams = {"me": "ORDER", "ally": "ORDER", "foe": "CHAOS", "foe2": "CHAOS"}
    e.game_events = []
    e.game_key = "20261203-120000"
    e._clock = (1000.0, 10.0)
    e.library = Library(Path(tempfile.mkdtemp()))
    return e


class LiveLog(unittest.TestCase):
    def test_kills_deaths_assists_and_objectives(self):
        e = engine()
        e._log_event({"EventName": "ChampionKill", "EventTime": 65.23, "KillerName": "Me", "VictimName": "Foe", "Assisters": []})
        e._log_event({"EventName": "ChampionKill", "EventTime": 90, "KillerName": "Foe2", "VictimName": "Me", "Assisters": ["Foe"]})
        e._log_event({"EventName": "ChampionKill", "EventTime": 95, "KillerName": "Ally", "VictimName": "Foe2", "Assisters": ["Me"]})
        e._log_event({"EventName": "DragonKill", "EventTime": 300, "KillerName": "Foe", "DragonType": "Fire", "Stolen": "True"})
        e._log_event({"EventName": "TurretKilled", "EventTime": 400, "TurretKilled": "Turret_T2_L_03_A", "KillerName": "Minion_T100"})
        e._log_event({"EventName": "Multikill", "EventTime": 96, "KillerName": "Me"})  # not a marker of its own
        ev = e.game_events
        self.assertEqual([x["type"] for x in ev], ["kill", "kill", "kill", "dragon", "tower"])
        self.assertEqual(ev[0], {"t": 65.2, "type": "kill", "team": "ORDER", "killer": "Ahri", "victim": "Zed", "vteam": "CHAOS", "me": "kill"})
        self.assertEqual((ev[1]["me"], ev[1]["team"], ev[1]["assists"]), ("death", "CHAOS", ["Zed"]))
        self.assertEqual(ev[2]["me"], "assist")
        self.assertEqual((ev[3]["team"], ev[3]["sub"], ev[3].get("stolen")), ("CHAOS", "Fire", True))
        self.assertEqual(ev[4]["team"], "ORDER")  # a red (T2) tower fell: blue scored it

    def test_saved_with_the_clock(self):
        e = engine()
        e._log_event({"EventName": "BaronKill", "EventTime": 1300, "KillerName": "Ally"})
        e._save_events()
        g = e.library.games_all()[0]
        self.assertEqual(g["clock0"], 990.0)
        self.assertEqual(g["events"][0]["type"], "baron")
        e.library.set_game(e.game_key, kills=1, video="x.mp4")
        self.assertNotIn("events", e.library.games()[0])  # /api/games stays small


class ClientTimeline(unittest.TestCase):
    def test_converts_the_match_history_timeline(self):
        info = {"participantIdentities": [{"participantId": 1, "player": {"gameName": "Me"}},
                                          {"participantId": 6, "player": {"gameName": "Foe"}}],
                "participants": [{"participantId": 1, "teamId": 100, "championId": 103},
                                 {"participantId": 6, "teamId": 200, "championId": 238}]}
        tl = {"frames": [{"events": [
            {"type": "CHAMPION_KILL", "timestamp": 61000, "killerId": 1, "victimId": 6, "assistingParticipantIds": []},
            {"type": "CHAMPION_KILL", "timestamp": 70000, "killerId": 6, "victimId": 1, "assistingParticipantIds": []},
            {"type": "ITEM_PURCHASED", "timestamp": 1000},
        ]}, {"events": [
            {"type": "ELITE_MONSTER_KILL", "timestamp": 600000, "killerId": 6, "killerTeamId": 200, "monsterType": "DRAGON", "monsterSubType": "FIRE_DRAGON"},
            {"type": "BUILDING_KILL", "timestamp": 700000, "killerId": 1, "teamId": 200, "buildingType": "TOWER_BUILDING"},
            {"type": "BUILDING_KILL", "timestamp": 900000, "killerId": 0, "teamId": 100, "buildingType": "INHIBITOR_BUILDING"},
        ]}]}
        names = {103: "Ahri", 238: "Zed"}
        with mock.patch.object(lcu, "_get", side_effect=lambda path, timeout=3: tl if "timelines" in path else info):
            r = lcu.game_timeline(42, names.get, "Me#EUW")
        ev = r["events"]
        self.assertEqual(r["me_team"], "ORDER")
        self.assertEqual([(x["type"], x["t"], x["team"], x.get("me")) for x in ev],
                         [("kill", 61.0, "ORDER", "kill"), ("kill", 70.0, "CHAOS", "death"), ("dragon", 600.0, "CHAOS", None),
                          ("tower", 700.0, "ORDER", None), ("inhib", 900.0, "CHAOS", None)])
        self.assertEqual(ev[2]["sub"], "Fire")

    def test_history_gives_the_game_id(self):
        games = {"k": {"started": 1000.0, "queue": 420}}
        found = lcu.match_history(games, [{"start": 990.0, "id": 77, "queue": 420}])
        self.assertEqual(found, {"k": {"game_id": 77}})


if __name__ == "__main__":
    unittest.main()
