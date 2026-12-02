import unittest
from unittest import mock

from lolrec import lcu


class RankTest(unittest.TestCase):
    def rank(self, entry, group="solo"):
        with mock.patch.object(lcu, "_get", return_value={"queueMap": {"RANKED_SOLO_5x5": entry}}):
            return lcu.current_rank(group)

    def test_reads_tier_division_and_lp(self):
        r = self.rank({"tier": "GOLD", "division": "II", "leaguePoints": 45})
        self.assertEqual(r, {"tier": "Gold", "division": "II", "lp": 45})
        self.assertEqual(lcu.rank_text(r), "GOLD II  ·  45 LP")

    def test_apex_tiers_have_no_division(self):
        r = self.rank({"tier": "MASTER", "division": "NA", "leaguePoints": 120})
        self.assertEqual(lcu.rank_text(r), "MASTER  ·  120 LP")

    def test_unranked_and_other_queues_give_nothing(self):
        self.assertIsNone(self.rank({"tier": "NONE", "division": "NA"}))
        self.assertIsNone(self.rank({"tier": "GOLD", "division": "I"}, group="flex"))
        self.assertIsNone(self.rank({"tier": "GOLD"}, group="aram"))
        self.assertEqual(lcu.rank_text(None), "")


if __name__ == "__main__":
    unittest.main()
