# SPDX-License-Identifier: GPL-2.0-or-later
"""A single, on-demand desktop snapshot. There is no timer or control surface."""
from datetime import datetime

from PySide6.QtCore import QPointF, QRectF, Qt, QThread
from PySide6.QtGui import QColor, QFont, QIcon, QPainter, QPen, QPolygonF, QLinearGradient
from PySide6.QtWidgets import (QApplication, QFrame, QHBoxLayout, QLabel, QPushButton,
                               QVBoxLayout, QWidget)

ACCENT = "#68e7cc"
INK = "#f2f7ff"
MUTED = "#a3b5c9"


def font(size, weight=QFont.Weight.Normal):
    style = QFont("Noto Sans")
    style.setPixelSize(size)
    style.setWeight(weight)
    return style


def label(text, size, color=MUTED, weight=QFont.Weight.Normal):
    item = QLabel(text)
    item.setTextFormat(Qt.TextFormat.PlainText)
    item.setFont(font(size, weight))
    item.setStyleSheet(f"color:{color};background:transparent;")
    return item


def row():
    layout = QHBoxLayout()
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(12)
    return layout


class Ports(QWidget):
    """Five passive connector markers. A highlighted socket is a selection only."""
    port = None

    def __init__(self):
        super().__init__()
        self.setFixedSize(296, 92)
        self.setAccessibleName("Selected HDMI socket")

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        for i in range(5):
            selected = i + 1 == self.port
            ink = QColor(ACCENT if selected else "#8097af")
            center = 28 + i * 60
            p.save()
            p.translate(center, 0)
            if selected:
                p.setPen(Qt.PenStyle.NoPen)
                p.setBrush(QColor("#184741"))
                p.drawRoundedRect(QRectF(-26, 3, 52, 85), 12, 12)
            shape = QPolygonF([QPointF(x, y) for x, y in (
                (-17, 23), (17, 23), (17, 35), (10, 42), (-10, 42), (-17, 35))])
            p.setBrush(QColor("#0c1824"))
            p.setPen(QPen(ink, 1.8))
            p.drawPolygon(shape)
            p.drawLine(-11, 30, 11, 30)
            p.setPen(QPen(ink, 1.2))
            for x in range(-9, 10, 3):
                p.drawLine(x, 32, x, 34)
            p.setFont(font(16, QFont.Weight.DemiBold))
            p.drawText(QRectF(-22, 48, 44, 28), Qt.AlignmentFlag.AlignCenter, str(i + 1))
            p.restore()
        p.end()


class Card(QWidget):
    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        fill = QLinearGradient(0, self.height(), self.width(), 0)
        fill.setColorAt(0, QColor("#14212f"))
        fill.setColorAt(0.65, QColor("#152635"))
        fill.setColorAt(1, QColor("#103537"))
        p.setBrush(fill)
        p.setPen(QPen(QColor("#2a4050"), 1))
        p.drawRoundedRect(QRectF(self.rect()).adjusted(.5, .5, -.5, -.5), 18, 18)
        p.end()


class Read(QThread):
    def __init__(self, parent, reader, error_type):
        super().__init__(parent)
        self.reader = reader
        self.error_type = error_type

    def run(self):
        self.result = None
        self.message = "Unable to read the TV."
        try:
            self.result = self.reader()
        except self.error_type as error:
            self.message = str(error)
        except Exception:
            # Do not put an endpoint or a device label on the desktop.
            pass


class Window(QWidget):
    def __init__(self, reader, error_type, icon):
        super().__init__()
        self.setWindowTitle("Lumo TV Status")
        self.setWindowIcon(icon)
        self.setObjectName("screen")
        self.setStyleSheet("#screen{background:#0c141f}")
        self.setMinimumWidth(704)
        self.resize(748, 421)
        self.closing = False
        self.job = Read(self, reader, error_type)
        self.job.finished.connect(self.update_result)
        content = QVBoxLayout(self)
        content.setContentsMargins(28, 22, 28, 24)
        content.setSpacing(22)
        header = row()
        mark = QLabel()
        mark.setPixmap(icon.pixmap(40, 40))
        header.addWidget(mark)
        header.addWidget(label("Lumo TV", 22, INK, QFont.Weight.Bold))
        header.addWidget(label("Status", 20))
        header.addStretch()
        readonly = label("Read only", 13, ACCENT, QFont.Weight.DemiBold)
        readonly.setStyleSheet("color:#78e8d0;background:#14342f;border-radius:13px;padding:5px 13px")
        header.addWidget(readonly)
        content.addLayout(header)

        card = Card()
        box = QVBoxLayout(card)
        box.setContentsMargins(28, 24, 28, 24)
        box.setSpacing(22)
        top = row()
        left = QVBoxLayout()
        left.setSpacing(0)
        caption = label("SELECTED INPUT", 12, ACCENT, QFont.Weight.Bold)
        style = caption.font()
        style.setLetterSpacing(QFont.SpacingType.AbsoluteSpacing, 1.6)
        caption.setFont(style)
        left.addWidget(caption)
        self.title = label("Reading…", 46, INK, QFont.Weight.Bold)
        left.addWidget(self.title)
        top.addLayout(left, 1)
        self.ports = Ports()
        top.addWidget(self.ports)
        box.addLayout(top)
        divider = QFrame()
        divider.setFixedHeight(1)
        divider.setStyleSheet("background:#334653")
        box.addWidget(divider)
        bottom = row()
        self.values = []
        for name in ["Resolution", "Refresh rate", "Dynamic range"]:
            group = QVBoxLayout()
            group.setSpacing(3)
            group.addWidget(label(name, 14))
            value = label("—", 23, INK, QFont.Weight.DemiBold)
            value.setAccessibleName(name)
            self.values.append(value)
            group.addWidget(value)
            bottom.addLayout(group, 1)
        box.addLayout(bottom)
        content.addWidget(card, 1)
        foot = row()
        self.note = label("", 14)
        self.note.setWordWrap(True)
        foot.addWidget(self.note, 1)
        self.button = QPushButton("Refresh")
        self.button.setFont(font(15, QFont.Weight.Bold))
        self.button.setMinimumSize(120, 42)
        self.button.setStyleSheet("""
            QPushButton { background:#68e7cc;color:#09241e;border:2px solid transparent;border-radius:11px }
            QPushButton:hover { background:#95f5df }
            QPushButton:focus { border-color:#fbfeff }
            QPushButton:pressed { background:#42c8b1 }
            QPushButton:disabled { background:#24414a;color:#9db9bf }
        """)
        self.button.setToolTip("Read the current TV status once (F5)")
        self.button.setShortcut("F5")
        self.button.clicked.connect(self.refresh)
        foot.addWidget(self.button)
        content.addLayout(foot)
        self.refresh()

    def display(self, title, port, values, note):
        self.title.setText(title)
        self.ports.port = port
        self.ports.update()
        for widget, value in zip(self.values, values, strict=True):
            widget.setText(value)
        self.note.setText(note)

    def refresh(self):
        if self.closing or self.job.isRunning() or not self.button.isEnabled():
            return
        self.button.setEnabled(False)
        self.display("Reading…", None, ["—"] * 3, "Checking the TV…")
        self.job.start()

    def update_result(self):
        if self.closing:
            self.close()
            QApplication.quit()
            return
        result = self.job.result
        if result is None:
            self.display("Unavailable", None, ["—"] * 3, self.job.message)
        else:
            stamp = datetime.now().astimezone().strftime("%H:%M:%S")
            self.display(result.title, result.port,
                         [result.resolution, result.frequency, result.display_range],
                         f"Read at {stamp}    ·    Refresh for the latest status")
        self.button.setEnabled(True)

    def closeEvent(self, event):
        if self.job.isRunning():
            self.closing = True
            self.hide()
            event.ignore()
            return
        super().closeEvent(event)


def show(reader, error_type, icon):
    app = QApplication(["lumo-tv-status"])
    app.setDesktopFileName("io.github.Dragonswithin.LumoTVStatus")
    app.setApplicationName("Lumo TV Status")
    app.setStyle("Fusion")
    window = Window(reader, error_type, QIcon(str(icon)))
    window.show()
    return app.exec()
