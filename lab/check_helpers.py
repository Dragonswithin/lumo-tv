# SPDX-License-Identifier: GPL-2.0-or-later
"""Shared assertions and phone controls for the visible lab checks, and chapters for the films of others."""
from pathlib import Path
import subprocess


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def check_standby(session):
    """Check the latched page independently of the guest's power state."""
    from board import HEIGHT, WIDTH

    board = session.board
    require(session.page == "Asleep" and not board.picture and not board.raster,
            "Standby left a source active")
    require(board.osd == b"\x00\x00\x00\xff" * (WIDTH * HEIGHT), "Standby did not cover the full screen")


def select(session, until, port):
    old = len(session.board.log)
    session.view.inputs.setCurrentIndex(port)
    session.view.inputs.activated.emit(port)
    until(lambda: not session.job and f"LUMO page Input focus {port} selected {port}" in session.board.log[old:],
          f"phone selection of HDMI {port + 1}")
    require(session.view.port.currentIndex() == port, "Source editor did not follow input selection")
    return old


def reboot(session, until, keep):
    """Confirm the previous board stopped and a new primary image booted."""
    view, previous = session.view, session.board
    index = view.restart.findData(keep)
    require(index >= 0 and view.restart.isEnabled() and view.restart.model().item(index).isEnabled(),
            "Restart unavailable")
    view.restart.setCurrentIndex(index)
    view.restart.activated.emit(index)
    until(lambda: session.board is not previous and session.ready, "cold boot", 30)
    board = session.board
    require(previous.cpu.poll() is not None and "LUMO primary" in board.log,
            "The old guest did not stop before a fresh primary boot")
    return board


def reboot_and_pair(session, until, show, *, keep, destination="Home"):
    """Boot a new virtual board and pair a new test phone over Wi-Fi."""
    import os

    view = session.view
    board = reboot(session, until, keep)
    require(session.page == "Setup" and not session.paired and not session.pending
            and not session.capture.epoch and not view.listen.isChecked() and view.wifi.isChecked(),
            "Cold boot retained transient state")
    show()
    view.panel["Input"].click()
    until(lambda: session.page == "Connect" and "LUMO remote ready" in board.log, "new connection")
    before = session.frames
    view.submit.click()
    until(lambda: session.pending and session.frames > before, "fresh PIN display")
    require("LUMO disposable pairing fixture" in board.log, "Expected an isolated test image")
    show()
    view.pin.setText(os.environ["LAB_TEST_DIGITS"])
    view.submit.click()
    until(lambda: session.paired and session.page == destination, "pairing after restart")
    show()


def add_chapters(path, names, seconds):
    """Chapters of this length. One without a name gets none in the file."""
    marks = Path("chapters.txt")
    marks.write_text(";FFMETADATA1\n" + "".join(
        f"[CHAPTER]\nTIMEBASE=1/1\nSTART={at * seconds}\nEND={(at + 1) * seconds}\n"
        + (f"title={name}\n" if name else "") for at, name in enumerate(names)), "utf-8")
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-i", str(marks), "-map", "0", "-c", "copy",
                    "-map_chapters", "1", "chapters.mkv"], check=True)
    Path("chapters.mkv").replace(path)
