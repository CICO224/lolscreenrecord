"""Security tests for the local API server, the updater and op.gg links."""

import http.client
import json
import os
import tempfile
import threading
import unittest
from pathlib import Path

os.environ.setdefault("LOLREC_PORT", "47398")  # never collide with a running CLIPCO
os.environ["APPDATA"] = os.environ["LOCALAPPDATA"] = tempfile.mkdtemp()  # isolated settings/data

from lolrec import riot, updater  # noqa: E402
from lolrec.engine import Engine  # noqa: E402
from lolrec.server import PORT, serve  # noqa: E402
from lolrec.settings import Settings  # noqa: E402


class ServerSecurity(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = Path(tempfile.mkdtemp())
        settings = Settings(tmp / "settings.json")
        settings.update({"output_dir": str(tmp / "videos")})
        (tmp / "videos").mkdir()
        (tmp / "videos" / "clip.mp4").write_bytes(b"\x00" * 16)
        (tmp / "secret.txt").write_text("not for you")
        cls.engine = Engine(settings)
        cls.quit = threading.Event()
        cls.server = serve(cls.engine, cls.quit.set)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()

    def req(self, method, path, body=None, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=5)
        h = {"Host": f"127.0.0.1:{PORT}", **(headers or {})}
        c.request(method, path, body=body, headers=h)
        r = c.getresponse()
        data = r.read()
        c.close()
        return r.status, data

    def test_page_and_media_load_for_the_app(self):
        self.assertEqual(self.req("GET", "/")[0], 200)
        self.assertEqual(self.req("GET", "/media/clip.mp4", headers={"Sec-Fetch-Site": "same-origin"})[0], 200)

    def test_other_websites_are_refused(self):
        for site in ("cross-site", "same-site"):
            self.assertEqual(self.req("GET", "/api/clips", headers={"Sec-Fetch-Site": site})[0], 403)
            self.assertEqual(self.req("GET", "/media/clip.mp4", headers={"Sec-Fetch-Site": site})[0], 403)

    def test_dns_rebinding_host_is_refused(self):
        self.assertEqual(self.req("GET", "/api/state", headers={"Host": "evil.example:47398"})[0], 403)

    def test_post_needs_custom_header(self):
        self.assertEqual(self.req("POST", "/api/quit", body=b"{}")[0], 403)
        self.assertFalse(self.quit.is_set())

    def test_oversized_body_is_refused(self):
        status, _ = self.req("POST", "/api/moments", body=b"x" * 2_000_000,
                             headers={"X-LolRec": "1", "Content-Type": "application/json"})
        self.assertEqual(status, 413)

    def test_path_traversal_is_blocked(self):
        for path in ("/media/..%2Fsecret.txt", "/media/../secret.txt", "/thumb/..%2F..%2Fsecret.txt",
                     "/ui/..%2F..%2Fsettings.py", "/frame/../../secret/1.jpg", "/ddragon/item/..%2F1"):
            status, data = self.req("GET", path)
            self.assertNotIn(b"not for you", data, path)
            self.assertIn(status, (403, 404), path)

    def test_profile_links_only_open_op_gg(self):
        status, data = self.req("POST", "/api/open-profile", headers={"X-LolRec": "1"},
                                body=json.dumps({"name": "x", "tag": "", "region": "sg"}).encode())
        self.assertEqual(json.loads(data)["ok"], False)  # incomplete -> nothing opened


class LinksAndUpdates(unittest.TestCase):
    def test_opgg_urls(self):
        self.assertEqual(riot.opgg_url("sg", "Some Player", "TAG1"),
                         "https://op.gg/lol/summoners/sg/Some%20Player-TAG1")
        self.assertEqual(riot.opgg_url("euw", "a/b?c", "#1"),
                         "https://op.gg/lol/summoners/euw/a%2Fb%3Fc-%231")
        self.assertIsNone(riot.opgg_url("javascript:", "a", "b"))
        self.assertEqual(riot.PLATFORMS["SG2"], "sg")

    def test_updates_only_from_github(self):
        self.assertTrue(updater._trusted("https://github.com/o/r/releases/download/v1/CLIPCO-Setup-1.exe"))
        self.assertTrue(updater._trusted("https://objects.githubusercontent.com/x"))
        for url in ("http://github.com/x", "https://github.com.evil.io/x", "https://evil.example/x",
                    "file:///C:/x.exe", "https://user@evil.example/github.com"):
            self.assertFalse(updater._trusted(url), url)

    def test_version_compare(self):
        self.assertGreater(updater._ver("1.10.0"), updater._ver("1.9.9"))


class SettingsMigration(unittest.TestCase):
    def test_old_modes_become_editor_and_bad_values_are_rejected(self):
        p = Path(tempfile.mkdtemp()) / "settings.json"
        p.write_text(json.dumps({"mode": "both"}))
        s = Settings(p)
        self.assertEqual(s["mode"], "editor")
        s.update({"mode": "nonsense", "region": "../../x", "pre_seconds": 10_000})
        self.assertEqual(s["mode"], "editor")
        self.assertEqual(s["region"], "auto")
        self.assertEqual(s["pre_seconds"], 60)


if __name__ == "__main__":
    unittest.main()
