"""The same attacks as test_security.py, against a running CLIPCO (the Rust app) instead of the Python server.

Start a test copy on its own port, with its own data folders and a videos folder whose parent holds a
file named secret.txt, then:

    set CLIPCO_LIVE_PORT=47390
    set CLIPCO_LIVE_SECRET=<path of that secret.txt>
    python -m unittest tests.test_security_live -v

Skipped when CLIPCO_LIVE_PORT isn't set (so it never touches the CLIPCO you use).
"""

import http.client
import json
import os
import unittest
from pathlib import Path

PORT = int(os.environ.get("CLIPCO_LIVE_PORT", "0"))
SECRET = Path(os.environ.get("CLIPCO_LIVE_SECRET", "secret.txt"))


@unittest.skipUnless(PORT, "set CLIPCO_LIVE_PORT to a running test copy of CLIPCO")
class LiveServerSecurity(unittest.TestCase):
    def req(self, method, path, body=None, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=10)
        h = {"Host": f"127.0.0.1:{PORT}", **(headers or {})}
        c.request(method, path, body=body, headers=h)
        r = c.getresponse()
        data = r.read()
        c.close()
        return r.status, data

    def post(self, path, body, headers=None):
        return self.req("POST", path, body=json.dumps(body).encode(),
                        headers={"X-LolRec": "1", "Content-Type": "application/json", **(headers or {})})

    def alive(self):
        self.assertEqual(self.req("GET", "/api/state")[0], 200)

    def test_page_loads_for_the_app(self):
        self.assertEqual(self.req("GET", "/")[0], 200)
        self.assertEqual(self.req("GET", "/api/state", headers={"Sec-Fetch-Site": "same-origin"})[0], 200)

    def test_other_websites_are_refused(self):
        for site in ("cross-site", "same-site"):
            for path in ("/api/state", "/api/clips", "/"):
                self.assertEqual(self.req("GET", path, headers={"Sec-Fetch-Site": site})[0], 403, (site, path))

    def test_dns_rebinding_and_lookalike_hosts_are_refused(self):
        for host in ("evil.example", f"evil.example:{PORT}", f"127.0.0.1.evil.example:{PORT}",
                     f"localhost.evil.example:{PORT}", "127.0.0.1", f"127.0.0.1:{PORT + 1}", ""):
            self.assertEqual(self.req("GET", "/api/state", headers={"Host": host})[0], 403, host)

    def test_actions_need_the_custom_header(self):
        for path in ("/api/quit", "/api/clip/delete", "/api/settings", "/api/highlights", "/api/music/remove",
                     "/api/open-profile", "/api/clip/upload", "/api/update/install"):
            self.assertEqual(self.req("POST", path, body=b"{}")[0], 403, path)
            self.assertEqual(self.post(path, {}, {"Sec-Fetch-Site": "cross-site"})[0], 403, path)
            self.assertEqual(self.post(path, {}, {"Sec-Fetch-Site": "same-site"})[0], 403, path)
        self.alive()  # /api/quit didn't quit it

    def test_oversized_body_is_refused(self):
        status, _ = self.req("POST", "/api/settings", body=b"x" * 2_000_000,
                             headers={"X-LolRec": "1", "Content-Type": "application/json"})
        self.assertEqual(status, 413)
        self.alive()

    def test_paths_cannot_escape(self):
        secret = SECRET.read_bytes()
        for path in ("/media/..%2Fsecret.txt", "/media/../secret.txt", "/media/..%5Csecret.txt", "/thumb/..%2F..%2Fsecret.txt",
                     "/frame/../../secret/1.jpg", "/ddragon/item/..%2F1", "/music/user:..%2F..%2Fsecret.txt",
                     "/music/user:..", "/music/..%2Fsecret.txt", "/music/user:C:%5CWindows%5Cwin.ini",
                     "/splash/..%2F..%2Fsecret/0.jpg", "/splash/Ahri/..%2F1.jpg", "/skins/..%2F..%2Fsecret.txt",
                     "/media/..", "/media/.", "/thumb/..", "/media/C:%5CWindows%5Cwin.ini", "/ui/..%2F..%2FCargo.toml",
                     "/media/%2E%2E%2Fsecret.txt"):
            status, data = self.req("GET", path)
            self.assertNotIn(secret, data, path)
            self.assertNotIn(b"[fonts]", data, path)  # win.ini
            self.assertNotIn(b"[package]", data, path)  # Cargo.toml
            self.assertNotEqual(status // 100, 5, path)

    def test_deletes_cannot_reach_outside_their_folders(self):
        for path, body in (("/api/music/remove", {"id": "user:../secret.txt"}), ("/api/music/remove", {"id": "user:.."}),
                           ("/api/music/remove", {"id": "../../secret.txt"}), ("/api/clip/delete", {"id": "../secret.txt"}),
                           ("/api/clip/delete", {"id": ".."}), ("/api/clip/delete", {"id": "..\\secret.txt"}),
                           ("/api/clip/delete", {"id": str(SECRET)})):
            status, _ = self.post(path, body)
            self.assertNotEqual(status // 100, 5, (path, body))
            self.assertTrue(SECRET.exists(), (path, body))

    def test_profile_links_only_open_op_gg(self):
        for body in ({"name": "x", "tag": "", "region": "sg"}, {"name": "a", "tag": "b", "region": "javascript:"},
                     {"url": "https://evil.example"}):
            status, data = self.post("/api/open-profile", body)
            self.assertEqual(status, 200, body)
            self.assertFalse(json.loads(data).get("ok"), body)

    def test_hostile_values_dont_break_the_server(self):
        for body in ({"game": "x", "ranges": [[float("nan"), float("inf")]], "vertical": float("nan"),
                      "music": {"id": "rise", "at": float("inf"), "start": -1e308}},
                     {"game": "x", "ranges": "nope", "intro": "yes"}, {"game": ["x"]}, {"game": "../../x"}):
            raw = json.dumps(body).encode()
            status, _ = self.req("POST", "/api/highlights", body=raw, headers={"X-LolRec": "1"})
            self.assertNotEqual(status // 100, 5, body)
        for raw in (b"{", b"[]", b"null", bytes([255, 254])):
            status, _ = self.req("POST", "/api/settings", body=raw, headers={"X-LolRec": "1"})
            self.assertNotEqual(status // 100, 5, raw)
        for path in ("/frame/x/inf.jpg", "/frame/x/nan.jpg", "/frame/x/1e999.jpg", "/splash/Ahri/99999999999999999999.jpg"):
            self.assertNotEqual(self.req("GET", path)[0] // 100, 5, path)
        self.alive()

    def test_settings_reject_bad_values(self):
        before = json.loads(self.req("GET", "/api/settings")[1])["settings"]["output_dir"]
        for bad in (5, "videos", r"..\x", ["C:\\"], None):
            self.post("/api/settings", {"output_dir": bad})
        self.post("/api/settings", {"mode": "nonsense", "region": "../../x", "pre_seconds": 10_000})
        status, data = self.req("GET", "/api/settings")
        s = json.loads(data)["settings"]
        self.assertEqual(s["output_dir"], before)
        self.assertNotEqual(s.get("mode"), "nonsense")
        self.assertNotEqual(s.get("region"), "../../x")
        self.assertLessEqual(s.get("pre_seconds", 0), 60)


if __name__ == "__main__":
    unittest.main()
