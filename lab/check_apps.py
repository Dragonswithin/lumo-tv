# SPDX-License-Identifier: GPL-2.0-or-later
"""One browser and Jellyfin lifecycle, using the visible phone and ARM guest."""
import json
import os
import re
import struct
from time import monotonic

from apps import BLOCK, STORAGE, STORE, content, framed
from check_helpers import reboot, require
from pairing import KEEP_PHONE
from sound import BASE


def failure_page():
    """Only the app-exit scenario gets these intentionally broken callbacks."""
    page = json.loads(content())
    page["script"] += """
    title.textContent = "App recovery check";
    tip.textContent = "OK tests an error. Left tests an unresponsive page.";
    field.onclick = () => { throw Error("test"); };
    field.onkeydown = e => { if (e.key === "ArrowLeft") for (;;) {} };
    """
    return framed(json.dumps(page).encode())


def app_exit(session, until, show):
    view, board = session.view, session.board

    def key(name):
        require(view.keys[name].isEnabled(), f"Disabled {name} button")
        view.keys[name].click()
        until(lambda: not session.job, name)

    def launch():
        key("ok")
        until(lambda: session.page == "Browser" and view.typing.isVisible(), "reopen local page")

    key("up")
    key("right")
    key("right")
    until(lambda: session.focus == view.inputs.count() + 4, "local browser tile")
    before = board.osd
    launch()
    key("ok")
    until(lambda: session.page == "AppError" and not view.typing.isVisible(), "script exception")
    until(lambda: session.page == "Home" and board.osd == before, "automatic return to Home", 5)
    print("Script exception returned to the same Home tile", flush=True)

    launch()
    start = monotonic()
    key("left")
    previous = board.osd
    key("volumeup")
    until(lambda: board.osd != previous and session.page == "Browser", "volume over a busy page", 1)
    key("home")
    until(lambda: session.page == "Home", "Home while the script was busy", 1)
    elapsed = monotonic() - start
    require(elapsed < 2, "TV waited for the unresponsive script")
    print(f"Volume and Home in {elapsed * 1000:.0f} ms while a script was busy", flush=True)

    key("up")
    key("right")
    key("right")
    launch()
    start = monotonic()
    key("left")
    until(lambda: session.page == "AppError", "script timeout", 5)
    require(monotonic() - start > 1.5, "Expected the script watchdog")
    launch()
    show(3.2)
    require(session.page == "Browser" and view.typing.isVisible(), "Old timeout closed the new session")
    key("back")
    until(lambda: session.page == "Home", "Back from the new page")
    print("A retry survived the previous app's recovery deadline", flush=True)


def installed(board):
    return os.pread(board.ram, 12, STORE)


def install_jellyfin(session, until, key):
    """Start on the inputs row. Finish on Open Jellyfin in Apps."""
    key("up")
    key("right")
    key("ok")
    until(lambda: session.page == "Apps", "open Apps")
    key("ok")
    until(lambda: "LUMO app version 1" in session.board.log and
          installed(session.board)[:4] == b"JV01", "verified Jellyfin installation")


def watchlist(session, until):
    """An independent package with Bluetooth only and isolated local data."""
    view, board = session.view, session.board
    require(board.network is None and session.library is None, "Offline case has a server or LAN")

    def key(name):
        require(view.keys[name].isEnabled(), f"Disabled {name} button")
        view.keys[name].click()
        until(lambda: not session.job, name)

    install_jellyfin(session, until, key)
    jellyfin = board.installed()[:3 * BLOCK]
    key("right")
    key("ok")
    until(lambda: "LUMO Watchlist installed true" in board.log, "install Watchlist")
    key("ok")
    until(lambda: session.page == "Browser" and view.typing.isVisible(), "open Watchlist")
    for i, title in enumerate(("Blue Hour", "First Light"), 1):
        previous = board.osd
        view.typing.setText(title)
        view.send.click()
        until(lambda: not session.job and board.osd != previous, "Bluetooth text")
        start = len(board.log)
        key("ok")
        until(lambda: f"LUMO web rendered {i} rows {i + 1}" in board.log[start:]
              and not view.typing.isVisible(), "save title")
        if i == 1:
            key("up")
            until(lambda: view.typing.isVisible(), "enter next title")
    previous = board.osd
    key("ok")
    until(lambda: board.osd != previous, "mark a title watched")
    key("up")
    key("up")
    until(lambda: view.typing.isVisible(), "return to list input")
    saved = board.osd
    data = board.installed()
    require(data[:3 * BLOCK] == jellyfin and b"First Light" in data[3 * BLOCK:],
            "Apps did not keep separate data")
    require("First Light" not in board.log, "Document text in log")
    key("home")
    until(lambda: session.page == "Home", "Home")
    board = reboot(session, until, KEEP_PHONE)
    until(lambda: session.paired and session.page == "Home" and not session.job, "reconnect over Bluetooth")
    require(board.network is None and board.installed() == data, "Restart lost app state or attached LAN")
    key("up")
    key("right")
    key("right")
    key("ok")
    until(lambda: session.page == "Browser" and board.osd == saved, "same list and watched state on a new boot")
    key("back")
    until(lambda: session.page == "Home", "close Watchlist")
    key("right")
    key("ok")
    until(lambda: session.page == "Apps", "manage both packages")
    key("right")
    key("down")
    key("ok")
    key("down")
    key("ok")
    until(lambda: "LUMO Watchlist installed false" in board.log, "uninstall Watchlist")
    require(board.installed() == jellyfin + bytes(2 * BLOCK), "Removal changed the other app or retained list data")
    print("Two signed apps, offline Bluetooth text, retained watch history and isolated removal", flush=True)


def sign_in(session, until):
    """Switch away from Quick Connect and submit the lab viewer manually."""
    view = session.view

    def key(name):
        view.keys[name].click()
        until(lambda: not session.job, name)

    install_jellyfin(session, until, key)
    key("ok")
    until(lambda: session.page == "SignIn" and view.approve.isVisible(), "Quick Connect")
    key("down")
    until(lambda: session.page == "Manual" and view.login.isVisible(), "manual sign-in")
    require(not view.approve.isVisible() and not view.send.isVisible(), "Overlapping sign-in methods")
    view.fill.click()
    require(view.username.text() == "Guest" and bool(view.password.text()), "Missing temporary account")
    view.login.click()
    until(lambda: not session.job and session.page == "Library" and
          "LUMO web rendered 0 rows 4" in session.board.log, "private viewer library")
    require(not view.username.text() and not view.password.text() and not view.login.isVisible(),
            "Account retained on the phone screen")
    require(session.library.guest_password not in session.board.log, "Account data in guest output")
    key("down")
    key("down")
    key("down")
    key("ok")
    until(lambda: session.page == "Home", "end the manual session")
    key("ok")
    until(lambda: view.approve.isVisible() and int.from_bytes(
        os.pread(session.board.ram, 4, BASE + 20), "little"), "fresh Quick Connect after sign-out")
    key("back")
    until(lambda: session.page == "Home", "close sign-in")
    print("Manual Guest login, cleared phone fields and fresh approval after sign-out", flush=True)


def lifecycle(session, until, show):
    view = session.view

    def key(name):
        require(view.keys[name].isEnabled(), f"Disabled {name} button")
        view.keys[name].click()
        until(lambda: not session.job, name)

    def page(name):
        until(lambda: session.page == name, name)

    def rendered(focus, rows, start):
        marker = f"LUMO web rendered {focus} rows {rows}"
        until(lambda: marker in session.board.log[start:], marker)

    def move(direction, focus, rows):
        start = len(session.board.log)
        key(direction)
        rendered(focus, rows, start)

    def type_on_phone(value):
        until(lambda: view.send.isVisible() and view.send.isEnabled(), "text input")
        previous = session.board.osd
        view.typing.setText(value)
        view.send.click()
        until(lambda: not session.job and previous != session.board.osd, "phone text on the TV")

    def connect(rows):
        def prompt():
            return int.from_bytes(os.pread(session.board.ram, 4, BASE + 20), "little")
        start = len(session.board.log)
        key("ok")
        until(lambda: view.approve.isVisible() and prompt(), "Quick Connect")
        view.link.setText(f"{prompt() - 1:06d}")
        view.approve.click()
        until(lambda: not session.job and not prompt() and session.page == "Library", "library")
        rendered(0, rows, start)
        require(not view.link.text() and not view.link.isVisible(), "Quick Connect field persisted")

    def peak(name):
        log = session.board.log
        launch = re.search(rf"LUMO web {name} launch (\d+) ms", log)
        playing = re.search(rf"LUMO web {name} playing VmHWM:\s+([1-9]\d*) kB", log)
        require(launch and playing, "Missing guest document measurements")
        print(f"{name} on ARM, {launch.group(1)} ms to first screen, "
              f"{playing.group(1)} KiB process peak at playback", flush=True)

    def manager():
        key("home")
        page("Home")
        key("up")
        key("right")
        key("right")
        key("ok")
        page("Apps")

    # An unsigned page can request the built-in sample. Verify the
    # actual latched image including typed text and focus after Back.
    board = session.board
    require(board.installed() == bytes(STORAGE), "Unexpected preinstalled app")
    key("up")
    key("right")
    key("right")
    key("ok")
    page("Browser")
    type_on_phone("Saturday cinema")
    move("down", 1, 3)
    until(lambda: not view.send.isVisible(), "hide the text field")
    require(not view.typing.text(), "Phone kept text after leaving the input")
    before = board.osd
    key("ok")
    until(lambda: session.page == "Player" and session.capture.running, "local page playback")
    peak("Browser")
    key("back")
    until(lambda: session.page == "Browser" and board.osd == before and not session.capture.running,
          "same page, text and focus after playback")
    print("Local browser returned to the same rendered page after First Light", flush=True)

    key("home")
    page("Home")
    install_jellyfin(session, until, key)
    connect(4)
    move("down", 1, 4)
    move("down", 2, 4)
    key("left")
    version = b"JV01" + struct.pack("<I", 720)
    until(lambda: installed(board)[:8] == version, "save Jellyfin quality")
    manager()
    key("down")
    start = len(board.log)
    key("ok")
    until(lambda: "LUMO app staging 12" in board.log[start:], "partial update")
    require(installed(board) == version + b"JV02", "The update activated before completion")
    board = reboot(session, until, KEEP_PHONE)
    until(lambda: session.paired and session.page == "Home" and not session.job, "resume the phone")
    require("LUMO app recovered" in board.log and "LUMO app version 1" in board.log
            and installed(board) == version + bytes(4), "Restart lost the working app or its setting")
    print("Interrupted update retained the verified release and the 720p preference", flush=True)

    manager()
    key("down")
    key("ok")
    until(lambda: "LUMO app version 2" in board.log, "finish update")
    require(installed(board) == b"JV02" + version[4:] + bytes(4), "Update lost the quality preference")
    connect(5)
    move("down", 1, 5)
    move("down", 2, 5)
    # The guest paints the selected 720p option in gold.
    offset = (726 * 1920 + 1147) * 4
    require(board.osd[offset:offset + 4] == bytes.fromhex("76c2ffff"), "App ignored saved quality")
    move("down", 3, 5)
    move("down", 4, 5)
    start = len(board.log)
    type_on_phone("First Light")
    rendered(2, 3, start)
    move("ok", 0, 3)
    key("ok")
    until(lambda: session.page == "Player" and session.capture.running, "play filtered film")
    require("LUMO Jellyfin Direct Play" in board.log[start:], "Missing native playback handoff")
    peak("Jellyfin")
    key("back")
    page("Library")
    manager()
    key("down")
    key("ok")
    until(lambda: installed(board) == version + bytes(4), "restore previous version")
    start = len(board.log)
    key("ok")
    page("Library")
    rendered(1, 4, start)
    print("Version 2 searched by phone and played a result, version 1 reopened after restore", flush=True)

    manager()
    key("down")
    key("down")
    key("ok")
    key("down")
    key("ok")
    until(lambda: "LUMO app version 0" in board.log[start:] and not any(board.installed()), "uninstall")
    key("back")
    page("Home")
    key("left")
    until(lambda: session.focus == view.inputs.count(), "remove Jellyfin from Home")
    show()
    print("Removed both packages and local app data without replacing the OS", flush=True)
