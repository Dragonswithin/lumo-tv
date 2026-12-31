# SPDX-License-Identifier: GPL-2.0-or-later
"""`tools/device_number.py` brings one made-up number to a stand-in for the TV and never says it.

The TV is a folder here, as in `test_streaming_put.py`. The stand-in for SSH also notes the arguments that it gets.
"""
import os
from pathlib import Path
import pickle
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parent / "device_number.py"
# Invented for this test, and no number of any TV.
EXAMPLE = "00000000-1111-4222-8333-444444444444"
SECRET = "another-secret-of-the-file"
SSH = """#!/bin/bash
printf '%s\\n' "$@" >>"$TV_FOLDER/arguments"
[[ ! -e $TV_FOLDER/off ]] || { echo "words of ssh" >&2; exit 255; }
command=${!#}
command=${command//\\/data\\//$TV_FOLDER/data/}
exec bash -c "${command/PATH=\\/sbin;/PATH=$TV_FOLDER/sbin:$PATH;}"
"""


class DeviceNumber(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR", "/var/tmp"))
        self.addCleanup(scratch.cleanup)
        self.scratch = Path(scratch.name)
        self.tv = self.scratch / "tv"
        (self.tv / "data/lumo-extras").mkdir(parents=True)
        (self.tv / "sbin").mkdir()
        for name, text in {"sbin/toolbox": '#!/bin/bash\nexec "$@"\n', "ssh": SSH}.items():
            (self.tv / name).write_text(text)
            (self.tv / name).chmod(0o755)
        self.place = self.tv / "data/lumo-extras/identity/device/number"

    def put(self, held, protocol=2):
        file = self.scratch / "saved"
        file.write_bytes(held if isinstance(held, bytes) else pickle.dumps(held, protocol))
        env = os.environ | {"SSH": str(self.tv / "ssh"), "TV_FOLDER": str(self.tv)}
        end = subprocess.run([sys.executable, "-BI", SCRIPT, file, "root@tv"], env=env, capture_output=True, text=True)
        said = end.stdout + end.stderr
        arguments = self.tv / "arguments"
        for private in (EXAMPLE, SECRET, "words of ssh"):
            self.assertNotIn(private, said + (arguments.read_text() if arguments.exists() else ""))
        self.assertEqual(said.count("\n"), 1, said)
        return end.returncode, said.strip()

    def test_the_number_comes_to_the_tv_and_nobody_hears_it(self):
        settings = {"a": SECRET, "DEVICE_INSTANCE_ID": EXAMPLE, "DEVICE_INSTANCE_TIMESTAMP": 7, "list": [SECRET]}
        for protocol in (0, 1, 2, 4):
            self.assertEqual(self.put(settings, protocol), (0, "put"))
            self.assertEqual(self.place.read_text(), EXAMPLE)
            self.assertEqual(self.place.stat().st_mode & 0o777, 0o400)
            self.assertEqual(self.place.parent.stat().st_mode & 0o777, 0o700)
            self.assertEqual([file.name for file in self.place.parent.iterdir()], ["number"])

    def test_an_old_draft_and_a_folder_with_more_rights_do_not_stay(self):
        self.place.parent.mkdir(parents=True)
        self.place.parent.chmod(0o755)
        draft = self.place.with_name("number.new")
        draft.write_text(SECRET)
        draft.chmod(0o644)
        # The folder for Netflix has the same parent, whose rights stay.
        self.place.parent.parent.chmod(0o711)
        self.assertEqual(self.put({"DEVICE_INSTANCE_ID": EXAMPLE}), (0, "put"))
        self.assertEqual((self.place.read_text(), draft.exists()), (EXAMPLE, False))
        self.assertEqual(self.place.parent.stat().st_mode & 0o777, 0o700)
        self.assertEqual(self.place.parent.parent.stat().st_mode & 0o777, 0o711)

    def test_everything_else_is_refused_and_nothing_is_sent(self):
        class Trap:
            def __reduce__(self):
                return os.mkdir, (str(trap),)

        trap = self.scratch / "trap"
        for held in (
            b"", b"no settings " + SECRET.encode(), pickle.dumps({"DEVICE_INSTANCE_ID": EXAMPLE})[:40],
            {}, {"a": SECRET}, {"DEVICE_INSTANCE_ID": SECRET}, {"DEVICE_INSTANCE_ID": 7}, {"DEVICE_INSTANCE_ID": None},
            {"DEVICE_INSTANCE_ID": EXAMPLE.replace("-4", "-1")}, {"DEVICE_INSTANCE_ID": EXAMPLE + "\n"},
            {"DEVICE_INSTANCE_ID": f"{EXAMPLE}; {SECRET}"}, {"a": {"DEVICE_INSTANCE_ID": EXAMPLE}, "DEVICE_INSTANCE_ID": SECRET},
            {"a": Trap()},
        ):
            code, said = self.put(held)
            self.assertEqual((code, said[:9]), (1, "refused: "))
        self.assertFalse(trap.exists() or (self.tv / "arguments").exists() or self.place.parent.exists())

    def test_a_tv_that_does_not_answer_is_a_refusal(self):
        (self.tv / "off").touch()
        self.assertEqual(self.put({"DEVICE_INSTANCE_ID": EXAMPLE}), (1, "refused: the TV did not take it"))


if __name__ == "__main__":
    unittest.main()
