#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Only fake CLI replies and a disposable home. No LAN, pairing or real desktop."""

import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import install_view
import status_view as v


class ViewTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        home = self.root / "Test Home"
        self.cli = home / ".local/bin/lumo-cli"
        self.cli.parent.mkdir(parents=True)
        self.cli.write_text("""#!/usr/bin/env python3
import os, sys
from pathlib import Path
assert sys.argv[1:] == ['remote']
assert sys.stdin.buffer.read() == b'input\\nstatus\\ninput\\nquit\\n'
data = Path(os.environ['FIXTURE'])
with data.with_suffix('.calls').open('a') as f:
    print('read', file=f)
sys.stdout.buffer.write(data.read_bytes())
""")
        self.cli.chmod(0o700)
        self.reply = self.root / "reply"
        self.calls = self.reply.with_suffix(".calls")
        local = patch.dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(home / ".local/share"),
                           FIXTURE=str(self.reply), QT_QPA_PLATFORM="offscreen",
                           XDG_CACHE_HOME=str(self.root / "cache"), PYTHONDONTWRITEBYTECODE="1")
        local.start()
        self.addCleanup(local.stop)
        self.data()

    def data(self, before="HDMI-5", after=None, **values):
        status = dict(selected_inputs=["hdmi5"], source_type="HDMI", resolution="1080p",
                      vertical_frequency=120, hdr="NO", app_id="old-app")
        status.update(values)
        replies = [dict(input=before), status, dict(input=before if after is None else after)]
        self.reply.write_text("".join(json.dumps(row)+"\n" for row in replies))

    def test_five_sources_and_smartcast(self):
        for port in range(1, 6):
            self.data(before=f"HDMI-{port}", selected_inputs=[f"hdmi{port}"])
            self.assertEqual(v.read(BINARY), v.Snapshot(f"HDMI-{port}", port, "1080p", "120 Hz", "SDR"))
        self.data(before="SmartCast", selected_inputs=["cast"])
        self.assertEqual(v.read(BINARY), v.Snapshot("SmartCast", None))
        self.assertEqual(self.calls.read_text().splitlines(), ["read"] * 6)

    def test_uncertain_signal_and_bad_metadata(self):
        for corrupt in (dict(resolution="No Signal"), dict(resolution=False),
                        dict(source_type="CAST"), dict(resolution="private label")):
            self.data(**corrupt)
            self.assertEqual(v.read(BINARY), v.Snapshot("HDMI-5", 5))
        self.data(hdr="YES", vertical_frequency="59.94")
        self.assertEqual(v.read(BINARY), v.Snapshot("HDMI-5", 5, "1080p", "59.94 Hz", "HDR"))
        self.data(hdr=True, vertical_frequency=0)
        self.assertEqual(v.read(BINARY), v.Snapshot("HDMI-5", 5, "1080p"))

    def test_ambiguous_and_changing_source(self):
        for bad in (dict(after="HDMI-3"), dict(before="private label"),
                    dict(selected_inputs=["hdmi1"]), dict(selected_inputs=[]),
                    dict(selected_inputs=["hdmi5", "hdmi2"]), dict(selected_inputs=[None])):
            self.data(**bad)
            with self.assertRaises(v.Unavailable) as e:
                v.read(BINARY)
            self.assertNotIn("private label", str(e.exception))
        for raw in [b"", b"{", b'{}\n', b'x' * 17000]:
            self.reply.write_bytes(raw)
            with self.assertRaises(v.Unavailable):
                v.read(BINARY)

    def test_unavailable_and_disagreement(self):
        with self.assertRaises(v.Unavailable):
            v.read(self.root / "absent-observer")
        with patch.object(v, "run", side_effect=[self.reply.read_bytes(), b'{"event":"lost"}\n']):
            with self.assertRaises(v.Unavailable):
                v.read(BINARY)
        with patch.object(v.subprocess, "run", side_effect=subprocess.TimeoutExpired("private", 6)):
            with self.assertRaises(v.Unavailable) as e:
                v.read(BINARY)
            self.assertNotIn("private", str(e.exception))

    def test_user_install_and_undo(self):
        before = self.cli.read_bytes()
        root, command, entry = install_view.paths()
        install_view.install(BINARY)
        self.assertTrue(install_view.installed(root, command, entry))
        self.assertFalse(self.calls.exists())
        if shutil.which("desktop-file-validate"):
            subprocess.run(["desktop-file-validate", entry], check=True, capture_output=True)
        result = subprocess.run([command, "--text"], capture_output=True, text=True, timeout=6, check=True)
        self.assertEqual(result.stdout.strip(), "HDMI-5 | Resolution 1080p | Refresh 120 Hz | Dynamic range SDR")
        self.assertEqual(self.calls.read_text(), "read\n")
        self.assertFalse(result.stderr)
        self.assertTrue(install_view.installed(root, command, entry))
        original = entry.read_text()
        entry.write_text(original + "# local change\n")
        with self.assertRaises(SystemExit):
            install_view.remove()
        self.assertTrue(command.exists())
        entry.write_text(original)
        install_view.remove()
        self.assertTrue(all(not p.exists() and not p.is_symlink() for p in (root, command, entry)))
        self.assertEqual(before, self.cli.read_bytes())

    def test_keep_existing_files(self):
        root, command, entry = install_view.paths()
        command.write_text("user-owned")
        with self.assertRaises(SystemExit):
            install_view.install(BINARY)
        self.assertEqual(command.read_text(), "user-owned")
        self.assertFalse(entry.exists() or root.exists())

    @unittest.skipUnless(importlib.util.find_spec("PySide6"), "optional desktop dependencies absent")
    def test_window_refresh_error_and_close(self):
        from PySide6.QtCore import Qt
        from PySide6.QtGui import QIcon
        from PySide6.QtTest import QTest
        from PySide6.QtWidgets import QApplication
        from status_window import Window

        app = QApplication.instance() or QApplication(["test"])
        self.assertEqual(app.platformName(), "offscreen")
        icon = QIcon(str(v.HERE / "status.svg"))
        self.assertFalse(icon.isNull())
        view = Window(lambda: v.read(BINARY), v.Unavailable, icon)
        view.show()
        self.addCleanup(view.close)

        def wait():
            end = time.monotonic() + 6
            while not view.button.isEnabled() and time.monotonic() < end:
                app.processEvents()
                view.job.wait(10)
            self.assertTrue(view.button.isEnabled())

        wait()
        self.assertEqual((view.ports.port, view.title.text()), (5, "HDMI-5"))
        self.assertEqual([w.text() for w in view.values], ["1080p", "120 Hz", "SDR"])
        self.data(after="HDMI-2")
        view.button.click()
        view.refresh()
        self.assertIsNone(view.ports.port)
        wait()
        self.assertEqual(view.title.text(), "Unavailable")
        self.assertEqual([w.text() for w in view.values], ["—"] * 3)
        self.data(before="hdmi1", selected_inputs=["hdmi1"])
        QTest.keyClick(view, Qt.Key.Key_F5)
        QTest.qWait(180)
        wait()
        self.assertEqual(view.ports.port, 1)
        self.assertEqual(self.calls.read_text().splitlines(), ["read"] * 3)
        view.job.reader = lambda: (time.sleep(.12), v.Snapshot("HDMI-2", 2))[1]
        view.refresh()
        view.close()
        self.assertTrue(view.job.wait(1000))
        app.processEvents()
        self.assertFalse(view.isVisible())
        self.assertFalse(view.job.isRunning())


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve()
    unittest.main()
