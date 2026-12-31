# SPDX-License-Identifier: GPL-2.0-or-later
"""`tools/streaming_put.sh` replaces the files of a release and leaves everything else alone.

The TV is a folder here. A stand-in for SSH runs each command in the shell of this computer, with
`/data` turned into that folder and a `toolbox` that calls the programs of this computer. LUMO_TV_SSH can name
another stand-in, such as one with the TV's own shell and toolbox. It gets the folder as TV_FOLDER.
"""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parent / "streaming_put.sh"
SSH = """#!/bin/bash
# The last word is the command. The count makes the connection fail once, when a test wants that.
command=${!#}
echo x >>"$TV_FOLDER/calls"
[[ $(wc -l <"$TV_FOLDER/calls") != "${FAIL_AT:-}" ]] || exit 255
# As Dropbear on the TV.
((${#command} <= 9000)) || exit 255
command=${command//\\/data\\//$TV_FOLDER/data/}
exec bash -c "${command/PATH=\\/sbin;/PATH=$TV_FOLDER/sbin:$PATH;}"
"""


def state(folder):
    """Every file, link and folder with what it holds, who it is and when it last changed."""
    found = {}
    for path in sorted(folder.rglob("*")):
        about = path.lstat()
        held = os.readlink(path) if path.is_symlink() else path.read_bytes() if path.is_file() else None
        found[str(path.relative_to(folder))] = (held, about.st_ino, about.st_mode, about.st_mtime_ns if held is not None else 0)
    return found


def write(folder, files):
    for name, text in files.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


class StreamingPut(unittest.TestCase):
    def test_only_the_files_of_the_release_change(self):
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR", "/var/tmp")) as scratch:
            tv, release = Path(scratch) / "tv", Path(scratch) / "release"
            there = tv / "data/lumo-extras/streaming"
            kept = {
                "home/Default/Cookies": "signed in",
                "home-cobalt/storage": "signed in there too",
                "home-of-a-later-app/login": "nobody knows it yet",
                "look": "",
                "messages": "words",
                "oem/older.so": "a later release has it no more",
            }
            write(there, kept | {"apps": '{"name":"Old"}\n', "oem/libstreaming.so": "old", "etc/fonts.conf": "old"})
            (there / "oem/libipc.so").symlink_to("older.so")
            # What a copy that stopped has left.
            (there / "oem/libipc.so.new").symlink_to("older.so")
            write(there, {"oem/libstreaming.so.new": "half"})
            new = {
                "apps": '{"name":"One"}\n{"name":"Two"}\n',
                "oem/libstreaming.so": "new",
                "etc/fonts.conf": "new",
                "fonts/A.ttf": "font",
                "programs/libprograms.so": "library",
                "addresses": '{"9":"https://a.example"}',
            }
            write(release, new)
            links = {"oem/libipc.so": "libstreaming.so", "programs/libam.so": "libprograms.so"}
            # More than one command can carry.
            links |= {f"programs/libmaker{number}.so": "libprograms.so" for number in range(60)}
            for name, target in links.items():
                (release / name).symlink_to(target)
            write(tv, {"sbin/toolbox": '#!/bin/bash\nexec "$@"\n', "ssh": SSH})
            (tv / "sbin/toolbox").chmod(0o755)
            (tv / "ssh").chmod(0o755)
            ssh = os.environ.get("LUMO_TV_SSH", str(tv / "ssh"))

            def put(**more):
                more = os.environ | {"SSH": ssh, "TV_FOLDER": str(tv)} | more
                return subprocess.run([SCRIPT, "root@tv", release], env=more, capture_output=True, text=True, timeout=300)

            before = state(there)
            places = [name for name in before if name not in new and not name.endswith(".new") and name not in links]
            # A release that has somebody's sign-in in it is refused before anything is sent.
            write(release, {"home/Default/Cookies": "somebody else"})
            refused = put()
            self.assertEqual(refused.returncode, 1, refused.stderr)
            self.assertIn("home is not a part of a release", refused.stderr)
            self.assertEqual(state(there), before)
            (release / "home/Default/Cookies").unlink()
            (release / "home/Default").rmdir()
            (release / "home").rmdir()
            # The connection fails in the middle: every file is still the old one.
            if "LUMO_TV_SSH" not in os.environ:
                self.assertNotEqual(put(FAIL_AT="6").returncode, 0)
                after = state(there)
                for name in before:
                    if not name.endswith(".new"):
                        self.assertEqual(after[name], before[name], name)
            for again in range(2):
                if again:
                    # The next release has no addresses, and the TV keeps its own.
                    (release / "addresses").unlink()
                done = put()
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertIn("One, Two.", done.stdout)
                after = state(there)
                for name in places:
                    self.assertEqual(after[name], before[name], name)
                for name, text in new.items():
                    self.assertEqual(after[name][0], text.encode(), name)
                    self.assertEqual(after[name][2] & 0o777, 0o644, name)
                for name, target in links.items():
                    self.assertEqual(after[name][0], target, name)
                self.assertFalse([name for name in after if name.endswith(".new")])


if __name__ == "__main__":
    unittest.main()
