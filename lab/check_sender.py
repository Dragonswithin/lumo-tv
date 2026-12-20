# SPDX-License-Identifier: GPL-2.0-or-later
"""Drive the pinned Jellyfin Android UI. Never issue a remote playback API request."""
import re

from check_helpers import require


def sender(session, until, show, phone_sees):
    dev, capture, board = session.sender, session.capture, session.board
    require(dev and not session.view.jellyfin.isVisible(), "Use only the official phone controls")
    until(lambda: dev.ready and dev.frame, "fresh Android phone and Jellyfin app", 200)

    # The pinned WebView does not publish the page's nodes through UI
    # Automator. Check visible landmarks on the 540 x 1080 screen before
    # tapping. Playback assertions use guest state and a separate viewer.
    def rgb(x, y):
        return dev.picture.pixelColor(x, y).getRgb()[:3]

    def blue(x, y):
        r, g, b = rgb(x, y)
        return r < 95 and g >= 130 and b > 170

    def bright(x, y):
        return min(rgb(x, y)) > 155

    def grey(x, y):
        r, g, b = rgb(x, y)
        return 38 <= r <= 68 and abs(r - b) + abs(r - g) < 8

    def control(*args):
        dev.command(*args)
        until(lambda: dev.issued == dev.completed, "Android " + args[0], 12)
        current = dev.frame
        until(lambda: dev.frame > current, "phone scanout", 6)

    def tap(x, y):
        control("tap", x, y)

    until(lambda: blue(42, 525) and blue(42, 611), "Connect to Server screen")
    tap(180, 326)
    control("address")
    until(lambda: blue(60, 441), "private address entered")
    control("enter")
    until(lambda: blue(60, 678) and blue(23, 581) and blue(90, 345), "Jellyfin sign-in", 30)
    # WebView can paint the form before Android routes keyboard events
    # into it. Tap explicitly and wait for the entered name on screen.
    show(0.7)
    tap(110, 372)
    control("user")
    until(lambda: sum(bright(x, y) for y in range(359, 388, 2)
                      for x in range(35, 81, 2)) > 12, "Guest name visible")
    tap(268, 504)
    until(lambda: blue(90, 476), "focused password field")
    control("password")
    show(1.1)
    control("enter")
    until(lambda: bright(348, 61) and bright(50, 72) and bright(492, 66), "mobile library", 25)
    show(0.5)
    # Dismiss the optional battery notice. No Android settings are changed.
    if grey(30, 942):
        control("swipe", 67, 982, 510, 982)
    tap(358, 70)
    until(lambda: grey(89, 124) and bright(98, 155), "Virtual M60 in the Play On menu")
    tap(230, 148)
    until(lambda: blue(216, 61) and not grey(89, 124), "Lumo selected on the Android phone")
    print("Official Jellyfin Android selected Virtual M60 from Play On", flush=True)

    # Open the alphabetical Movies view. Recently Added order is arbitrary.
    tap(180, 288)
    # The connected target's name can force the avatar onto a second line.
    def film_button():
        for offset in (0, 57):
            if blue(32, 209 + offset) and bright(213, 774 + offset):
                return 775 + offset
        return None

    until(film_button, "Night Flight in the movie grid")
    start = len(board.log)
    tap(216, film_button())
    until(lambda: session.page == "Player" and capture.running and capture.cursor > 40,
          "Android Play On started the TV", 20)
    movie = session.library.media / "Night Flight" / "Night Flight - 1080p.mp4"
    require(f"LUMO Jellyfin Direct Play {movie.stat().st_size} bytes" in board.log[start:],
            "Wrong title or delivery method")
    # Cancel the client's explanation of its optional Bluetooth permission.
    until(lambda: grey(60, 410) or bright(414, 993), "phone controls")
    if grey(60, 410):
        tap(281, 724)
    until(lambda: bright(414, 993) and bright(429, 993), "pause control on the phone")
    tap(420, 998)
    until(lambda: session.page == "Paused" and not capture.running, "pause from Android")
    phone_sees(lambda s: s["paused"])
    tap(301, 954)
    until(lambda: not capture.running and 6500 < capture.cursor < 6900, "seek into the second minute")
    held = capture.cursor
    phone_sees(lambda s: s["paused"] and abs(s["Night Flight"][0] / 100_000 - held) <= 1)
    print(f"Jellyfin Android paused and sought to {held / 100:.2f} s, confirmed by a second client", flush=True)
    tap(420, 998)
    until(lambda: session.page == "Player" and capture.running and capture.cursor > held + 40, "resume from Android")
    control("close")
    require(dev.closed, "The mobile app was still running")
    after, offset = len(board.log), capture.cursor
    until(lambda: capture.cursor > offset + 400 and capture.running, "playback with the sender closed")
    phone_sees(lambda s: not s["paused"] and s["Night Flight"][0] > (offset + 200) * 100_000)
    until(lambda: session.page == "Library" and not capture.running, "finish on the TV after closing Android", 70)
    log = board.log[after:]
    require(re.search(r"LUMO MP4 page 11\d [1-9]\d+ ", log) and "LUMO picture 2879 " in log
            and "LUMO clip complete" in log, "Missing end of stream after the mobile client closed")
    phone_sees(lambda s: s["Night Flight"] == [0, True])
    print("TV fetched the final video, showed the last frame and reported completion without Android", flush=True)
