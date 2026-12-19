# SPDX-License-Identifier: GPL-2.0-or-later
"""Run the open firmware with a visible TV and a private phone beside it."""

import argparse
import concurrent.futures
import contextlib
import http.client
import signal
import sys
import time
from pathlib import Path

from board import Board
from phone import Declined, Phone
from PySide6.QtWidgets import QApplication
from window import Window


class Session:
    def __init__(self, stack, products, scenario):
        self.job = None
        self.ready = False
        self.error = None
        self.frames = 0
        self.page = "Setup"
        self.view = Window(self, scenario)
        self.view.foreground()
        stack.callback(self.view.close)
        self.board = Board(stack, products, scenario)
        self.pool = stack.enter_context(concurrent.futures.ThreadPoolExecutor(max_workers=1))
        self.mobile = Phone(self.board, False)
        self.paired = False
        self.previous = None
        self.pending = False
        self.expires = 0
        self.power = True
        self.refresh()

    def refresh(self):
        self.view.refresh(self.ready, self.job is not None, self.pending, self.paired)

    def press(self, name):
        if self.ready and self.board.press(name):
            self.view.status.setText(f"Rear panel   ·   {name}")

    def lift(self, name):
        if self.ready:
            self.board.lift(name)

    def wifi(self):
        self.mobile = Phone(self.board, False)

    def bluetooth(self):
        self.mobile = Phone(self.board, True)

    def background(self, action, fn, *args):
        if self.job is None:
            self.error = None
            self.action = action
            self.job = self.pool.submit(fn, *args)
            self.refresh()

    def submit(self):
        if not self.ready or self.job or self.paired:
            return
        if self.pending:
            digits = self.view.pin.text()
            if len(digits) != 4:
                self.view.message.setText("Enter the four digits shown on the TV.")
                return
            self.view.pin.clear()
            self.view.message.setText("Checking the PIN …")
            self.background("pair", self.mobile.pair, digits)
        else:
            self.view.message.setText("Looking for Lumo TV …")
            self.background("start", self.mobile.start)

    def cancel(self):
        self.view.pin.clear()
        self.background("cancel", self.mobile.cancel)

    def key(self, codeset, code, name, _checked=False):
        if not self.paired or self.job:
            return
        if self.view.infrared.isChecked():
            self.board.ir(name)
            self.view.status.setText(f"Infrared   ·   {name}")
        else:
            if codeset == 11:
                code = 0 if self.power else 1
            self.background("key", self.mobile.key, codeset, code)

    def reset(self, message):
        self.view.pin.clear()
        self.pending = False
        self.expires = 0
        self.view.message.setText(message)
        self.refresh()

    def finish(self):
        job, self.job = self.job, None
        try:
            job.result()
        except Declined as exc:
            self.error = "Request declined"
            if self.action == "pair" and str(exc) == "PAIRING_DENIED" and self.page == "Connect":
                self.view.message.setText("Check the PIN on the TV and try again.")
            elif str(exc) in ("BLOCKED", "MAX_CHALLENGES_EXCEEDED"):
                self.reset("Wait 90 seconds before trying again.")
            elif str(exc) == "BUSY":
                self.reset("A PIN is already showing. Press Input on the TV to cancel it.")
            elif self.action == "cancel":
                self.reset("Pairing cancelled.")
            else:
                self.reset("Select the same connection on the TV and press Input.")
        except (OSError, ValueError, KeyError, IndexError, TypeError, http.client.HTTPException):
            self.error = "Virtual connection failed"
            self.reset("Unable to connect. Check the selected connection on the TV.")
        else:
            if self.action == "start":
                self.pending = True
                self.expires = time.monotonic() + 90
                self.view.message.setText("Enter the four digits shown on the TV.")
            elif self.action == "pair":
                self.previous = None
                self.paired = True
                self.reset("Paired with Lumo TV. Try the arrow keys and OK.")
            elif self.action == "cancel":
                self.reset("Pairing cancelled.")
        self.refresh()
        if self.pending:
            self.view.pin.setFocus()

    def tick(self):
        QApplication.processEvents()
        if not self.view.isVisible():
            raise InterruptedError("Window closed")
        board = self.board
        if board.tick():
            lines = [line for line in board.log.splitlines() if line.startswith("LUMO page ")]
            if lines and len(lines[-1].split()) == 7:
                self.page = lines[-1].split()[2]
                self.power = self.page != "Asleep"
        pixels = board.pixels()
        if pixels is not None:
            self.view.show_frame(pixels)
            self.frames += 1
            if self.frames == 1:
                self.first = time.monotonic() - board.started
                self.view.status.setText(f"First picture   ·   {self.first:.2f} s")
                print(f"First guest frame in {self.first:.2f} s", flush=True)
        if not self.ready and self.frames and board.cpu51 and "LUMO first frame" in board.log:
            self.ready = True
            self.refresh()
        if self.job and self.job.done():
            self.finish()
        if not self.job and self.page == "Setup" and self.paired:
            # The phone beside the TV now represents a second device. Keep
            # the first one until the new pairing actually completes.
            self.previous = self.mobile, self.view.ble.isChecked()
            self.mobile = Phone(board, self.view.ble.isChecked())
            self.paired = False
            self.view.infrared.setChecked(False)
            self.reset("Choose a connection. Hold Input to keep the current phone.")
        if not self.job and self.previous and self.page not in ("Setup", "Connect"):
            self.mobile, bluetooth = self.previous
            self.previous = None
            (self.view.ble if bluetooth else self.view.wifi).setChecked(True)
            self.paired = True
            self.reset("The original phone is still paired.")
        if self.pending and not self.job and self.page != "Connect":
            self.reset("Pairing cancelled on the TV.")
        elif self.pending and not self.job and time.monotonic() >= self.expires:
            self.reset("The PIN expired. Tap Add a TV to try again.")
        if not self.ready and time.monotonic() - board.started > 18:
            raise TimeoutError("No guest picture")
        time.sleep(0.012)

    def run(self):
        while True:
            self.tick()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("products", type=Path, help="Directory from the open firmware build")
    parser.add_argument("--check", choices=["panel", "switch", "hold", "wifi", "bluetooth", "fallback", "corrupt", "unmarked"])
    args = parser.parse_args()
    app = QApplication([])
    if app.platformName() in {"offscreen", "minimal", "vnc"}:
        raise SystemExit("Use a visible desktop for emulator checks")
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    with contextlib.ExitStack() as stack:
        session = Session(stack, args.products, args.check)
        try:
            if args.check:
                from checks import check
                check(session, args.check)
            else:
                session.run()
        except (KeyboardInterrupt, InterruptedError):
            if args.check:
                raise SystemExit("Check cancelled")
        except (RuntimeError, OSError, ValueError) as exc:
            for entry in session.board.log.splitlines()[-24:]:
                if entry.startswith("LUMO "):
                    print(entry, file=sys.stderr)
            raise SystemExit(str(exc)) from None


if __name__ == "__main__":
    main()
