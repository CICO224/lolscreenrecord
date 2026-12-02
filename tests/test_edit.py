"""Export sizing (needs FFmpeg; skipped where it isn't installed)."""

import shutil
import tempfile
import unittest
from pathlib import Path

from lolrec import edit
from lolrec.ffmpeg import CaptureConfig, find_ffmpeg, run_quiet

FFMPEG = find_ffmpeg() or shutil.which("ffmpeg")


@unittest.skipUnless(FFMPEG, "FFmpeg not installed")
class DiscordExport(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dir = Path(tempfile.mkdtemp())
        cls.src = cls.dir / "busy.mp4"
        # noisy, fast-changing picture: the hardest kind of video to squeeze
        run_quiet([FFMPEG, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                   "testsrc2=s=1280x720:r=60:d=20,noise=alls=40:allf=t", "-f", "lavfi", "-i",
                   "sine=f=300:d=20", "-shortest", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "12",
                   "-c:a", "aac", str(cls.src)], timeout=120)
        cls.cfg = CaptureConfig(ffmpeg=FFMPEG)

    def test_fits_under_a_tight_limit(self):
        out = self.dir / "small.mp4"
        self.assertTrue(edit.export_discord(self.cfg, self.src, out, 20, limit_mb=0.6))
        self.assertLessEqual(out.stat().st_size, 0.6 * 1000 * 1000)

    def test_too_long_says_so_and_leaves_nothing(self):
        out = self.dir / "long.mp4"
        with self.assertRaises(edit.TooLongForDiscord) as e:
            edit.export_discord(self.cfg, self.src, out, 20, limit_mb=0.05)
        self.assertGreater(e.exception.max_seconds, 0)
        self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
