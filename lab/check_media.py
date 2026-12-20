# SPDX-License-Identifier: GPL-2.0-or-later
"""End-to-end checks of local and Jellyfin playback on a visible guest."""

import os
import re
import struct

from check_helpers import check_standby, reboot, reboot_and_pair, require, select
from pairing import KEEP_PHONE
from sound import BASE


def movie_pcm(movie):
    start = movie.index(b"movi") + 4
    reference = bytearray()
    for _ in range(192):
        tag, size = struct.unpack_from("<4sI", movie, start)
        require(tag == b"00dc", "Missing video chunk")
        start += 8 + size + (size & 1)
        tag, size = struct.unpack_from("<4sI", movie, start)
        require(tag == b"01wb" and size == 8000, "Missing audio chunk")
        reference.extend(movie[start + 8:start + 8 + size])
        start += 8 + size
    return reference


def scaled(data, level):
    return b"".join(struct.pack("<h", int(sample * level / 100))
                    for sample, in struct.iter_unpack("<h", data))


def caption_panel(board, *, large):
    # Inside the dark caption panel, just above the text's tallest glyph.
    y = 760 if large else 782
    return struct.unpack_from("<I", board.osd, (y * 1920 + 960) * 4)[0] == 0xff0c2233


def captions(session, key, until, *, keep=False):
    board, capture = session.board, session.capture
    plain, cursor = board.osd, capture.cursor
    key("up")
    until(lambda: caption_panel(board, large=False), "standard caption on the latched picture")
    require(not caption_panel(board, large=True), "Incorrect default caption size")
    key("up")
    until(lambda: caption_panel(board, large=True), "large caption on the latched picture")
    if not keep:
        key("down")
        until(lambda: board.osd == plain, "remove captions without disturbing the picture")
    require(not capture.running and capture.cursor == cursor, "Caption controls moved paused playback")


def clip(session, until, show):
    """Check the actual PCM trace, latched pages and phone, without a host audio device."""

    capture, blocks = session.capture, session.recording
    view, board = session.view, session.board
    require(not view.listen.isEnabled() and not view.listen.isChecked() and not capture.epoch,
            "Unexpected clip output before playback")
    require(session.page == "Home" and session.focus == session.selected == 0 and board.osd,
            "Missing initial Home screen")
    home = board.osd
    movie = (session.products / "first-light.avi").read_bytes()
    reference = movie_pcm(movie)

    def key(name):
        require(view.keys[name].isEnabled(), f"Disabled {name} button")
        view.keys[name].click()
        until(lambda: not session.job, name)

    def launch():
        epoch = capture.epoch
        key("up")
        key("ok")
        until(lambda: session.page == "Player" and capture.running and capture.epoch != epoch
              and capture.cursor >= 3, "start of film")
        require(not board.raster and board.osd[3] == 255, "Film leaked an HDMI source")

    def stopped(page):
        until(lambda: session.page == page and not capture.running, f"audio stopped on {page}")
        snapshot = capture.epoch, capture.cursor
        show(0.25)
        require(not capture.running and snapshot == (capture.epoch, capture.cursor),
                f"Stale output on {page}")

    # The colored transport bar grows eight physical pixels per frame.
    # Sample the movie's actual lighthouse on the latched page separately
    # from the guest timestamps. A dark lamp must appear between pulses.
    flashes = set()

    def observe():
        if session.page == "Player":
            lamp = (114 * 3 * 1920 + 501 * 3) * 4
            if board.osd[lamp:lamp + 4] == bytes([255]) * 4:
                row = (974 * 1920 + 240) * 4
                filled = board.osd[row:row + 1536 * 4].count(bytes.fromhex("76c2ffff"))
                flashes.add(round(filled / 8) - 1)

    def reached(block):
        observe()
        return capture.cursor >= block

    launch()
    until(lambda: reached(125), "one second of stereo")
    key("ok")
    stopped("Paused")
    paused = board.frame
    show(0.4)
    require(board.frame == paused, "Paused video kept drawing")
    captions(session, key, until)
    # An Info overlay must preserve the paused image and audio position.
    snapshot, cursor = board.osd, capture.cursor
    view.info.click()
    until(lambda: not session.job and board.osd != snapshot, "playback details")
    view.info.click()
    until(lambda: not session.job and board.osd == snapshot, "hide playback details")
    require(cursor == capture.cursor and not capture.running, "Info resumed a paused clip")
    stereo = b"".join(b.data for b in blocks[:100])
    require(stereo == scaled(reference[:192000], 20) and len(stereo) == 192000,
            "The first 48,000 sample pairs did not arrive in order")
    require(any(left != right for left, right in struct.iter_unpack("<hh", stereo)), "Identical stereo channels")
    key("ok")
    until(lambda: session.page == "Player" and capture.running, "resume")
    until(lambda: reached(800), "complete film")
    stopped("Home")
    require("LUMO clip complete" in board.log and capture.lost == 0, "Incomplete playback")
    require([b.sequence for b in blocks] == list(range(1, 801)), "Skipped or repeated audio")
    require(b"".join(b.data for b in blocks) == scaled(reference, 20), "Stereo changed across pause")
    pictures = [(int(n), int(t)) for n, t in re.findall(r"LUMO picture (\d+) (\d+)\n", board.log)]
    require([n for n, t in pictures] == list(range(192)), "Dropped or repeated guest pictures")
    drift = max(abs(t - n * 1_000_000 / 24) for n, t in pictures)
    require(drift <= 1_000_000 / 24, f"Video drifted by {drift / 1000:.1f} ms")
    require(flashes == {12, 96, 180}, f"Unexpected visible flash frames {sorted(flashes)}")
    offsets = []
    for frame in sorted(flashes):
        block = blocks[frame * 100 // 24]
        require(any(left > 700 and left == right for left, right in struct.iter_unpack("<hh", block.data)),
                f"No pulse on frame {frame}")
        offsets.append((pictures[frame][1] - block.time_us) / 1000)
    require(max(map(abs, offsets)) <= 1000 / 24, "Flash and pulse separated by over one frame")
    print(f"192 frames, 384000 stereo pairs, max picture drift {drift / 1000:.2f} ms, "
          f"flash offsets {offsets} ms", flush=True)
    for line in board.log.splitlines():
        if line.startswith("LUMO guest init VmHWM"):
            print(line, flush=True)

    launch()
    for name, level in (("volumeup", 21), ("mute", 0), ("mute", 21), ("volumedown", 20)):
        before = len(blocks)
        key(name)
        until(lambda n=before, target=level: len(blocks) > n and blocks[-1].level == target,
              f"clip level {level}")
        block = blocks[-1]
        start = (block.sequence - 1) * 1920
        require(block.data == scaled(reference[start:start + 1920], level),
                f"Wrong PCM after {name}")
    view.sources[0].mode.setCurrentIndex(2)
    select(session, until, 0)
    stopped("Input")
    until(lambda: board.raster and board.osd[3] == 0 and board.inputs().get("active") == 1,
          "HDMI picture after film")
    key("back")
    until(lambda: session.page == "Home" and not board.raster, "inputs after film")
    require(board.osd == home, "Stale picture on Home after switching from the player through HDMI")
    launch()
    key("back")
    stopped("Home")
    launch()
    key("power")
    stopped("Asleep")
    check_standby(session)
    key("power")
    stopped("Home")
    require(board.osd == home, "Stale picture on Home after standby during a film")
    require("LUMO player error" not in board.log and session.preview.sink is None,
            "Clip failed or a host audio device was opened")


def jellyfin_tv(session, until, show):
    """Use the real private server for auth, library listing and playback."""

    view, board, capture = session.view, session.board, session.capture
    service = session.library
    require(service is not None and not view.listen.isEnabled(), "Missing test library or silent mode")

    def key(name):
        require(view.keys[name].isEnabled(), f"Disabled {name} button")
        view.keys[name].click()
        until(lambda: not session.job, name)

    def code():
        return int.from_bytes(os.pread(session.board.ram, 4, BASE + 20), "little")

    def sign_in():
        key("ok")
        until(lambda: view.approve.isVisible() and code(), "Jellyfin Quick Connect")

    def approve():
        # Test builds encode zero as one so an empty slot means no prompt.
        start = len(session.board.log)
        view.link.setText(f"{code() - 1:06d}")
        view.approve.click()
        until(lambda: not session.job and session.page == "Library" and not code()
              and "LUMO web rendered" in session.board.log[start:], "Guest login")
        require(not view.link.text() and not view.link.isVisible(), "Approval digits persisted")

    def phone_sees(expected):
        for _ in range(12):
            read = session.pool.submit(service.progress)
            until(read.done, "second Jellyfin client")
            status = read.result()
            if expected(status):
                return status
            show(0.1)
        raise RuntimeError(f"Jellyfin playback state did not settle: {status}")

    def target(available):
        for _ in range(20):
            request = session.pool.submit(service.remote, "available")
            until(request.done, "Play On targets")
            if request.result() == available:
                return
            show(0.1)
        raise RuntimeError("Unexpected Jellyfin target availability")

    def send(action):
        picker = view.jellyfin
        index = picker.findData(action)
        require(index >= 0 and picker.isVisible() and picker.isEnabled(), "Play On control unavailable")
        picker.setCurrentIndex(index)
        picker.activated.emit(index)
        until(lambda: not session.job, f"Jellyfin {action}")

    def resume_width(row):
        # Center line of the focused film's progress rail on the latched OSD.
        start = ((401 + 145 * row + 97) * 1920 + 245) * 4
        return session.board.osd[start:start + 482 * 4].count(struct.pack("<I", 0xff167f72))

    def play(movie):
        epoch = capture.epoch
        session.recording.clear()
        start = len(board.log)
        key("ok")
        until(lambda: session.page == "Player" and capture.epoch != epoch and capture.running
              and len(session.recording) >= 3,
              "Jellyfin download and playback")
        opening = board.log[start:]
        require(f"LUMO Jellyfin Direct Play {len(movie)} bytes" in opening, "Unexpected movie size")
        before = opening.split("LUMO page Player", 1)[0]
        sizes = re.findall(r"LUMO Jellyfin range \d+ (\d+)", before)
        require(len(sizes) == 1 and int(sizes[0]) < len(movie) / 4,
                "Playback did not start with a single media range")
        # Unobstructed sky in the actual scaled and latched picture.
        palette = movie.index(b"strf") + 8 + 40
        require(board.osd[12:15] == movie[palette:palette + 3], "Unexpected movie palette")

    from check_apps import install_jellyfin
    install_jellyfin(session, until, key)
    if session.scenario == "jellyfin-tv":
        sign_in()
        key("back")
        until(lambda: session.page == "Home" and not code(), "cancel sign-in")
    sign_in()
    approve()
    show()
    if session.scenario == "transcode":
        from check_transcode import converted
        converted(session, until, key, phone_sees)
        return
    target(True)
    if session.scenario == "uhd-long":
        from check_uhd import sustained
        sustained(session, until, key, phone_sees)
        return
    if session.scenario == "uhd-seek":
        from check_uhd_seek import seeking
        seeking(session, until, show, key, phone_sees)
        return
    if session.scenario == "uhd":
        from check_uhd import uhd
        uhd(session, until, key, phone_sees)
        return
    if session.scenario == "sender":
        from check_sender import sender
        sender(session, until, show, phone_sees)
        return
    if session.scenario in ("hd", "tracks"):
        from check_hd import hd
        hd(session, until, show, key, phone_sees)
        return
    if session.scenario == "stream":
        from check_stream import stream
        stream(session, until, show, key, phone_sees, sign_in, approve, resume_width)
        return

    key("ok")
    until(lambda: session.page == "Download", "initial movie request")
    key("back")
    until(lambda: session.page == "Library", "cancel download")
    show(0.85)
    require(session.page == "Library" and not capture.running, "A late download took over the TV")

    blue = (service.media / "Blue Hour" / "Blue Hour - 360p.avi").read_bytes()
    start = len(board.log)
    play(blue)
    require("LUMO Jellyfin selected from 2 versions" in board.log[start:],
            "Jellyfin did not offer both versions of Blue Hour")
    require("LUMO Jellyfin other copy HDR10 playback unavailable" in board.log[start:],
            "The player did not recognize the HDR10 alternative")
    until(lambda: capture.cursor > 125, "first film")
    key("ok")
    until(lambda: session.page == "Paused" and not capture.running, "Jellyfin pause")
    phone_sees(lambda state: state["paused"] and state["Blue Hour"][0] > 10_000_000)
    captions(session, key, until, keep=True)
    phone_sees(lambda state: state["captions"] and state["paused"])
    view.info.click()
    until(lambda: not session.job, "Jellyfin Info")
    show(0.5)
    # The extra detail about the unsupported copy extends the card below
    # the normal video, audio and output rows. Check the guest's scanout.
    offset = (434 * 1920 + 160) * 4
    require(struct.unpack_from("<I", board.osd, offset)[0] == 0xff0c2233,
            "Info did not explain the skipped HDR10 edition")
    print("Blue Hour selected the SDR version and showed why HDR10 was unavailable", flush=True)
    key("ok")
    until(lambda: session.page == "Library" and not capture.running, "return to library")
    require(capture.lost == 0 and len(session.recording) == 800
            and b"".join(b.data for b in session.recording) == scaled(movie_pcm(blue), 20),
            "Incorrect Blue Hour audio")
    film = board.log[start:]
    ranges = re.findall(r"LUMO Jellyfin range (\d+) (\d+)", film)
    require([int(n) for n, size in ranges] == list(range(8)) and
            sum(int(size) for n, size in ranges) == blue.rindex(b"idx1") - blue.index(b"movi") - 4,
            "Gaps or repeats in the eight video ranges")
    require("LUMO waiting for media" not in film and
            [int(n) for n in re.findall(r"LUMO picture (\d+) ", film)] == list(range(192)),
            "Stall or dropped video in uninterrupted Jellyfin playback")
    print("First picture from one media range. All 192 frames and 384000 pairs verified.", flush=True)
    phone_sees(lambda state: state["Blue Hour"] == [0, True] and not state["paused"])
    key("down")
    first = (service.media / "First Light (2026).avi").read_bytes()
    play(first)
    service.deliver(False)
    until(lambda: not capture.running and "LUMO waiting for media" in board.log, "buffering")
    boundary = capture.cursor
    show(0.3)
    require(capture.cursor == boundary and boundary in (100, 200) and not capture.running,
            "Playback clocks advanced into missing media")
    service.deliver(True)
    until(lambda: capture.running and capture.cursor > boundary + 35, "resume after buffering")
    print(f"Delivery interrupted at {boundary / 100:.0f} s and resumed", flush=True)
    key("ok")
    until(lambda: session.page == "Paused" and not capture.running, "second pause")
    original = capture.cursor
    for name, distance in (("right", 100), ("right", 200), ("left", 100)):
        epoch = capture.epoch
        key(name)
        until(lambda old=epoch: capture.epoch != old, "seek while paused")
        require(not capture.running and abs(capture.cursor - original - distance) <= 2,
                "Paused seek changed the wrong number of samples")
    held = capture.cursor
    view.sources[0].mode.setCurrentIndex(2)
    select(session, until, 0)
    until(lambda: board.raster and not capture.running, "HDMI after Jellyfin")
    target(False)
    position = phone_sees(lambda state: not state["paused"] and state["First Light"][0] > 0)
    ticks = position["First Light"][0]
    require(abs(ticks - held * 100_000) <= 100_000, "Jellyfin saved a different position")
    # A retained remote can launch Jellyfin. A separate approval is
    # still required before the TV can reach the viewer's library.
    phone = session.mobile
    reboot(session, until, KEEP_PHONE)
    until(lambda: session.paired and session.page == "Home" and not session.job, "retained remote")
    require(session.mobile is phone and not code() and not session.capture.epoch,
            "Retained phone restored transient player state")
    key("up")
    key("right")
    sign_in()
    key("back")
    until(lambda: session.page == "Home" and not code(), "cancel fresh Quick Connect")
    print("Retained phone still required separate Jellyfin approval", flush=True)
    # Now forget the TV remote too. Only the server knows where we stopped.
    reboot_and_pair(session, until, show, keep=True)
    board, capture = session.board, session.capture
    key("home")
    key("up")
    key("right")
    sign_in()
    approve()
    key("down")
    until(lambda: abs(resume_width(1) - ticks * 482 / 80_000_000) <= 2, "saved position on the TV")
    play(first)
    until(lambda: caption_panel(board, large=True), "restored size and First Light captions")
    print("External Jellyfin text captions and size retained across HDMI and reboot", flush=True)
    block = session.recording[0]
    start = (block.sequence - 1) * 1920
    require(abs(block.sequence - 1 - held) <= 1 and capture.lost == 0
            and block.data == scaled(movie_pcm(first)[start:start + 1920], 20),
            "Resumed at the wrong sample")
    print(f"Jellyfin verified completion and resume after HDMI and cold boot at {ticks / 1e7:.2f} s",
          flush=True)
    key("back")
    until(lambda: session.page == "Library" and not capture.running, "stop the second film")
    target(True)

    # No Lumo Remote or IR events in this sequence. The sending client
    # uses Jellyfin and logs out while the guest continues fetching video.
    before = len(board.log)
    send("Blue Hour")
    until(lambda: session.page == "Player" and capture.running and capture.cursor > 60,
          "Play On from the simulated phone")
    require(f"LUMO Jellyfin Direct Play {len(blue)} bytes" in board.log[before:],
            "Play On started the wrong film")
    send("Pause")
    until(lambda: session.page == "Paused" and not capture.running, "Play On pause")
    send("Seek")
    until(lambda: capture.cursor == 400 and not capture.running, "seek to four seconds")
    until(lambda: caption_panel(board, large=True), "caption after phone seek")
    send("Unpause")
    until(lambda: session.page == "Player" and capture.running and capture.cursor > 410, "Play On resume")
    send("Pause")
    until(lambda: session.page == "Paused" and not capture.running, "pause alternate edition")
    held = capture.cursor
    send("Stop")
    until(lambda: session.page == "Library", "stop alternate edition")
    phone_sees(lambda state: not state["paused"] and abs(state["Blue Hour"][0] - held * 100_000) <= 100_000)
    until(lambda: abs(resume_width(0) - held * 482 / 800) <= 2, "alternate edition progress on the TV")
    session.recording.clear()
    send("Blue Hour")
    until(lambda: session.page == "Player" and capture.running and session.recording, "resume alternate edition")
    block = session.recording[0]
    start = (block.sequence - 1) * 1920
    require(abs(block.sequence - 1 - held) <= 1
            and block.data == scaled(movie_pcm(blue)[start:start + 1920], 20),
            "Resumed the wrong edition or sample")
    print(f"Two editions of Blue Hour, resumed the playable one at {held / 100:.2f} s", flush=True)
    send("close")
    after = len(board.log)
    until(lambda: session.page == "Library" and not capture.running, "finish after phone closes")
    require("LUMO Jellyfin range 7 " in board.log[after:] and "LUMO clip complete" in board.log[after:],
            "TV did not fetch the end of the film after sender departure")
    target(True)
    send("First Light")
    until(lambda: session.page == "Player" and capture.running, "reconnect phone client")
    send("Stop")
    until(lambda: session.page == "Library" and not capture.running, "Play On stop")
    print("Jellyfin Play On, pause, seek, sender logout, continued streaming, reconnect and stop",
          flush=True)
    key("down")
    key("down")
    key("ok")
    until(lambda: session.page == "Home", "sign out")
    target(False)
    sign_in()
    approve()
    play(blue)
    stopped = session.pool.submit(service.close)
    until(stopped.done, "private server shutdown", 20)
    stopped.result()
    until(lambda: session.page == "LibraryError" and not capture.running, "server lost during film")
    require(session.paired and not view.jellyfin.isVisible(), "Server loss affected the remote")
    key("ok")
    until(lambda: session.page == "Library", "reopen cached listing")
    key("down")
    key("down")
    key("down")
    key("ok")
    until(lambda: session.page == "Home", "local sign-out while offline")
    key("ok")
    until(lambda: session.page == "LibraryError", "offline Jellyfin message")
    key("home")
    until(lambda: session.page == "Home", "Home after disconnection")
    key("up")
    key("ok")
    until(lambda: session.page == "Player" and capture.running, "local playback offline")
    key("back")
    until(lambda: session.page == "Home" and not capture.running, "stop local playback")
    print("Quick Connect, cancelled download, server lost mid-film, offline sign-out and local playback",
          flush=True)
