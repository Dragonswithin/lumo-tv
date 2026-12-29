#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check the private control against a second copy of the unmodified source."""
from hashlib import sha256
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import prepare


def files(folder):
    return {p.relative_to(folder).as_posix(): sha256(p.read_bytes()).digest()
            for p in folder.rglob("*") if p.is_file()}


class Baseline(unittest.TestCase):
    def test_only_five_sources_change(self):
        control = Path(os.environ["TMPDIR"]) / "menu-control"
        prepare.prepare(control)
        with self.assertRaises(SystemExit):
            prepare.prepare(control)
        with self.assertRaises(SystemExit):
            prepare.prepare(control.parent / "other")
        with TemporaryDirectory(dir=control.parent) as scratch:
            base = Path(scratch) / "original"
            prepare.restore(base)
            before, after = files(base), files(control)
            delta = {name for name in before.keys() | after.keys()
                     if before.get(name) != after.get(name)}
            self.assertEqual(delta, {"base/src/main.rs", "base/src/screen.rs", "base/src/screen/timing.rs",
                                     "base/src/tv.rs", "base/src/tv/talk.rs"})
            self.assertNotIn("base/src/graphics.rs", after)
            # Removing the two diagnostic insertions must recover the
            # original entry point exactly, including supervisor startup.
            main = (control / "base/src/main.rs").read_text()
            main = main.replace("       lumo-base graphics   read the running TV's display counters\n", "")
            left = main.index('    if arguments == ["graphics"] {')
            right = main.index("    let Ok(settings) = settings(&arguments) else {")
            self.assertEqual(main[:left] + main[right:], (base / "base/src/main.rs").read_text())
            (base / "base/src/screen.rs").write_bytes(b"drift")
            with self.assertRaises(SystemExit):
                prepare.overlay(base)
            with self.assertRaises(SystemExit):
                prepare.check_tree(base, prepare.BASELINE)
            self.assertFalse((base / "base/src/screen/timing.rs").exists())


if __name__ == "__main__":
    os.umask(0o077)
    unittest.main()
