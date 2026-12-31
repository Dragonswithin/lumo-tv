# SPDX-License-Identifier: GPL-2.0-or-later
"""The first pairing over Bluetooth stays out of every release.

It is behind the Cargo feature `bluetooth-setup` of Base and Phone Control. This checks
that nothing here turns the feature on for a package, that everything which reveals it in a
finished program is only compiled with it, and that the inventory of a release refuses such a
program. `tools/base.sh` checks each program that it builds in the same way.
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "start"))
import release

FEATURE = "bluetooth-setup"
GATE = f'#[cfg(feature = "{FEATURE}")]\n'


class Unreleased(unittest.TestCase):
    def test_a_release_with_it_is_refused(self):
        parent = Path(os.environ.get("TMPDIR", "/var/tmp"))
        with tempfile.TemporaryDirectory(dir=parent) as folder:
            for number, mark in enumerate(("nothing", *release.UNRELEASED)):
                own = Path(folder, str(number))
                own.mkdir()
                text = mark if isinstance(mark, str) else f"before {mark.decode()} after"
                raw = subprocess.check_output(["bash", ROOT / "start/tests/release.sh", own, text])
                if mark == "nothing":
                    release.contents(raw, reversible=True)
                else:
                    with self.assertRaisesRegex(ValueError, "bin/lumo-base has the first pairing"):
                        release.contents(raw, reversible=True)

    def test_the_exception_is_for_exact_programs_and_never_public(self):
        program = b"before " + release.UNRELEASED[1] + b" after"
        allowed = frozenset({release.sha256(program).hexdigest()})
        with mock.patch.object(release, "PAIRING_BUILD", allowed):
            release.check_released("bin/lumo-base", program, private=True)
            for other, private in ((program, False), (program + b".", True)):
                with self.assertRaises(ValueError):
                    release.check_released("bin/lumo-base", other, private=private)
        # Base and Phone Control of each build for the owner's TV, by their exact bytes.
        self.assertEqual(len(release.PAIRING_BUILD) % 2, 0)
        for name in release.PAIRING_BUILD:
            self.assertRegex(name, r"\A[0-9a-f]{64}\Z")

    def test_no_build_of_a_package_turns_it_on(self):
        for crate in ("base", "phone"):
            manifest = tomllib.loads((ROOT / crate / "Cargo.toml").read_text())
            self.assertEqual(manifest["features"][FEATURE], [])
            self.assertNotIn(FEATURE, manifest["features"].get("default", []))
            for dependency in manifest["dependencies"].values():
                if isinstance(dependency, dict):
                    self.assertNotIn(FEATURE, dependency.get("features", []))
        script = (ROOT / "tools/base.sh").read_text()
        # Only the tests on this computer, before the case that builds for the TV.
        tests, builds = script.split("    build-player|check-player-arm|", 1)
        self.assertIn(FEATURE, tests)
        self.assertNotIn(FEATURE, builds)
        self.assertIn("release.check_released", builds)
        for name in ("tools/release_assets.py", "tools/hub-release.sh", "web/build.sh", "Makefile"):
            self.assertNotIn(FEATURE, (ROOT / name).read_text(), name)

    def test_each_mark_is_only_in_a_program_that_has_it(self):
        gated = {
            "phone/src/lib.rs": "pub mod setup;",
            "base/src/tv.rs": "pub(crate) mod setup;",
        }
        for name, line in gated.items():
            self.assertIn(GATE + line, (ROOT / name).read_text())
        # `ask` and `proof` are modules of these two and come and go with them.
        both = ("phone/src/setup.rs", "phone/src/setup/proof.rs",
                "base/src/tv/setup.rs", "base/src/tv/setup/ask.rs")
        for mark in release.UNRELEASED:
            found = set()
            for crate in ("base", "phone", "line", "net", "start", "bluetooth"):
                for path in (ROOT / crate / "src").rglob("*.rs"):
                    # The tests are not in a program either.
                    if path.name != "tests.rs" and mark.decode() in path.read_text():
                        found.add(str(path.relative_to(ROOT)))
            self.assertTrue(found and found <= set(both), found)
            words = (ROOT / "line/words/menu.txt").read_text()
            self.assertNotIn(mark.decode(), words)
        for name in ("phone/src/setup.rs", "base/src/tv/setup.rs"):
            self.assertRegex((ROOT / name).read_text(), r'(eprintln|note)!\("Bluetooth setup')


if __name__ == "__main__":
    os.umask(0o077)
    unittest.main()
