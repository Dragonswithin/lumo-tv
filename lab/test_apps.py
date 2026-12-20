# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise only local document events in the isolated host build."""
import json
import os
import socket
import struct
import subprocess
import sys
import unittest
from pathlib import Path

from apps import Apps, CATALOG, PAGE, RUNTIME, STORAGE, STORE, content

PRODUCTS = Path(sys.argv.pop(1)) if __name__ == "__main__" else Path("/products")


class Pages(unittest.TestCase):
    def send(self, kind, **values):
        raw = json.dumps({"type": kind, **values}).encode()
        self.link.sendall(struct.pack("<I", len(raw)) + raw)
        size = struct.unpack("<I", self.link.recv(4, socket.MSG_WAITALL))[0]
        self.assertLessEqual(size, 8192)
        return json.loads(self.link.recv(size, socket.MSG_WAITALL))

    def open(self, version, script=None, *, storage=None):
        self.link, child = socket.socketpair()
        self.addCleanup(self.link.close)
        self.link.settimeout(5)
        with child:
            proc = subprocess.Popen([PRODUCTS / "browser"], stdin=child, stdout=subprocess.DEVNULL)
        self.addCleanup(proc.wait, 5)
        self.addCleanup(proc.kill)
        if storage is not None:
            message = json.loads(content(version, "watchlist"))
            message["storage"] = storage
        else:
            message = json.loads(content(version))
        if script is not None:
            message["script"] = script
        return self.send("open", **message, library=bool(version) and storage is None, version=version)

    def test_page_has_no_app_api_and_preserves_name_and_focus(self):
        first = self.open(0)
        self.assertEqual(first["rows"][first["focus"]]["kind"], "input")
        self.assertEqual(self.send("text", value="Rain & Sun")["title"], "Rain & Sun")
        selected = self.send("key", key="ArrowDown")
        self.assertEqual(selected["rows"][1]["style"]["background-color"], 0xa6f3d1)
        self.assertEqual(self.send("key", key="Enter")["action"], {"type": "preview"})
        self.assertEqual(self.send("return"), selected)
        page = self.open(0, 'document.getElementById("title").textContent = typeof lumo;')
        self.assertEqual(page["title"], "undefined")

    def test_packages_drive_selection_quality_and_search(self):
        films = [{"title": name, "duration": 8000, "position": 2000, "selectable": n == 1}
                 for n, name in enumerate(("Blue Hour", "Night Flight"))]
        for version in (1, 2):
            self.assertEqual(self.open(version)["action"], {"type": "connect"})
            page = self.send("library", films=films, quality=1080, selected=0, restore=True)
            self.assertEqual(page["rows"][0]["progress"], 2500)
            self.assertEqual(len(page["rows"]), 2 + version)
            self.assertIsNone(self.send("key", key="ArrowLeft")["action"])
            self.send("key", key="ArrowDown")
            self.assertEqual(self.send("key", key="ArrowLeft")["action"], {"type": "quality", "value": 720})
            self.assertEqual(self.send("key", key="Enter")["action"], {"type": "play", "item": 1, "quality": 720})
            self.send("key", key="ArrowDown")
            self.assertEqual(self.send("key", key="Enter")["action"], {"type": "signout"})
        self.send("key", key="ArrowDown")
        page = self.send("text", value="nIgHt")
        self.assertEqual([r["kind"] for r in page["rows"]], ["button", "button", "input"])
        self.assertEqual(self.send("key", key="Enter")["focus"], 0)
        self.assertEqual(self.send("key", key="Enter")["action"]["item"], 1)

    def test_search_follows_play_on_and_drops_removed_items(self):
        self.open(2)
        films = [{"title": name, "duration": 8000, "position": 0, "selectable": False}
                 for name in ("First Light", "Blue Hour")]

        def library(entries, selected, restore=True):
            return self.send("library", films=entries, quality=1080, selected=selected, restore=restore)

        library(films, 1)
        self.assertIn("End this Jellyfin session", self.send("key", key="ArrowDown")["hint"])
        self.send("key", key="ArrowDown")
        page = self.send("text", value="blue")
        self.assertEqual(page["rows"][0]["item"], 1)
        same = library(films, 1)
        self.assertEqual(same["rows"][-1]["label"], "blue")
        changed = library(films, 0)
        self.assertEqual(changed["rows"][changed["focus"]]["label"], "First Light")
        self.assertEqual(changed["rows"][-1]["label"], "Find a title")
        shorter = library(films[:1], 0, restore=False)
        self.assertEqual([r["label"] for r in shorter["rows"]],
                         ["First Light", "Sign out of Jellyfin", "Find a title"])

    def test_offline_list_uses_only_its_saved_string(self):
        first = self.open(1, storage="")
        self.assertEqual(len(first["rows"]), 1)
        self.send("text", value="First Light")
        change = self.send("key", key="Enter")
        self.assertEqual(change["action"]["type"], "save")
        self.assertEqual(change["focus"], 1)
        watched = self.send("key", key="Enter")
        value = watched["action"]["value"]
        again = self.open(1, storage=value)
        self.assertIn("Seen", again["rows"][1]["label"])
        self.send("key", key="ArrowDown")
        self.send("key", key="ArrowLeft")
        remove = self.send("key", key="Enter")
        self.assertEqual(remove["action"], {"type": "save", "value": "[]"})
        self.assertEqual(remove["focus"], 0)
        page = self.open(1, 'document.getElementById("title").textContent = typeof lumo.connect;', storage="")
        self.assertEqual(page["title"], "undefined")

    def test_private_catalog_reuses_only_requested_app_region(self):
        first, second = Apps(PRODUCTS), Apps(PRODUCTS)
        self.assertNotEqual(first.header, second.header)
        self.assertNotEqual(first.index, second.index)
        ram = os.memfd_create("local-apps")
        self.addCleanup(os.close, ram)
        first.prepare(ram, bytes([17]) * STORAGE)
        self.assertEqual(os.pread(ram, STORAGE, STORE), bytes([17]) * STORAGE)
        self.assertEqual(os.pread(ram, len(first.index), CATALOG), first.index)
        self.assertEqual(os.pread(ram, len(first.page), PAGE), first.page)
        self.assertEqual(os.pread(ram, 4, RUNTIME), b"\x7fELF")


if __name__ == "__main__":
    unittest.main()
