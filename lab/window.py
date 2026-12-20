# SPDX-License-Identifier: GPL-2.0-or-later
"""Visible guest scanout, separate rear-panel controls and a virtual phone."""

from functools import partial
from pathlib import Path

from board import CONTACTS, HEIGHT, WIDTH
from pairing import KEEP_PHONE
from PySide6.QtCore import QRegularExpression, Qt
from PySide6.QtGui import QImage, QPainter, QPixmap, QRegularExpressionValidator
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QCheckBox,
    QComboBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QPushButton,
    QSizePolicy,
    QStackedLayout,
    QVBoxLayout,
    QWidget,
)

from sim import sx7a_cables as cables
from sim import sx7a_signals as signals

# The advertised modes and one deliberately unadvertised signal.
MODES = (16, 31, 34, 33, 32, 5, 4, 19, 95, 94, 93, 1, 63)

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
QPushButton, QLineEdit, QComboBox { padding: 8px; border-radius: 12px; background: #1c374d; border: 1px solid #385367; }
QPushButton { min-height: 20px; font-weight: 600; }
QPushButton:hover, QComboBox:hover { background: #31536b; }
QPushButton:pressed { background: #ad7441; }
QPushButton:focus, QLineEdit:focus, QComboBox:focus { border-color: #ffc477; }
QPushButton:checked, QPushButton#action:enabled { color: #102537; background: #ffecd1; border-color: #ffc477; }
QPushButton#action:hover { background: #ffc477; }
QPushButton:disabled, QCheckBox:disabled, QComboBox:disabled { color: #6b8293; background: #172c3d; border-color: #1c3344; }
QComboBox QAbstractItemView { selection-background-color: #31536b; selection-color: #ffecd1; }
QComboBox::drop-down { border: none; width: 26px; }
QComboBox::down-arrow { image: url("CHEVRON"); width: 12px; height: 8px; }
QComboBox#restart { padding: 3px 7px; border-radius: 8px; font-size: 12px; }
QPushButton:checked:disabled { color: #ffecd1; background: #405364; }
QLineEdit { padding: 4px; background: #0a1a28; font-size: 22px; letter-spacing: 5px; }
QLineEdit#typing { padding: 7px; font-size: 15px; letter-spacing: 0px; }
QCheckBox { color: #b8c9d7; font-size: 12px; }
""".replace("CHEVRON", str(Path(__file__).with_name("chevron.svg")))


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


class Source(QWidget):
    """Each socket retains its own generator when the user edits another one."""

    def __init__(self, session, port):
        super().__init__()
        row = QHBoxLayout(self)
        row.setContentsMargins(0, 0, 0, 0)
        self.port = port
        self.mode, self.color, self.audio = QComboBox(), QComboBox(), QComboBox()
        self.mode.addItem("No cable", 0)
        self.mode.addItem("Cable only", 1)
        for code in MODES:
            timing = signals.TIMINGS[code]
            for alt in range(2 if code in signals.ALTERNATE else 1):
                pattern = signals.Signal(timing, bool(alt))
                scan = "i" if timing.interlaced else "p"
                name = f"{timing.height}{scan}   {pattern.rate}"
                self.mode.addItem(name + (" (test)" if code == 63 else ""), pattern.word)
        self.color.addItems(signals.COLORS[:3])
        self.audio.addItem("No audio")
        for hz, bits in cables.PCM:
            self.audio.addItem(f"{hz / 1000:g} kHz   {bits} bit")
        self.audio.setCurrentIndex(1 + cables.PCM.index((48000, 16)))
        self.motion = QCheckBox("Motion")
        self.motion.setAccessibleName(f"HDMI {port + 1} moving test pattern")
        self.motion.setToolTip("Move a target across the bars. Its black marks identify the HDMI socket.")
        self.motion.setEnabled(False)
        self.motion.toggled.connect(partial(session.motion, port))

        def update_source():
            enabled = self.mode.currentData() > 1
            self.color.setEnabled(enabled)
            self.audio.setEnabled(enabled)
            self.motion.setEnabled(enabled)
            session.plug(port, self.word(), self.audio.currentIndex() if enabled else 0)

        for box, title in ((self.mode, "test pattern"), (self.color, "color"), (self.audio, "silent PCM format")):
            box.setAccessibleName(f"HDMI {port + 1} {title}")
            box.setEnabled(box == self.mode)
            box.currentIndexChanged.connect(update_source)
            row.addWidget(box)
        row.addWidget(self.motion)

    def word(self):
        word = self.mode.currentData()
        if word <= 1:
            return word
        source = signals.SOURCES[self.port][word]
        return signals.Signal(source.mode, source.alternate, self.color.currentIndex()).word


class Window(QWidget):
    def __init__(self, session, scenario):
        super().__init__()
        self.setWindowTitle("Lumo TV   ·   M60-D1    /    Isolated firmware lab")
        self.setWindowFlag(Qt.WindowStaysOnTopHint)
        self.setStyleSheet(STYLE)
        size = QApplication.primaryScreen().availableGeometry()
        side = 710 if session.sender else 390
        width = min(1184, size.width() - side, int((size.height() - 235) * 16 / 9))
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
        if width >= 720:
            label(top, "   M60-D1     /     VIRTUAL TV", "eyebrow")
        top.addStretch()
        self.listen = QCheckBox("Play clip audio")
        self.listen.setToolTip("Hear the film through this computer’s default audio output.")
        self.listen.setEnabled(not scenario)
        top.addWidget(self.listen)
        self.restart = QComboBox()
        self.restart.setObjectName("restart")
        self.restart.setAccessibleName("Restart the virtual TV")
        self.restart.setToolTip("Keep settings to retain apps. Keep the phone to reconnect too. Reset or close to erase both.")
        self.restart.setPlaceholderText("Restart TV")
        self.restart.addItem("Keep TV settings", True)
        self.restart.addItem("Keep settings and phone", KEEP_PHONE)
        self.restart.addItem("Reset TV settings", False)
        self.restart.setCurrentIndex(-1)
        self.restart.activated.connect(session.restart)
        self.restart.setEnabled(False)
        top.addWidget(self.restart)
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
        sources = QHBoxLayout()
        if width >= 760:
            label(sources, "TEST SOURCE", "eyebrow")
        self.port = QComboBox()
        self.port.setAccessibleName("Edit HDMI test source")
        self.port.setToolTip("Edit a test source. Use the phone to switch the TV to that input.")
        self.port.addItems([socket.name for socket in cables.HDMI])
        sources.addWidget(self.port)
        stack = QStackedLayout()
        self.sources = [Source(session, i) for i in range(len(cables.HDMI))]
        for source in self.sources:
            stack.addWidget(source)
        self.port.currentIndexChanged.connect(stack.setCurrentIndex)
        sources.addLayout(stack, 1)
        left.addLayout(sources)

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
        login = QHBoxLayout()
        self.link = QLineEdit()
        self.link.setAccessibleName("Jellyfin Quick Connect code")
        self.link.setPlaceholderText("6 digits")
        self.link.setMaxLength(6)
        self.link.setValidator(QRegularExpressionValidator(QRegularExpression("[0-9]{0,6}"), self))
        self.link.returnPressed.connect(session.authorize)
        login.addWidget(self.link, 1)
        self.approve = button(login, "Authorize", session.authorize)
        self.approve.setObjectName("action")
        controls.addLayout(login)
        self.username = QLineEdit()
        self.password = QLineEdit()
        self.password.setEchoMode(QLineEdit.Password)
        self.username.setMaxLength(24)
        self.password.setMaxLength(40)
        self.password.returnPressed.connect(session.login)
        for field, prompt in ((self.username, "Lab account"), (self.password, "Temporary password")):
            field.setObjectName("typing")
            field.setPlaceholderText(prompt)
            field.setAccessibleName(prompt)
            controls.addWidget(field)
        account = QHBoxLayout()
        self.fill = button(account, "Fill Guest", session.fill_guest)
        self.login = button(account, "Sign in", session.login)
        self.login.setObjectName("action")
        controls.addLayout(account)
        entry = QHBoxLayout()
        self.typing = QLineEdit()
        self.typing.setObjectName("typing")
        self.typing.setAccessibleName("Text for the TV")
        self.typing.setPlaceholderText("Type for the TV")
        self.typing.setMaxLength(24)
        self.typing.setValidator(QRegularExpressionValidator(QRegularExpression("[ -~]{0,24}")))
        self.typing.returnPressed.connect(session.send_text)
        entry.addWidget(self.typing, 1)
        self.send = button(entry, "Send", session.send_text)
        controls.addLayout(entry)
        self.jellyfin = QComboBox()
        self.jellyfin.setAccessibleName("Jellyfin Play On Lumo TV")
        self.jellyfin.setPlaceholderText("Jellyfin   ·   Play on Lumo TV")
        for text, action_name in [
            ("Play Blue Hour", "Blue Hour"), ("Play First Light", "First Light"),
            ("Play Night Flight", "Night Flight"),
            ("Pause", "Pause"), ("Seek to 0:04", "Seek"), ("Resume", "Unpause"),
            ("Stop", "Stop"), ("Close phone player", "close"),
        ]:
            self.jellyfin.addItem(text, action_name)
        self.jellyfin.setCurrentIndex(-1)
        self.jellyfin.activated.connect(session.play_on)
        controls.addWidget(self.jellyfin)
        controls.addStretch()
        quick = QHBoxLayout()
        self.inputs = QComboBox()
        self.inputs.setAccessibleName("Switch TV input")
        self.inputs.setPlaceholderText("Switch input")
        self.inputs.addItems([f"HDMI-{n}" for n in range(1, 6)] + ["Component", "AV"])
        self.inputs.setCurrentIndex(-1)
        self.inputs.activated.connect(session.select)
        quick.addWidget(self.inputs, 2)
        self.info = button(quick, "Info", partial(session.key, 4, 6, "info"))
        quick.setStretch(1, 1)
        controls.addLayout(quick)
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
        if session.sender:
            main.addWidget(session.sender)
        if scenario:
            self.setWindowTitle(f"Lumo TV    /    {scenario} check    ·    Disposable guest")
        self.refresh(False, False, False, False)
        self.adjustSize()

    def refresh(self, ready, busy, pending, paired, signing_in=False, receiving=False, text_focus=False, manual=False):
        self.wifi.setEnabled(ready and not busy and not pending and not paired)
        self.ble.setEnabled(self.wifi.isEnabled())
        for item in (*self.panel.values(), self.port, *self.sources):
            item.setEnabled(ready)
        self.submit.setVisible(not paired)
        self.inputs.setVisible(paired)
        self.info.setVisible(paired)
        self.submit.setText("Pair" if pending else "Add a TV")
        self.pin.setVisible(pending)
        self.pin.setEnabled(pending and not busy)
        self.submit.setEnabled(ready and not busy and not paired)
        self.cancel.setVisible(pending)
        self.cancel.setEnabled(not busy)
        if not signing_in:
            self.link.clear()
        for item in (self.link, self.approve):
            item.setVisible(paired and signing_in)
            item.setEnabled(not busy)
        if not paired or not manual:
            self.username.clear()
            self.password.clear()
        for item in (self.username, self.password, self.fill, self.login):
            item.setVisible(paired and manual)
            item.setEnabled(not busy)
        typing = paired and text_focus
        if not typing:
            self.typing.clear()
        for item in (self.typing, self.send):
            item.setVisible(typing)
            item.setEnabled(not busy)
        self.jellyfin.setVisible(paired and receiving and not typing)
        self.jellyfin.setEnabled(not busy)
        self.infrared.setEnabled(ready and paired and not busy)
        for item in (*self.keys.values(), self.inputs, self.info):
            item.setEnabled(ready and paired and not busy)

    def show_frame(self, pixels, raster):
        osd = QImage(pixels, WIDTH, HEIGHT, WIDTH * 4, QImage.Format_ARGB32)
        if raster:
            source, native = raster
            w, h = source.mode.image_width, source.mode.height
            image = QImage(WIDTH, HEIGHT, QImage.Format_ARGB32)
            image.fill(Qt.black)
            picture = QImage(native, w, h, w * 4, QImage.Format_ARGB32)
            dest = picture.rect()
            dest.setSize(picture.size().scaled(image.size(), Qt.KeepAspectRatio))
            dest.moveCenter(image.rect().center())
            with QPainter(image) as painter:
                painter.drawImage(dest, picture)
                painter.drawImage(0, 0, osd)
        else:
            image = osd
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
