#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Offline stage check with an extracted Web SDK. No browser, TV or guest."""
import argparse
import os
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import fonts


class BrowserFonts(unittest.TestCase):
    sdk = Path("sysroot")

    def test_cpu_viewer_keeps_its_two_faces_and_session_cache(self):
        with tempfile.TemporaryDirectory() as folder:
            ui = Path(folder)
            fonts.stage(self.sdk, ui, window=False)
            self.assertEqual({f.name for f in (ui / fonts.FONTS).iterdir()}, fonts.BASIC)
            self.assertFalse((ui / fonts.CACHE.parent).exists())
            self.assertEqual((ui / "fonts.conf").read_bytes(),
                             (fonts.HERE / "runtime/fonts-basic.conf").read_bytes())

    def test_only_a_current_arm_cache_avoids_scanning_the_fonts(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            ui = root / "foreground"
            (ui / "usr").mkdir(parents=True)
            # Stage just the fonts. The SDK supplies the same ARM libraries.
            (ui / "usr/lib").symlink_to(self.sdk.resolve() / "usr/lib")
            fonts.stage(self.sdk, ui, window=True)
            directory = ui / fonts.FONTS
            self.assertEqual({f.name for f in directory.iterdir()}, fonts.FACES)
            cache = ui / fonts.CACHE
            self.assertEqual(list(cache.parent.iterdir()), [cache])
            probe = root / "fontcheck"
            fonts.build_probe(self.sdk, probe)

            # The packaging check must reject a stale directory even if its
            # seconds still match, and catch damage before Fontconfig repairs it.
            original = cache.read_bytes()
            stamp = fonts.MTIME_NS
            os.utime(directory, ns=(stamp, stamp + 1))
            with self.assertRaisesRegex(ValueError, "timestamp"):
                fonts.verify(ui, probe)
            os.utime(directory, ns=(stamp, stamp))
            cache.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
            with self.assertRaisesRegex(ValueError, "wrong ARM"):
                fonts.verify(ui, probe)
            cache.write_bytes(original)

            # A new ARM process should really rescan on a one-second change.
            os.utime(directory, ns=(stamp, stamp + 1_000_000_000))
            opened = fonts.initialize(ui, probe)
            self.assertEqual({p.name for p in opened if p.suffix == ".ttf"}, fonts.FACES)
            os.utime(directory, ns=(stamp, stamp))
            cache.write_bytes(original)
            fonts.verify(ui, probe)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, default=BrowserFonts.sdk)
    BrowserFonts.sdk = parser.parse_args().sdk
    unittest.main(argv=[sys.argv[0]])
