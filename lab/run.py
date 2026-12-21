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

from apps import Apps
from board import Board
from library import Library
from pairing import KEEP_PHONE, PairingStore
from phone import Declined, Phone
from PySide6.QtWidgets import QApplication
from sound import Capture, Preview
from window import Window


class Session:
    def __init__(self, stack, products, scenario, library=None, sender=None):
        self.products = products
        self.library = library
        self.scenario = scenario
        self.sender = sender
        self.view = Window(self, scenario)
        self.view.foreground()
        stack.callback(self.view.close)
        self.guest = stack.enter_context(contextlib.ExitStack())
        self.pairing = PairingStore(stack)
        self.apps = Apps(products)
        if scenario == "app-exit":
            from check_apps import failure_page
            self.apps.page = failure_page()
        self.preview = Preview()
        stack.callback(self.preview.close)
        self.view.listen.toggled.connect(self.listen)
        self.pool = stack.enter_context(concurrent.futures.ThreadPoolExecutor(max_workers=1))
        self.boot()

    def boot(self, preferences=None, phone=None, installed=None):
        self.job = None
        self.ready = False
        self.error = None
        self.frames = 0
        self.page = "Setup"
        self.focus = 0
        self.text_focus = False
        self.selected = 0
        self.restarting = None
        self.interacting_until = 0
        self.paired = False
        self.reconnect = phone is not None
        self.previous = None
        self.pending = False
        self.expires = 0
        self.power = True
        self.refresh()
        self.board = Board(self.guest, self.products, self.apps, self.scenario, self.library,
                           preferences, self.pairing, installed)
        for i, source in enumerate(self.view.sources):
            if source.motion.isChecked():
                self.board.monitor.motion(i, True)
            if source.word():
                self.plug(i, source.word(), source.audio.currentIndex() if source.word() > 1 else 0)
        self.capture = Capture(self.board.ram)
        self.recording = [] if self.scenario in ("clip", "hd", "tracks", "stream", "transcode", "uhd", "uhd-long", "uhd-seek", "jellyfin-tv") else None
        self.mobile = phone or Phone(self.board, False)

    def restart(self, index):
        keep = self.view.restart.itemData(index)
        self.view.restart.setCurrentIndex(-1)
        if keep == KEEP_PHONE and not (self.paired and self.pairing.available):
            return
        if self.view.restart.isEnabled() and keep is not None:
            self.restarting = keep
            self.ready = False
            self.refresh()

    def cold_start(self):
        # Keep the phone only on request. Always close the old CPUs,
        # links and guest RAM before starting a fresh guest.
        preferences = self.board.preferences() if self.restarting else None
        installed = self.board.installed() if self.restarting else None
        phone = self.mobile if self.restarting == KEEP_PHONE else None
        if phone is not None:
            self.pairing.keep(self.board.ram)
        else:
            self.pairing.reset()
        self.view.listen.setChecked(False)
        self.view.infrared.setChecked(False)
        self.view.pin.clear()
        if phone is None:
            self.view.wifi.setChecked(True)
        self.view.status.setText("Restarting …")
        self.view.screen.setText("Starting U-Boot and Linux …")
        self.view.message.setText("Waiting for this TV to restart…" if phone else "Pair again after the TV starts.")
        self.view.repaint()
        self.guest.close()
        self.boot(preferences, phone, installed)

    def refresh(self):
        receiving = (self.library is not None and self.sender is None and self.focus == self.view.inputs.count() + 1
                     and self.page in ("Library", "Player", "Paused"))
        self.view.refresh(self.ready, self.job is not None, self.pending, self.paired,
                          self.page == "SignIn", receiving, self.text_focus, self.page == "Manual")
        restart = self.view.restart
        restart.model().item(restart.findData(KEEP_PHONE)).setEnabled(self.paired and self.pairing.available)
        restart.setEnabled(
            self.ready and self.job is None and not self.pending and self.previous is None
            and self.page in ("Setup", "Home", "About", "Input", "Asleep", "Apps")
        )
        if self.paired:
            source = self.view.inputs.itemText(self.selected) if self.page == "Input" else self.page
            if self.page == "Browser" and self.focus == self.view.inputs.count() + 2:
                source = "Watchlist"
            link = self.view.group.checkedButton().text()
            self.view.status.setText(f"{link}   ·   {source}")

    def guide(self):
        if self.page == "Input" and self.selected < len(self.view.sources):
            source = self.view.sources[self.selected]
            if source.word() <= 1:
                text = "Choose a test pattern below the TV. Press Info for signal details."
            elif source.word() & 255 == 63:
                text = "This timing tests the unsupported signal screen. Choose 60 Hz or less for video."
            elif source.motion.isChecked():
                number = self.selected + 1
                marks = "One black mark identifies" if number == 1 else f"{number} black marks identify"
                text = f"{marks} HDMI {number}. Press Info for signal details."
            else:
                text = "Select Motion for a moving target. Press Info for signal details."
        elif self.page == "Input":
            text = "This socket has no virtual source yet. Press Back to choose another."
        elif self.page == "Home" and self.focus >= self.view.inputs.count():
            text = {
                0: "OK plays First Light. Press → for apps or ↓ for inputs.",
                1: "OK opens Jellyfin. Press → to manage apps.",
                2: "Press OK to open your offline Watchlist.",
                3: "Press OK to install or manage apps.",
                4: "Press OK to visit the local Movie night page.",
            }.get(self.focus - self.view.inputs.count(), "Choose an app.")
        elif self.page == "Apps":
            text = "← → choose an app. ↑ ↓ choose an action. OK selects. Back cancels."
        elif self.text_focus:
            text = "Send up to 24 characters. Send an empty field to clear it."
        elif self.page == "Browser":
            text = "↑ ↓ move between controls. OK selects. Back leaves the page."
        elif self.page == "Opening":
            text = "Opening the page…"
        elif self.page == "AppError":
            text = "Press Back to go Home or OK to retry."
        elif self.page == "SignIn":
            text = "Use the six digits on the TV, or press ↓ to sign in by name."
        elif self.page == "Manual":
            text = "Choose Fill Guest, then Sign in. Use only the lab account."
        elif self.page == "Authorizing":
            text = "Signing in to the private library…"
        elif self.page == "Library":
            text = "↑ ↓ choose a film. Use ← → for available versions. OK plays."
        elif self.page == "Download":
            text = "Loading from the private library. Press Back to cancel."
        elif self.page == "LibraryError":
            text = "OK reopens the library. Back returns Home."
        elif self.page == "Asleep":
            text = "Press Power to wake the TV."
        elif self.page == "About":
            text = "Wake on Home with ← or the last input with →. OK replaces this phone."
        elif self.page == "Player":
            text = "OK pauses. ← → seek. ↑ changes captions. Info shows format and available audio tracks."
        elif self.page == "Paused":
            text = "OK resumes. ↑ changes caption size. ↓ hides captions. Back stops the film."
        elif self.page == "PlayerError":
            text = "Press OK to try again, or Back to return Home."
        elif self.library:
            text = "Press ↑ then → to find Apps or Jellyfin."
        else:
            text = "Press ↑ then OK for First Light, or select an input."
        self.view.message.setText(text)

    def listen(self, enabled):
        if not enabled:
            self.preview.close()

    def audio(self):
        blocks = self.capture.read()
        if self.recording is not None:
            self.recording.extend(blocks)
        if self.view.listen.isChecked():
            try:
                self.preview.play(self.capture, blocks)
            except (ImportError, RuntimeError, ValueError, OSError) as exc:
                self.view.listen.setChecked(False)
                message = ("Install Qt Multimedia to hear the film." if isinstance(exc, ImportError)
                           else str(exc))
                self.view.message.setText(message)

    def press(self, name):
        if self.ready and self.board.press(name):
            self.interacting_until = time.monotonic() + 0.15
            self.view.status.setText(f"Rear panel   ·   {name}")

    def lift(self, name):
        if self.ready:
            self.board.lift(name)

    def plug(self, port, word, audio):
        self.board.plug(port, word, audio)
        if self.paired and self.page == "Input" and self.selected == port:
            self.guide()

    def motion(self, port, enabled):
        self.board.monitor.motion(port, enabled)
        if self.paired and self.page == "Input" and self.selected == port:
            self.guide()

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

    def fill_guest(self):
        if self.paired and self.page == "Manual" and self.library and self.library.guest_password:
            self.view.username.setText("Guest")
            self.view.password.setText(self.library.guest_password)

    def login(self):
        if not self.paired or self.page != "Manual" or self.job or not self.library:
            return
        name, password = self.view.username.text(), self.view.password.text()
        self.view.password.clear()
        if name != "Guest" or password != self.library.guest_password:
            self.view.message.setText("Use Fill Guest for this temporary account.")
            return
        self.background("login", self.mobile.login, name, password)

    def send_text(self):
        if self.paired and self.text_focus and not self.job:
            self.background("text", self.mobile.text, self.view.typing.text())

    def authorize(self):
        if not self.paired or self.job or self.page != "SignIn" or self.library is None:
            return
        code = self.view.link.text()
        if len(code) != 6:
            self.view.message.setText("Enter the six digits on the TV.")
            return
        self.view.link.clear()
        self.background("authorize", self.library.authorize, code)

    def play_on(self, index):
        action = self.view.jellyfin.itemData(index)
        self.view.jellyfin.setCurrentIndex(-1)
        if not self.paired or self.job or self.library is None or not action:
            return
        self.background("play_on", self.library.remote, action)

    def key(self, codeset, code, name, _checked=False):
        if not self.paired or self.job:
            return
        self.interacting_until = time.monotonic() + 0.15
        if self.view.infrared.isChecked():
            self.board.ir(name)
            self.view.status.setText(f"Infrared   ·   {name}")
        else:
            if codeset == 11:
                code = 0 if self.power else 1
            self.background("key", self.mobile.key, codeset, code)

    def select(self, index):
        name = self.view.inputs.itemText(index)
        self.view.inputs.setCurrentIndex(-1)
        if not self.paired or self.job or not name:
            return
        self.interacting_until = time.monotonic() + 0.15
        if self.view.infrared.isChecked():
            self.board.ir(name.lower().replace("-", ""))
        else:
            self.background("select", self.mobile.select, name)

    def reset(self, message):
        self.view.pin.clear()
        self.pending = False
        self.expires = 0
        self.view.message.setText(message)
        self.refresh()

    def finish(self):
        job, self.job = self.job, None
        try:
            result = job.result()
        except Declined as exc:
            self.error = "Request declined"
            if self.action == "reconnect":
                self.lost_phone()
            elif self.action == "pair" and str(exc) == "PAIRING_DENIED" and self.page == "Connect":
                self.view.message.setText("Check the PIN on the TV and try again.")
            elif self.action == "login":
                self.view.message.setText("Return to sign-in and choose Fill Guest.")
            elif self.action == "text":
                self.view.message.setText("Select the text field on the TV first.")
            elif str(exc) in ("BLOCKED", "MAX_CHALLENGES_EXCEEDED"):
                self.reset("Wait 90 seconds before trying again.")
            elif str(exc) == "BUSY":
                self.reset("A PIN is already showing. Press Input on the TV to cancel it.")
            elif self.action == "cancel":
                self.reset("Pairing cancelled.")
            elif str(exc) in ("INPUT_CHANGED", "INVALID_HASHVAL"):
                self.view.message.setText("The input changed. Choose an input again.")
            elif self.action == "select":
                self.view.message.setText("Wake the TV and try switching inputs again.")
            else:
                self.reset("Select the same connection on the TV and press Input.")
        except (OSError, ValueError, KeyError, IndexError, TypeError, http.client.HTTPException):
            if self.action == "reconnect":
                self.error = "Virtual connection failed"
                self.lost_phone()
            elif self.action in ("authorize", "play_on", "login"):
                self.error = "Jellyfin unavailable"
                self.view.message.setText("Jellyfin is unavailable. Use Home to return to the TV.")
            else:
                self.error = "Virtual connection failed"
                self.reset("Unable to connect. Check the selected connection on the TV.")
        else:
            if self.action == "play_on" and not result:
                self.view.message.setText("Waiting for the Jellyfin player. Try again in a moment.")
            elif self.action == "authorize" and self.page == "SignIn":
                self.view.message.setText("Approved. Opening Jellyfin…" if result
                                          else "Check the six digits on the TV and try again.")
            elif self.action in ("key", "select", "text"):
                self.guide()
            elif self.action == "reconnect":
                self.paired = True
                if self.page == "Input" and self.selected < len(self.view.sources):
                    self.view.port.setCurrentIndex(self.selected)
                self.reset("Phone reconnected. Press Menu for TV settings.")
            elif self.action == "start":
                self.pending = True
                self.expires = time.monotonic() + 90
                self.view.message.setText("Enter the four digits shown on the TV.")
            elif self.action == "pair":
                self.previous = None
                self.paired = True
                self.reset("Paired. Press ↑ then → to find Apps or Jellyfin." if self.library
                           else "Paired. Press ↑ then OK to play First Light.")
                if self.page == "Input":
                    self.guide()
            elif self.action == "cancel":
                self.reset("Pairing cancelled.")
        self.refresh()
        if self.pending:
            self.view.pin.setFocus()

    def lost_phone(self):
        self.mobile = Phone(self.board, False)
        self.view.wifi.setChecked(True)
        self.reset("Pairing unavailable. Select a connection on the TV to pair again." if self.page == "Setup" else
                   "Couldn’t reconnect. Hold Input on the TV to pair again.")

    def tick(self):
        QApplication.processEvents()
        if not self.view.isVisible():
            raise InterruptedError("Window closed")
        if self.sender:
            self.sender.tick()
        if self.restarting is not None:
            self.cold_start()
        board = self.board
        if board.tick():
            lines = [line for line in board.log.splitlines() if line.startswith("LUMO page ")]
            if lines and len(lines[-1].split()) == 7:
                _, _, page, _, focus, _, selected = lines[-1].split()
                changed = (self.page, self.focus, self.selected) != (page, int(focus), int(selected))
                self.page, self.focus, self.selected = page, int(focus), int(selected)
                focus = board.log.rfind("LUMO web input on") > board.log.rfind("LUMO web input off")
                focus = focus and page in ("Browser", "Library")
                changed |= self.text_focus != focus
                self.text_focus = focus
                self.power = self.page != "Asleep"
                if changed and self.paired:
                    # Follow a new TV selection without changing any of
                    # the generators. The user can still edit another port.
                    if page == "Input" and self.selected < len(self.view.sources):
                        self.view.port.setCurrentIndex(self.selected)
                    self.guide()
                    self.refresh()
        self.audio()
        frame = board.frame
        if planes := board.planes():
            self.view.show_frame(*planes)
        if frame != board.frame:
            self.frames += 1
            if self.frames == 1:
                self.first = time.monotonic() - board.started
                self.view.status.setText(f"First picture   ·   {self.first:.2f} s")
                print(f"First guest frame in {self.first:.2f} s", flush=True)
        if not self.ready and self.frames and board.cpu51 and "LUMO first frame" in board.log:
            restored = self.reconnect and "LUMO phone restored" in board.log
            marker = "LUMO Bluetooth ready" if self.mobile.bluetooth else "LUMO remote ready"
            # A lost phone service must not strand the owner on a live
            # screen with the rear contacts and reset control disabled.
            available = marker in board.log
            if not restored or available or time.monotonic() - board.started >= 15:
                self.ready = True
                if restored and available:
                    self.view.message.setText("Reconnecting to this TV…")
                    self.background("reconnect", self.mobile.reconnect, board)
                elif self.reconnect:
                    self.lost_phone()
                self.reconnect = False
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
        # Hand a newly latched picture back to Qt immediately. Poll more
        # often just after input, even if the phone has already received
        # its reply. The display can latch later than the acknowledgement.
        if frame == board.frame:
            time.sleep(0.003 if board.picture or time.monotonic() < self.interacting_until else 0.012)

    def run(self):
        while True:
            self.tick()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("products", type=Path, help="Directory from the open firmware build")
    parser.add_argument("--library", type=Path, help="Verified optional server archive directory")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--transcode", action="store_true", help="Offer only the 4K HDR10 Blue Hour source")
    mode.add_argument("--uhd", action="store_true", help="Use the optional virtual 4K HDR10 engine")
    mode.add_argument("--sender", action="store_true", help="Attach the official Jellyfin phone app")
    mode.add_argument("--check", choices=["sender",
        "panel", "switch", "hold", "hdmi", "hdmi5", "motion", "audio", "clip", "hd", "tracks", "stream", "transcode", "uhd", "uhd-long", "uhd-seek", "jellyfin-tv", "apps", "login", "offline", "app-exit",
        "wifi", "bluetooth", "focus-wifi", "focus-bluetooth", "restart", "reconnect-wifi", "reconnect-bluetooth",
        "fallback", "corrupt", "unmarked",
    ])
    args = parser.parse_args()
    app = QApplication([])
    if app.platformName() in {"offscreen", "minimal", "vnc"} and not args.check:
        raise SystemExit("Use a visible desktop for an interactive session")
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    with contextlib.ExitStack() as stack:
        scenario = args.check
        if args.sender or args.uhd or args.transcode:
            scenario = "sender" if args.sender else "uhd" if args.uhd else "transcode"
        library = Library(stack, args.library, scenario=scenario) if args.library else None
        sender = None
        if scenario == "sender":
            from sender import Sender
            if not library:
                parser.error("The Android sender requires the private library")
            sender = Sender(stack, args.library, library)
        session = Session(stack, args.products, args.check, library, sender)
        try:
            if args.check:
                from checks import check
                check(session, args.check)
            else:
                session.run()
        except (KeyboardInterrupt, InterruptedError):
            if args.check:
                raise SystemExit("Check cancelled") from None
        except (RuntimeError, OSError, ValueError) as exc:
            for entry in session.board.log.splitlines()[-24:]:
                if entry.startswith("LUMO "):
                    print(entry, file=sys.stderr)
            raise SystemExit(str(exc)) from None


if __name__ == "__main__":
    main()
