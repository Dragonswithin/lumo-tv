# SPDX-License-Identifier: GPL-2.0-or-later
"""Use a long MP4 to check the virtual ARM player's byte offsets and clocks."""

import re
from time import monotonic

from check_helpers import reboot_and_pair, require
from check_media import caption_panel

TITLE = "Night Flight"
TARGET = 9304  # 2:35:04 in the repeated movie, over 4 GiB into the file
SECONDS = 3 * 3600
WATCH = 64


def stream(session, until, show, key, phone_sees, sign_in, approve, resume_width):
    library = session.library
    size = (library.media / TITLE / f"{TITLE} - 1080p.mp4").stat().st_size
    require(2**32 < size <= 32 * 2**30, "Expected a large, bounded MP4")

    def play():
        capture = session.capture
        epoch = capture.epoch
        session.recording.clear()
        key("ok")
        until(lambda: (session.page == "Player" and capture.epoch != epoch
                       and capture.running and len(session.recording) >= 3)
              or session.page == "LibraryError", "opening a long MP4", 30)
        require(session.page == "Player", "Long movie unavailable")

    def send(action):
        answer = session.pool.submit(library.remote, action)
        until(answer.done, "Play On command")
        require(answer.result(), "The second Jellyfin client could not see the TV")

    def page_after_seek(second):
        match = re.search(rf"LUMO MP4 page {second} \d+ \d+ ms last offset (\d+)\n", session.board.log)
        if match:
            require(2**32 < int(match[1]) < size, "The guest read the wrong part of the movie")
        return match

    key("down")
    key("down")
    start = monotonic()
    play()
    trace = session.board.log
    require(f"LUMO Jellyfin Direct Play {size} bytes" in trace, "File length was truncated")
    initial = re.findall(r"LUMO MP4 page \d+ (\d+)", trace.split("LUMO page Player", 1)[0])
    require(len(initial) == 2 and sum(map(int, initial)) < size // 50, "Excessive initial buffering")
    print(f"Long MP4   {size} bytes   {monotonic() - start:.2f} s startup   "
          f"{sum(map(int, initial))} bytes read before playback", flush=True)
    capture = session.capture
    until(lambda: capture.cursor >= WATCH * 100 or session.page == "LibraryError",
          "continuous streaming", WATCH + 20)
    require(session.page == "Player" and not capture.lost, "Continuous playback was interrupted")
    trace = session.board.log
    frames = [(int(n), int(t)) for n, t in re.findall(r"LUMO picture (\d+) (\d+)", trace)]
    drift = max(abs(t - n * 1_000_000 / 24) for n, t in frames) / 1000
    dropped = frames[-1][0] + 1 - len(frames)
    print(f"{WATCH} s observed   {len(frames)} frames   {dropped} dropped   "
          f"{capture.cursor} audio blocks   max drift {drift:.2f} ms", flush=True)
    require("LUMO waiting" not in trace and len(frames) >= WATCH * 24 - 1, "Stall or lost pictures")
    require([i for i, _ in frames] == list(range(len(frames))), "Frame discontinuity")
    require(drift <= 1000 / 24, "Clock drift exceeded one picture")
    require([b.sequence for b in session.recording] == list(range(1, capture.cursor + 1)),
            "Audio block discontinuity")

    key("ok")
    until(lambda: session.page == "Paused" and not capture.running, "pause before long seek")
    send("SeekLong")
    until(lambda: capture.cursor == TARGET * 100 and page_after_seek(TARGET), "seek past 4 GiB", 24)
    key("up")
    until(lambda: caption_panel(session.board, large=False), "late caption")
    require(not capture.running and capture.cursor == TARGET * 100, "The seek resumed paused audio")
    print(f"Paused at 2:35:04   received bytes from offset {page_after_seek(TARGET)[1]}", flush=True)
    key("back")
    until(lambda: session.page == "Library", "return to the library")
    phone_sees(lambda state: state[TITLE][0] == TARGET * 10_000_000 and not state["paused"])

    key("home")
    until(lambda: session.page == "Home" and session.view.restart.isEnabled(), "ready to restart from Home")
    reboot_and_pair(session, until, show, keep=True)
    key("up")
    key("right")
    sign_in()
    approve()
    key("down")
    key("down")
    until(lambda: abs(resume_width(2) - TARGET * 482 / SECONDS) <= 2, "long progress bar")
    capture = session.capture
    play()
    first = session.recording[0]
    require(first.sequence == TARGET * 100 + 1 and abs(first.time_us - TARGET * 1_000_000) < 100_000,
            "Wrong audio clock after cold boot")
    require(page_after_seek(TARGET), "Resume did not fetch the saved scene")
    until(lambda: caption_panel(session.board, large=False), "restored caption")
    until(lambda: capture.cursor >= TARGET * 100 + 100, "continue past saved scene")
    send("SeekEnd")
    until(lambda: page_after_seek(SECONDS - 4), "seek to the final four seconds", 24)
    until(lambda: session.page == "Library" and not capture.running, "finish a long movie")
    require(capture.cursor == SECONDS * 100 and not capture.lost, "Long audio ended early")
    phone_sees(lambda state: state[TITLE] == [0, True])
    print("Verified 64-bit MP4 ranges, Play On seek, cold resume, captions and the last audio block", flush=True)
