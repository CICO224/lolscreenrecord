"""Stable and beta update channels, and the first-run question.
Run:  python -m unittest discover tests"""

import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from lolrec import settings as settings_mod
from lolrec import updater
from lolrec.settings import Settings


def settings(stored=None):
    p = Path(tempfile.mkdtemp()) / "settings.json"
    if stored is not None:
        p.write_text(json.dumps(stored))
    return Settings(p)


def release(tag, pre=False, assets=True):
    return {"tag_name": tag, "prerelease": pre, "draft": False, "body": "",
            "assets": [{"name": f"CLIPCO-Setup-{tag.lstrip('v')}.exe", "digest": "sha256:ab",
                        "browser_download_url": f"https://github.com/o/r/releases/download/{tag}/x.exe"}] if assets else []}


def fake_feed(data):
    return mock.patch.object(updater.urllib.request, "urlopen",
                             lambda req, timeout=0: io.BytesIO(json.dumps(data).encode()))


class Versions(unittest.TestCase):
    def test_betas_come_before_their_release(self):
        order = ["1.19.0", "1.20.0-beta.1", "1.20.0-beta.2", "1.20.0-beta.10", "1.20.0", "1.20.1"]
        self.assertEqual(sorted(order, key=updater._ver), order)
        self.assertTrue(updater.is_beta("1.20.0-beta.1"))
        self.assertFalse(updater.is_beta("1.20.0"))


class Channels(unittest.TestCase):
    def setUp(self):
        p = mock.patch.object(updater, "UPDATE_REPO", "o/r"); p.start(); self.addCleanup(p.stop)

    def check(self, current, channel, data):
        with mock.patch.object(updater, "__version__", current), fake_feed(data):
            return updater.check(channel)

    def test_stable_never_offers_a_beta(self):
        feed = [release("v1.20.0-beta.1", pre=True), release("v1.19.0")]
        self.assertIsNone(self.check("1.19.0", "stable", feed))
        self.assertIn("/releases/latest", updater.feed_url("stable"))

    def test_beta_gets_the_newest_beta(self):
        feed = [release("v1.20.0-beta.2", pre=True), release("v1.20.0-beta.1", pre=True), release("v1.19.0")]
        up = self.check("1.19.0", "beta", feed)
        self.assertEqual((up["version"], up["beta"]), ("1.20.0-beta.2", True))
        self.assertIsNone(self.check("1.20.0-beta.2", "beta", feed))

    def test_beta_moves_on_to_the_release(self):
        feed = [release("v1.20.0"), release("v1.20.0-beta.2", pre=True)]
        self.assertEqual(self.check("1.20.0-beta.2", "beta", feed)["version"], "1.20.0")
        self.assertEqual(self.check("1.20.0-beta.2", "stable", release("v1.20.0"))["version"], "1.20.0")

    def test_a_release_still_building_is_skipped(self):
        feed = [release("v1.20.0-beta.3", pre=True, assets=False), release("v1.20.0-beta.2", pre=True)]
        self.assertEqual(self.check("1.19.0", "beta", feed)["version"], "1.20.0-beta.2")


class FirstRun(unittest.TestCase):
    def test_new_users_are_asked_existing_users_are_not(self):
        self.assertFalse(settings()["onboarded"])
        self.assertTrue(settings({"rec_full": True})["onboarded"])

    def test_a_beta_build_starts_on_the_beta_channel(self):
        import lolrec
        with mock.patch.object(lolrec, "__version__", "1.20.0-beta.1"):
            self.assertEqual(settings({"rec_full": True})["update_channel"], "beta")
            self.assertEqual(settings({"rec_full": True, "update_channel": "stable"})["update_channel"], "stable")
        with mock.patch.object(lolrec, "__version__", "1.20.0"):
            self.assertEqual(settings({"rec_full": True})["update_channel"], "stable")

    def test_a_beta_install_remembers_the_beta_channel(self):
        import lolrec
        p = Path(tempfile.mkdtemp()) / "settings.json"
        p.write_text(json.dumps({"rec_full": True}))
        with mock.patch.object(lolrec, "__version__", "1.20.0-beta.3"):
            Settings(p)
        with mock.patch.object(lolrec, "__version__", "1.20.0"):  # later, on the stable release
            self.assertEqual(Settings(p)["update_channel"], "beta")

    def test_channel_must_be_stable_or_beta(self):
        s = settings()
        before = s["update_channel"]
        s.update({"update_channel": "nightly"})
        self.assertEqual(s["update_channel"], before)
        self.assertIn("update_channel", settings_mod.CHOICES)


if __name__ == "__main__":
    unittest.main()
