"""Security tests for the local API server, the updater and op.gg links."""

import http.client
import json
import os
import tempfile
import threading
import unittest
from pathlib import Path

os.environ.setdefault("LOLREC_PORT", "47398")  # never collide with a running Cicora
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


    def post(self, path, body, headers=None):
        return self.req("POST", path, body=json.dumps(body).encode(),
                        headers={"X-LolRec": "1", "Content-Type": "application/json", **(headers or {})})

    def test_new_endpoints_refuse_other_websites(self):
        for path in ("/api/rank", "/api/loudness", "/api/highlights", "/api/music/remove", "/api/game/skin",
                     "/api/clip/delete", "/api/quit"):
            self.assertEqual(self.req("POST", path, body=b"{}")[0], 403, path)  # no custom header
            self.assertEqual(self.post(path, {}, {"Sec-Fetch-Site": "cross-site"})[0], 403, path)
            self.assertEqual(self.post(path, {}, {"Sec-Fetch-Site": "same-site"})[0], 403, path)
        self.assertFalse(self.quit.is_set())

    def test_lookalike_hosts_are_refused(self):
        for host in (f"127.0.0.1.evil.example:{PORT}", f"localhost.evil.example:{PORT}", "127.0.0.1",
                     f"127.0.0.1:{PORT + 1}", ""):
            self.assertEqual(self.req("GET", "/api/state", headers={"Host": host})[0], 403, host)

    def test_music_and_art_paths_cannot_escape(self):
        for path in ("/music/user:..%2F..%2Fsecret.txt", "/music/user:..", "/music/user:.", "/music/..%2Fsecret.txt",
                     "/music/user:C:%5CWindows%5Cwin.ini", "/splash/..%2F..%2Fsecret/0.jpg", "/splash/Ahri/..%2F1.jpg",
                     "/skins/..%2F..%2Fsecret.txt", "/media/..", "/media/.", "/thumb/..", "/ddragon/champion/..%2F..%2Fx"):
            status, data = self.req("GET", path)
            self.assertNotIn(b"not for you", data, path)
            self.assertIn(status, (200, 403, 404), path)  # /skins/ answers [] for unknown champions
            if status == 200:
                self.assertEqual(data.strip(), b"[]", path)

    def test_deletes_cannot_reach_outside_their_folders(self):
        victim = self.engine.settings.output_dir.parent / "secret.txt"
        for path, body in (("/api/music/remove", {"id": "user:../secret.txt"}), ("/api/music/remove", {"id": "user:.."}),
                           ("/api/music/remove", {"id": "../../secret.txt"}), ("/api/clip/delete", {"id": "../secret.txt"}),
                           ("/api/clip/delete", {"id": ".."})):
            status, _ = self.post(path, body)
            self.assertIn(status, (200, 400, 404), path)
            self.assertTrue(victim.exists(), (path, body))
        self.assertTrue(self.engine.settings.output_dir.is_dir())

    def test_hostile_numbers_dont_break_the_server(self):
        for body in ({"game": "x", "ranges": [[float("nan"), float("inf")]], "vertical": float("nan"),
                      "music": {"id": "rise", "at": float("inf"), "start": -1e308}},
                     {"game": "x", "ranges": "nope", "intro": "yes"}, {"game": ["x"]}):
            raw = json.dumps(body).encode()  # Python writes NaN/Infinity, which json.loads accepts
            status, data = self.req("POST", "/api/highlights", body=raw, headers={"X-LolRec": "1"})
            self.assertEqual(status, 200, body)
            self.assertFalse(json.loads(data)["ok"])
        for path in ("/frame/x/inf.jpg", "/frame/x/nan.jpg", "/frame/x/1e999.jpg", "/splash/Ahri/99999999999999999999.jpg"):
            self.assertIn(self.req("GET", path)[0], (200, 404), path)
        status, data = self.post("/api/loudness", {"game": "x", "ranges": [["a", None]]})
        self.assertEqual((status, json.loads(data)), (200, {"db": None}))
        status, data = self.post("/api/rank", {"game": "../../x"})
        self.assertEqual((status, json.loads(data)), (200, {"rank": None}))

    def test_server_survives_broken_requests(self):
        for raw in (b"{", b"[]", b"null", bytes([255, 254])):
            status, _ = self.req("POST", "/api/moments", body=raw, headers={"X-LolRec": "1"})
            self.assertIn(status, (200, 400), raw)
        self.assertEqual(self.req("GET", "/api/ping")[0], 200)


class LinksAndUpdates(unittest.TestCase):
    def test_opgg_urls(self):
        self.assertEqual(riot.opgg_url("sg", "Some Player", "TAG1"),
                         "https://op.gg/lol/summoners/sg/Some%20Player-TAG1")
        self.assertEqual(riot.opgg_url("euw", "a/b?c", "#1"),
                         "https://op.gg/lol/summoners/euw/a%2Fb%3Fc-%231")
        self.assertIsNone(riot.opgg_url("javascript:", "a", "b"))
        self.assertEqual(riot.PLATFORMS["SG2"], "sg")

    def test_updates_only_from_github(self):
        self.assertTrue(updater._trusted("https://github.com/o/r/releases/download/v1/Cicora-Setup-1.exe"))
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
