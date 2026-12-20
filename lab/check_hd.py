# SPDX-License-Identifier: GPL-2.0-or-later
"""Measure both editions of Night Flight on the visible, paired virtual TV."""
from array import array
import re
import struct
from time import monotonic

from check_helpers import require, select
from check_media import captions, caption_panel

CUES = (12, 96, 180)
BEACON = (1602, 558)


def pixel(picture, x, y):
    return struct.unpack_from("<I", picture, 4 * (y * 1920 + x))[0]


def error(picture, yuv, height):
    """Compare latched RGB samples with a host decode and BT.709 equations."""
    width = height * 16 // 9
    plane = width * height
    worst = 0

    def clamp(value):
        return max(0, min(255, round(value)))

    for y in range(11, 877, 45):
        for x in range(7, 1912, 51):
            u, v = x, y
            if height == 720:
                u = x // 6 * 4 + (0, 1, 1, 2, 2, 3)[x % 6]
                v = y // 3 * 2 + min(y % 3, 1)
            luma = (yuv[v * width + u] - 16) * 255 / 219
            offset = plane + v // 2 * (width // 2) + u // 2
            cb, cr = yuv[offset] - 128, yuv[offset + plane // 4] - 128
            expected = (clamp(luma + 2.1124 * cb), clamp(luma - 0.2132 * cb - 0.5329 * cr),
                        clamp(luma + 1.7927 * cr), 255)
            actual = struct.unpack_from("BBBB", picture, 4 * (y * 1920 + x))
            worst = max(worst, *(abs(a - b) for a, b in zip(expected, actual, strict=True)))
    return worst


def check_movie(session, until, key, height):
    """Observe an uninterrupted run. The desktop speaker preview remains off."""
    board, capture = session.board, session.capture
    library = session.library.media
    source = library / "Night Flight" / f"Night Flight - {height}p.mp4"
    size = source.stat().st_size
    reference = memoryview((library.parent / f"{height}.yuv").read_bytes())
    stride = height * (height * 16 // 9) * 3 // 2
    require(len(reference) == 3 * stride, "Missing reference pictures")
    flashes = {}
    observed = None

    def finished():
        nonlocal observed
        require(session.page != "LibraryError", "HD playback failed")
        if observed != board.frame and session.page == "Player":
            observed = board.frame
            if min((pixel(board.osd, *BEACON) >> bits) & 255 for bits in (0, 8, 16)) > 225:
                row = (974 * 1920 + 240) * 4
                filled = board.osd[row:row + 1536 * 4].count(bytes.fromhex("76c2ffff"))
                frame = round(filled / 8) - 1
                require(frame in CUES, f"Unexpected beacon pulse on picture {frame}")
                start = CUES.index(frame) * stride
                flashes[frame] = error(board.osd, reference[start:start + stride], height)
        return session.page == "Library" and not capture.running

    session.recording.clear()
    epoch = capture.epoch
    offset = len(board.log)
    start = monotonic()
    key("ok")
    until(lambda: session.page == "Player" and capture.epoch != epoch and capture.running,
          f"{height}p startup", 22)
    startup = monotonic() - start
    until(finished, f"{height}p completion", 24)
    trace = board.log[offset:]
    pages = [(int(n), int(count)) for n, count in re.findall(r"LUMO MP4 page (\d+) (\d+)", trace)]
    require(f"LUMO Jellyfin H264 {height}p AAC" in trace and
            f"LUMO Jellyfin Direct Play {size} bytes" in trace, "Wrong Jellyfin edition")
    require([n for n, count in pages] == list(range(8)) and "LUMO waiting" not in trace,
            "Missing pages or stalls during HD playback")
    initial = trace.split("LUMO page Player", 1)[0].count("LUMO MP4 page")
    require(initial == 2 and sum(count for n, count in pages[:2]) < size, "Expected streaming startup")
    pictures = [(int(n), int(t)) for n, t in re.findall(r"LUMO picture (\d+) (\d+)", trace)]
    require([n for n, t in pictures] == list(range(192)), f"{height}p dropped or repeated a frame")
    drift = max(abs(t - n * 1_000_000 / 24) for n, t in pictures) / 1000
    require(drift <= 1000 / 24, f"Picture drifted by {drift:.2f} ms")
    require(sorted(flashes) == list(CUES), f"Missing beacon flash ({sorted(flashes)})")
    require(max(flashes.values()) <= 2, f"Incorrect BT.709 conversion ({flashes})")

    blocks = session.recording
    require(not capture.lost and len(blocks) == 800, f"Expected 800 audio blocks, received {len(blocks)}")
    raw = array("h", (library.parent / f"{height}.pcm").read_bytes())
    actual = array("h", b"".join(block.data for block in blocks))
    require(len(actual) == len(raw) == 768_000, "Incorrect HD soundtrack length")
    delta = max(abs(a - int(max(-4096, min(4096, b)) / 5)) for a, b in zip(actual, raw, strict=True))
    require(delta <= 1, f"Unexpected AAC samples (max error {delta})")
    offsets = []
    for frame in CUES:
        block = blocks[frame * 100 // 24]
        require(max(array("h", block.data)) > 650, "Expected chime with beacon pulse")
        offsets.append(round((pictures[frame][1] - block.time_us) / 1000, 2))
    require(max(map(abs, offsets)) <= 1000 / 24, "Sound and beacon separated by more than one frame")
    print(f"{height}p   {startup:.2f} s startup   192 frames   384000 stereo pairs   "
          f"max drift {drift:.2f} ms   flash offsets {offsets} ms   RGB error {max(flashes.values())}   "
          f"PCM error {delta}", flush=True)


def hd(session, until, show, key, phone_sees):
    view, board, capture = session.view, session.board, session.capture

    def selected(height):
        x = 1147 if height == 720 else 1317
        return pixel(board.osd, x, 726) == 0xffffc276

    def play(height):
        epoch = capture.epoch
        session.recording.clear()
        offset = len(board.log)
        key("ok")
        until(lambda: session.page == "Player" and capture.epoch != epoch and capture.running
              and len(session.recording) >= 3,
              "start selected copy", 22)
        require(f"LUMO Jellyfin H264 {height}p AAC" in board.log[offset:], "Opened a different copy")

    def check_mix(height):
        music = session.library.media.parent
        expected = array("h", (music / f"{height}-evening.pcm").read_bytes())
        original = array("h", (music / f"{height}.pcm").read_bytes())
        blocks = session.recording[-12:]
        require(len(blocks) == 12, "Missing stereo track sample")
        first = (blocks[0].sequence - 1) * 960
        actual = array("h", b"".join(b.data for b in blocks))
        def error(pcm):
            return max(abs(a - int(max(-4096, min(4096, b)) / 5))
                       for a, b in zip(actual, pcm[first:first + len(actual)], strict=True))
        require(error(expected) <= 2 and error(original) > 50, "The selected mix did not reach the speakers")

    key("down")
    key("down")
    until(lambda: selected(1080), "default 1080p selection")
    if session.scenario == "hd":
        check_movie(session, until, key, 1080)
    key("left")
    until(lambda: selected(720), "choose 720p")
    if session.scenario == "hd":
        check_movie(session, until, key, 720)

    play(720)
    until(lambda: capture.cursor >= 20, "audio before the change")
    epoch = capture.epoch
    view.info.click()
    until(lambda: not session.job and pixel(board.osd, 379, 422) == 0xff167f72, "original soundtrack")
    initial = phone_sees(lambda status: isinstance(status["audio"], int))["audio"]
    key("right")
    until(lambda: pixel(board.osd, 641, 422) == 0xff167f72, "Evening mix")
    phone_sees(lambda status: status["audio"] == initial + 1)
    target = capture.cursor + 20
    until(lambda: capture.cursor >= target, "playing the selected track")
    require(capture.epoch == epoch and not capture.lost, "Audio change caused a seek or lost PCM")
    check_mix(720)
    view.info.click()
    until(lambda: not session.job and pixel(board.osd, 167, 185) != 0xff0c2233, "close track selector")
    until(lambda: capture.cursor >= 223, "playing the third second")
    key("ok")
    until(lambda: session.page == "Paused" and not capture.running, "paused HD")
    captions(session, key, until, keep=True)
    view.info.click()
    until(lambda: not session.job and pixel(board.osd, 167, 185) == 0xff0c2233, "HD playback details")
    view.info.click()
    until(lambda: not session.job and pixel(board.osd, 167, 185) != 0xff0c2233, "hide HD details")
    original = capture.cursor
    for name, distance in (("right", 100), ("right", 200), ("left", 100)):
        epoch = capture.epoch
        key(name)
        until(lambda prior=epoch: capture.epoch != prior, "paused HD seek")
        require(abs(capture.cursor - original - distance) <= 2 and not capture.running, "Incorrect HD seek")
    held = capture.cursor
    view.sources[0].mode.setCurrentIndex(2)
    select(session, until, 0)
    until(lambda: board.raster and not capture.running, "leave selected tracks for HDMI")
    position = phone_sees(lambda state: state["Night Flight 720p"][0] > 0)
    require(abs(position["Night Flight 720p"][0] - held * 100_000) <= 100_000
            and position["Night Flight"][0] == 0, "Watch progress went to the wrong edition")

    key("home")
    until(lambda: session.page == "Home", "Home from HDMI")
    key("up")
    key("right")
    key("ok")
    until(lambda: session.page == "Library" and selected(720), "return to selected HD version")
    key("right")
    until(lambda: selected(1080), "choose full resolution")
    play(1080)
    require(abs(session.recording[0].sequence - 1 - held) <= 1, "Switch to 1080p lost the scene")
    until(lambda: capture.cursor >= held + 18, "1080p playback")
    # Pause before querying the server. A report can wait behind a
    # second of video decoding and must not move the rewind baseline.
    key("ok")
    until(lambda: session.page == "Paused" and not capture.running, "pause after switching quality")
    paused = capture.cursor
    check_mix(1080)
    require(caption_panel(board, large=True), "The selected captions did not follow HDMI")
    phone_sees(lambda status: status["paused"] and status["audio"] == initial + 1 and status["captions"])
    print("Changed AAC mix without a seek and resumed the same mix and captions after HDMI", flush=True)
    epoch = capture.epoch
    key("left")
    until(lambda: capture.epoch != epoch, "rewind the 1080p copy")
    rewound = capture.cursor
    require(abs(paused - rewound - 100) <= 2 and rewound < held and not capture.running,
            "Rewind did not move one second back from the paused position")
    key("back")
    until(lambda: session.page == "Library", "stop 1080p")
    phone_sees(lambda state: abs(state["Night Flight"][0] - rewound * 100_000) <= 100_000
               and not state["paused"])
    key("left")
    until(lambda: selected(720), "return to 720p")
    play(720)
    require(abs(session.recording[0].sequence - 1 - rewound) <= 1, "720p ignored the rewind")
    until(lambda: caption_panel(board, large=True), "resumed large captions")
    key("home")
    until(lambda: session.page == "Home" and not capture.running, "Home during background HD fetch")
    show(0.6)
    require(session.page == "Home" and not capture.running, "Cancelled HD download regained the screen")
    print("Verified paused HD seeks, Info, captions, resume across quality changes and Home", flush=True)
