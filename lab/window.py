# SPDX-License-Identifier: GPL-2.0-or-later
"""Visible guest scanout, separate rear-panel controls and a virtual phone."""

from functools import partial

from board import CONTACTS, HEIGHT, WIDTH
from PySide6.QtCore import QRegularExpression, Qt
from PySide6.QtGui import QImage, QPixmap, QRegularExpressionValidator
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QCheckBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QPushButton,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)

KEYS = (
    ("Home", 4, 15, "home"), ("↑", 3, 8, "up"), ("Menu", 4, 8, "menu"),
    ("←", 3, 1, "left"), ("OK", 3, 2, "ok"), ("→", 3, 7, "right"),
    ("Back", 4, 0, "back"), ("↓", 3, 0, "down"), ("Mute", 5, 4, "mute"),
    ("Vol −", 5, 0, "volumedown"), ("Power", 11, 0, "power"), ("Vol +", 5, 1, "volumeup"),
)

STYLE = """
QWidget { font: 14px "DejaVu Sans"; background: #07131f; color: #f7f6ee; }
#phone { background: #102537; border-radius: 24px; }
#phone QLabel, #phone QCheckBox { background: transparent; }
QLabel#brand { font-size: 21px; font-weight: 700; }
QLabel#eyebrow { color: #ffc477; font-size: 11px; font-weight: bold; letter-spacing: 1px; }
QLabel#message { color: #c6d7e4; font-size: 13px; }
QLabel#status { color: #91dfc4; font-size: 13px; }
QLabel#screen { background: #0b1c2b; color: #ffc477; font-size: 19px; }
QPushButton, QLineEdit { padding: 8px; border-radius: 12px; background: #1c374d; border: 1px solid #385367; }
QPushButton { min-height: 20px; font-weight: 600; }
QPushButton:hover { background: #31536b; }
QPushButton:pressed { background: #ad7441; }
QPushButton:focus, QLineEdit:focus { border-color: #ffc477; }
QPushButton:checked, QPushButton#action:enabled { color: #102537; background: #ffecd1; border-color: #ffc477; }
QPushButton#action:hover { background: #ffc477; }
QPushButton:disabled, QCheckBox:disabled { color: #6b8293; background: #172c3d; border-color: #1c3344; }
QPushButton:checked:disabled { color: #ffecd1; background: #405364; }
QLineEdit { padding: 4px; background: #0a1a28; font-size: 22px; letter-spacing: 5px; }
QCheckBox { color: #b8c9d7; font-size: 12px; }
"""


def label(layout, text, style):
    item = QLabel(text)
    item.setObjectName(style)
    item.setTextFormat(Qt.PlainText)
    layout.addWidget(item)
    return item


def button(layout, text, callback):
    item = QPushButton(text)
    item.clicked.connect(lambda: callback())
    item.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
    layout.addWidget(item)
    return item


class Window(QWidget):
    def __init__(self, session, scenario):
        super().__init__()
        self.setWindowTitle("Lumo TV   ·   M60-D1    /    Isolated firmware lab")
        self.setWindowFlag(Qt.WindowStaysOnTopHint)
        self.setStyleSheet(STYLE)
        size = QApplication.primaryScreen().availableGeometry()
        width = min(1184, size.width() - 390, int((size.height() - 210) * 16 / 9))
        width = max(512, width // 16 * 16)
        height = width * 9 // 16

        main = QHBoxLayout(self)
        main.setContentsMargins(18, 16, 18, 16)
        main.setSpacing(20)
        left = QVBoxLayout()
        left.setSpacing(10)
        main.addLayout(left)
        top = QHBoxLayout()
        label(top, "lumo", "brand")
        label(top, "   M60-D1     /     VIRTUAL TV", "eyebrow")
        top.addStretch()
        self.status = label(top, "Starting …", "status")
        self.status.setMinimumWidth(210)
        self.status.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        left.addLayout(top)

        self.screen = label(left, "Starting U-Boot and Linux …", "screen")
        self.screen.setAlignment(Qt.AlignCenter)
        self.screen.setFixedSize(width, height)
        left.addStretch()
        row = QHBoxLayout()
        label(row, "ON THE TV", "eyebrow")
        row.addStretch()
        self.panel = {}
        for name in CONTACTS:
            item = QPushButton(name)
            item.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
            item.pressed.connect(partial(session.press, name))
            item.released.connect(partial(session.lift, name))
            self.panel[name] = item
            row.addWidget(item)
        left.addLayout(row)

        phone = QFrame()
        phone.setFixedWidth(306)
        phone.setObjectName("phone")
        controls = QVBoxLayout(phone)
        controls.setContentsMargins(19, 22, 19, 18)
        controls.setSpacing(10)
        label(controls, "VIRTUAL PHONE", "eyebrow")
        label(controls, "Lumo Remote", "brand")
        controls.addStretch()
        choice = QHBoxLayout()
        self.group = QButtonGroup(self)
        self.wifi = button(choice, "Wi-Fi", session.wifi)
        self.ble = button(choice, "Bluetooth", session.bluetooth)
        for item in (self.wifi, self.ble):
            item.setCheckable(True)
            self.group.addButton(item)
        self.wifi.setChecked(True)
        controls.addLayout(choice)

        self.message = label(controls, "Select a connection on the TV using Volume and Input.", "message")
        self.message.setWordWrap(True)
        self.message.setFixedHeight(52)
        self.pin = QLineEdit()
        self.pin.setAlignment(Qt.AlignCenter)
        self.pin.setAccessibleName("Pairing PIN")
        self.pin.setPlaceholderText("PIN")
        self.pin.setMaxLength(4)
        self.pin.setValidator(QRegularExpressionValidator(QRegularExpression("[0-9]{0,4}"), self))
        self.pin.returnPressed.connect(session.submit)
        controls.addWidget(self.pin)
        action = QHBoxLayout()
        self.submit = button(action, "Add a TV", session.submit)
        self.submit.setObjectName("action")
        self.cancel = button(action, "Cancel", session.cancel)
        controls.addLayout(action)
        controls.addStretch()
        grid = QGridLayout()
        grid.setSpacing(7)
        self.keys = {}
        for i, (name, codeset, code, ir) in enumerate(KEYS):
            item = QPushButton(name)
            item.clicked.connect(partial(session.key, codeset, code, ir))
            item.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
            grid.addWidget(item, i // 3, i % 3)
            self.keys[ir] = item
        controls.addLayout(grid)
        self.infrared = QCheckBox("Test infrared keys")
        controls.addWidget(self.infrared)
        main.addWidget(phone)
        if scenario:
            self.setWindowTitle(f"Lumo TV    /    {scenario} check    ·    Disposable guest")
        self.refresh(False, False, False, False)
        self.adjustSize()

    def refresh(self, ready, busy, pending, paired):
        self.wifi.setEnabled(ready and not busy and not pending and not paired)
        self.ble.setEnabled(self.wifi.isEnabled())
        for item in self.panel.values():
            item.setEnabled(ready)
        self.submit.setText("Pair" if pending else "Add a TV")
        self.pin.setVisible(pending)
        self.pin.setEnabled(pending and not busy)
        self.submit.setEnabled(ready and not busy and not paired)
        self.cancel.setVisible(pending)
        self.cancel.setEnabled(not busy)
        self.infrared.setEnabled(ready and paired and not busy)
        for item in self.keys.values():
            item.setEnabled(ready and paired and not busy)

    def show_frame(self, pixels):
        image = QImage(pixels, WIDTH, HEIGHT, WIDTH * 4, QImage.Format_ARGB32)
        ratio = self.screen.devicePixelRatioF()
        scaled = image.scaled(self.screen.size() * ratio, Qt.KeepAspectRatio, Qt.SmoothTransformation)
        bitmap = QPixmap.fromImage(scaled)
        bitmap.setDevicePixelRatio(ratio)
        self.screen.setPixmap(bitmap)

    def foreground(self):
        self.show()
        self.raise_()
        self.activateWindow()
        QApplication.processEvents()
