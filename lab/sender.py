# SPDX-License-Identifier: GPL-2.0-or-later
"""Show the unmodified Android app next to the TV. Only the lab guest receives taps."""
import json
from pathlib import Path
import tempfile

from PySide6.QtCore import QProcess, Qt
from PySide6.QtGui import QImage, QPixmap
from PySide6.QtWidgets import QFrame, QGridLayout, QLabel, QPushButton, QVBoxLayout


class PhoneScreen(QLabel):
    def __init__(self, sender):
        super().__init__("Starting Android…")
        self.sender = sender
        self.start = None
        self.setFixedSize(270, 540)
        self.setAlignment(Qt.AlignCenter)
        self.setAccessibleName("Jellyfin mobile display")

    def position(self, event):
        point = event.position()
        return max(0, min(539, int(2 * point.x()))), max(0, min(1079, int(2 * point.y())))

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self.start = self.position(event)

    def mouseReleaseEvent(self, event):
        if not self.start or not self.sender.ready:
            return
        start, self.start = self.start, None
        end = self.position(event)
        if abs(start[0] - end[0]) + abs(start[1] - end[1]) < 14:
            self.sender.command("tap", *end)
        else:
            self.sender.command("swipe", *start, *end)


class Sender(QFrame):
    """One read-only release package and a new private data disk per window."""

    def __init__(self, stack, sources, library):
        super().__init__()
        self.setObjectName("phone")
        self.library = library
        self.screen = PhoneScreen(self)
        self.ready = False
        self.closed = False
        self.issued = self.completed = 0
        self.frame = 0
        self.picture = None
        self.pending = bytearray()
        box = QVBoxLayout(self)
        box.setContentsMargins(12, 12, 12, 12)
        box.addWidget(QLabel("Jellyfin    /    Android phone"))
        box.addWidget(self.screen, alignment=Qt.AlignCenter)
        actions = QGridLayout()
        box.addLayout(actions)
        self.buttons = []
        for i, (label, name) in enumerate([
            ("Address", "address"), ("Back", "back"), ("Guest", "user"),
            ("Password", "password"), ("Open app", "open"), ("Close app", "close"),
        ]):
            button = QPushButton(label)
            button.clicked.connect(lambda checked=False, key=name: self.command(key))
            button.setEnabled(False)
            self.buttons.append(button)
            actions.addWidget(button, i // 2, i % 2)
        work = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="lumo-sender.", dir="/var/tmp")))
        (work / "tmp").mkdir()
        self.proc = QProcess()
        self.proc.start("bash", ["tools/sender.sh", str(work), str(sources), str(library.link / "server")])
        stack.callback(self.shutdown)

    def shutdown(self):
        self.proc.closeWriteChannel()
        if not self.proc.waitForFinished(1000):
            self.proc.kill()
            self.proc.waitForFinished(5000)

    def command(self, name, *args):
        if not self.ready:
            return
        if name == "password":
            args = [self.library.guest_password]
        if name in ("open", "close"):
            self.closed = False
        self.issued += 1
        self.proc.write(json.dumps([name, *args]).encode() + b"\n")

    def tick(self):
        if self.proc.state() == QProcess.NotRunning:
            message = bytes(self.proc.readAllStandardError()).decode(errors="replace").strip()
            raise RuntimeError(message[-300:] or "Android sender stopped")
        self.pending.extend(bytes(self.proc.readAllStandardOutput()))
        while (index := self.pending.find(b"\n")) != -1:
            name, size = self.pending[:index].split()
            end = index + 1 + int(size)
            if end > 4 * 1024 * 1024:
                raise RuntimeError("Unexpected Android sender frame")
            if len(self.pending) < end:
                break
            payload = bytes(self.pending[index + 1:end])
            del self.pending[:end]
            if name == b"frame":
                image = QImage.fromData(payload, "PNG")
                if image.width() != 540 or image.height() != 1080:
                    raise RuntimeError("Unexpected phone display size")
                self.picture = image
                self.frame += 1
                target = self.screen.size() * self.screen.devicePixelRatioF()
                pixmap = QPixmap.fromImage(image.scaled(target, Qt.KeepAspectRatio, Qt.SmoothTransformation))
                pixmap.setDevicePixelRatio(self.screen.devicePixelRatioF())
                self.screen.setPixmap(pixmap)
            elif name == b"ready":
                self.ready = True
                for item in self.buttons:
                    item.setEnabled(True)
            elif name == b"done":
                self.completed += 1
            elif name == b"closed":
                self.closed = True
            else:
                raise RuntimeError("Unknown Android sender response")
