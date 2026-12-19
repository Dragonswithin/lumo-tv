# SPDX-License-Identifier: GPL-2.0-or-later
"""Targeted, visible checks. The normal interactive image has no test PIN."""

import os
import time


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def check(session, case):
    board, view = session.board, session.view

    def until(condition, label, timeout=15):
        end = time.monotonic() + timeout
        while not condition():
            session.tick()
            require(not session.error, f"{label} failed")
            if time.monotonic() >= end:
                raise TimeoutError(f"Timed out waiting for {label}")

    def show(seconds=0.55):
        deadline = time.monotonic() + seconds
        until(lambda: time.monotonic() >= deadline, "display")

    def press(name):
        count = session.frames
        view.panel[name].click()
        until(lambda: session.frames == count + 1, name)
        show()

    if case == "unmarked":
        show(2)
        require(not board.frame and not board.cpu51 and not board.log.strip()
                and os.pread(board.ram, 64, 0x2000000) == bytes(64),
                "Unmarked boot went past the first stage")
    elif case == "corrupt":
        until(lambda: "LUMO no bootable image" in board.log, "both images to be rejected")
        require(not board.frame and "LUMO init" not in board.log, "Bad image started")
    else:
        until(lambda: session.ready, "controller and display")
        show()
        if case == "fallback":
            require("LUMO primary rejected" in board.log and "LUMO reserve" in board.log,
                    "Reserve boot was not observed")
        else:
            require("LUMO primary" in board.log and "LUMO reserve" not in board.log, "Unexpected boot path")
        if case == "panel":
            first = view.screen.pixmap().toImage()
            press("Volume -")
            second = view.screen.pixmap().toImage()
            require(first != second, "Focus did not move")
            press("Input")
            nearby = view.screen.pixmap().toImage()
            require(session.page == "Connect", "Input did not confirm Bluetooth")
            press("Input")
            require(second == view.screen.pixmap().toImage(), "Back did not restore focus")
            press("Volume +")
            require(first == view.screen.pixmap().toImage(), "Volume Up did not restore Wi-Fi")
            press("Input")
            require(session.page == "Connect" and nearby != view.screen.pixmap().toImage(),
                    "The connection screens were not distinct")
            require("LUMO key 1 " not in board.log, "Panel check received infrared")
        if case == "switch":
            press("Volume -")
            view.ble.click()
            for i in range(3):
                press("Input")
                if i != 1:
                    until(lambda count=1 + i // 2: board.log.count("LUMO Bluetooth ready") == count, "Bluetooth start")
                old = session.frames
                view.submit.click()
                until(lambda old=old: session.pending and session.frames > old, "PIN display")
                require("LUMO disposable pairing fixture" not in board.log, "Use the interactive image")
                show()
                if i == 1:
                    old = session.frames
                    view.cancel.click()
                    until(lambda old=old: not session.pending and session.frames > old, "phone cancellation")
                press("Input")
                require(not session.pending and session.page == "Setup", "Stale pairing screen")
                if i == 0:
                    until(lambda: "LUMO Bluetooth idle" in board.log, "Bluetooth stop")
                    disconnect = session.pool.submit(board.radio.call, board.radio.peer.disconnect())
                    until(disconnect.done, "LE disconnect")
                    disconnect.result()
                    press("Volume +")
                    view.wifi.click()
                if i == 1:
                    press("Volume -")
                    view.ble.click()
            require("LUMO page Home" not in board.log, "A cancelled request paired")
        if case in ("wifi", "bluetooth", "hold"):
            if case == "bluetooth":
                require(board.network is None, "Bluetooth check requires a disconnected LAN")
                press("Volume -")
                view.ble.click()
            press("Input")
            marker = "LUMO Bluetooth ready" if case == "bluetooth" else "LUMO remote ready"
            until(lambda: marker in board.log, marker)
            previous = session.frames
            view.submit.click()
            until(lambda: session.pending and session.frames > previous, "displayed PIN")
            require("LUMO disposable pairing fixture" in board.log, "A test-only image is required")
            show()
            view.pin.setText(os.environ["LAB_TEST_DIGITS"])
            view.submit.click()
            until(lambda: session.paired and session.page == "Home", "pairing")
            show()
            if case == "hold":
                for target in ("Setup", "Home"):
                    n = session.frames
                    start = time.monotonic()
                    button = view.panel["Input"]
                    button.setDown(True)
                    button.pressed.emit()
                    until(lambda: board.held == "Input", "Input down")
                    until(lambda wanted=target: session.page == wanted, "held Input", 7)
                    button.released.emit()
                    button.setDown(False)
                    print(f"Input held for {time.monotonic() - start:.2f} s to open {target}")
                    show()
                    require(session.frames == n + 1 and session.page == target, "Hold also caused a tap")
            view.keys["right"].click()
            until(lambda: "LUMO page Home focus 1 selected 0" in board.log and not session.job, "phone Right")
            show()
            view.keys["ok"].click()
            until(lambda: "LUMO page Input focus 1 selected 1" in board.log and not session.job, "phone OK")
            query = "/menu_native/dynamic/tv_settings/devices/current_input"
            result = session.pool.submit(session.mobile.request, query, authorized=True)
            until(result.done, "input read-back")
            require(result.result()["ITEMS"][0]["VALUE"] == "HDMI-2", "Input did not change")
            require("LUMO key 1 " not in board.log, "Unexpected infrared")
            show()
    print(f"{case} passed, {session.frames} guest frames", flush=True)
