# SPDX-License-Identifier: GPL-2.0-or-later
"""Owner-initiated restart and phone replacement with disposable lab identities."""
import os
from functools import partial
from unittest.mock import patch

from check_helpers import reboot, require, select
from pairing import KEEP_PHONE, transfer


def reconnect(session, until, show, bluetooth_only):
    view = session.view

    def key(name, page):
        view.keys[name].click()
        until(lambda: not session.job and session.page == page, name)

    def retain(page):
        phone = session.mobile
        board = reboot(session, until, KEEP_PHONE)
        until(lambda: session.paired and not session.job and session.page == page, "verified reconnect")
        require(session.mobile is phone and view.ble.isChecked() == phone.bluetooth
                and not session.pending and not view.pin.isVisible() and not view.infrared.isChecked()
                and "LUMO phone restored" in board.log and "LUMO disposable pairing fixture" not in board.log,
                "Cold boot requested another PIN or changed phones")
        if bluetooth_only:
            require(board.network is None, "Bluetooth reconnect unexpectedly used a LAN helper")
        if page == "Input":
            until(lambda: board.picture and board.inputs().get("active") == 5,
                  "moving HDMI 5 after retained boot")
        key("home", "Home")
        current = session.focus
        key("right", "Home")
        until(lambda: session.focus == current + 1, "authenticated Right after restart")
        key("left", "Home")
        until(lambda: session.focus == current, "authenticated Left after restart")
        print(f"Paired {view.group.checkedButton().text()} phone returned to {page} without another PIN",
              flush=True)

    def hold(page):
        button = view.panel["Input"]
        button.setDown(True)
        button.pressed.emit()
        try:
            until(lambda: session.board.held == "Input", "Input down")
            until(lambda: session.page == page, "rear Input hold", 7)
        finally:
            button.released.emit()
            button.setDown(False)
        show()

    def start_bluetooth():
        view.ble.click()
        view.panel["Input"].click()
        until(lambda: session.page == "Connect" and "LUMO Bluetooth ready" in session.board.log,
              "replacement Bluetooth setup")
        view.submit.click()
        until(lambda: session.pending, "replacement PIN")
        require(not view.restart.isEnabled(), "Pending PIN can survive restart")
        show()

    def confirm_bluetooth():
        view.pin.setText(os.environ["LAB_TEST_DIGITS"])
        view.submit.click()
        until(lambda: session.paired and session.page == "Home" and not session.previous,
              "completed replacement")
        require(session.mobile.bluetooth, "Replacement used the wrong transport")

    def add_phone():
        key("menu", "About")
        key("ok", "Setup")
        until(lambda: session.previous and not session.paired, "second phone")
        require(not view.restart.isEnabled(), "Incomplete replacement can be retained")
        view.panel["Volume -"].click()
        show()
        start_bluetooth()

    if bluetooth_only:
        retain("Home")
        # The TV has a valid record, but the old phone loses its link
        # during verification. Recover from the rear panel without a LAN.
        old = session.mobile
        failure = "Virtual connection failed"
        interrupted = partial(until, allowed_error=failure)
        with patch.object(old, "request", side_effect=OSError("Link interrupted")) as request:
            board = reboot(session, interrupted, KEEP_PHONE)
            interrupted(lambda: not session.job, "interrupted reconnect")
            request.assert_called_once_with("/state/device/power_mode", authorized=True)
        require(session.error == failure and "Hold Input" in view.message.text(), "Missing recovery prompt")
        session.error = None
        require("LUMO phone restored" in board.log and board.network is None and session.page == "Home"
                and not session.paired and not session.pending and session.mobile is not old
                and view.panel["Input"].isEnabled() and view.restart.isEnabled()
                and not view.keys["home"].isEnabled() and not view.infrared.isEnabled()
                and not view.restart.model().item(view.restart.findData(KEEP_PHONE)).isEnabled(),
                "Failed reconnect left the remote active or disabled local recovery")
        hold("Setup")
        start_bluetooth()
        confirm_bluetooth()
        key("right", "Home")
        until(lambda: session.focus == 1, "new phone control")
        print("Interrupted reconnect recovered using rear Input and explicit Bluetooth pairing", flush=True)

        def unavailable(source, *args):
            if source == session.pairing.key:
                raise OSError("Optional storage unavailable")
            transfer(source, *args)

        with patch("pairing.transfer", side_effect=unavailable):
            board = reboot(session, until, KEEP_PHONE)
        require(not session.pairing.available and "LUMO phone restored" not in board.log
                and not session.paired and session.page == "Setup", "Unavailable storage blocked setup")
        view.panel["Volume -"].click()
        show()
        start_bluetooth()
        confirm_bluetooth()
        require(view.restart.isEnabled() and view.keys["home"].isEnabled()
                and not view.restart.model().item(view.restart.findData(KEEP_PHONE)).isEnabled(),
                "The phone cannot operate independently of optional storage")
        print("Bluetooth pairing worked with retention unavailable", flush=True)
    else:
        view.port.setCurrentIndex(4)
        view.sources[4].mode.setCurrentIndex(2)
        view.sources[4].motion.click()
        select(session, until, 4)
        until(lambda: session.board.picture, "initial moving HDMI 5")
        key("menu", "About")
        key("right", "About")
        show()
        retain("Input")
        original = session.mobile
        add_phone()
        hold("Home")
        require(session.mobile is original and session.paired and not session.pending,
                "Abandoning the replacement lost the current phone")
        retain("Input")
        add_phone()
        confirm_bluetooth()
        require(session.mobile is not original, "Phone was not replaced")
        retain("Input")
        print("Cancelled replacement kept Wi-Fi. Confirmed replacement kept Bluetooth.", flush=True)
        # Model the loss of the optional RAM store during a cold boot.
        # Settings are still present. They must never grant access.
        with patch.object(session.pairing, "keep", return_value=None):
            board = reboot(session, until, KEEP_PHONE)
        require(session.page == "Setup" and not session.paired and not session.pending
                and "LUMO phone restored" not in board.log and not board.raster
                and view.submit.isEnabled() and not view.keys["home"].isEnabled(),
                "Missing record did not return to explicit setup")
        show()
        print("Missing pairing record returned to setup without an automatic PIN request", flush=True)

    old = session.mobile
    board = reboot(session, until, False)
    require(session.mobile is not old and not session.paired and not session.pending
            and session.page == "Setup" and view.wifi.isChecked() and not board.raster
            and session.selected == 0 and session.focus == 0 and "LUMO phone restored" not in board.log
            and not view.restart.model().item(view.restart.findData(KEEP_PHONE)).isEnabled(),
            "Reset kept the phone or last input")
    show()
    print("Reset returned to connection choices with the phone forgotten", flush=True)
