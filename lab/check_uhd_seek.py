# SPDX-License-Identifier: GPL-2.0-or-later
"""Seek, pause and leave for HDMI during the 62 Mbps virtual 4K HDR10 Original.

`make check-uhd-seek` runs this from check_media.py with the 100 Mbps
selection limit. lab/jellyfin.py serves one SEEK_SECONDS loop of the
sync-marked Blue Hour scene, so the moving 1000-nit beacon identifies
every decoded picture independently of the guest's frame label.

The check reads only the latched 10-bit surfaces (`board.uhd`), the PCM
trace and the guest's `LUMO picture` and `LUMO MP4 page` lines in
`board.trace`. It never writes guest memory. A seek beyond the guest's
compressed queue must restart from the second's IDR, hide the preroll
and latch exactly the requested picture. After that picture, no older
surface may return. Continuous runs keep the long check's limits: no
rebuffering, under 0.1% dropped pictures and sound within one frame.
"""
from math import cos, hypot, pi, sin
import re

from check_helpers import require, select
from check_uhd import levels
from jellyfin import SEEK_FAR, SEEK_SECONDS

FPS = 24
FRAME_US = 1e6 / FPS
PICTURE = re.compile(rb"LUMO picture (\d+) (\d+)\n")
# Overlay pixels, at 1920 x 1080, that player screens leave transparent.
WINDOWS = ((480, 270), (960, 540), (1440, 810), (960, 200))


def beacon(decoder, surface):
    """Find the scene's 32-pixel beacon where this frame number puts it."""
    def centre(n):
        t = n % 192 * 2 * pi / 192
        return round(1890 - 1230 * cos(t)) + 16, round(585 - 228 * sin(t)) + 16

    x, y = centre(surface.frame)
    lit = decoder.sample(surface, x, y)[0]
    require(lit >= 690, f"Picture {surface.frame} lacks its beacon ({lit}). Wrong keyframe or stale content.")
    x, y = centre(surface.frame + 96)
    if hypot(x - 2704, y - 652) > 260:  # Away from the 1000-nit sun
        dark = decoder.sample(surface, x, y)[0]
        require(dark < 650, f"Picture {surface.frame} shows a beacon from another frame ({dark})")


def seeking(session, until, show, key, phone_sees):
    board, capture, library, view = session.board, session.capture, session.library, session.view
    movie = library.media / "Blue Hour" / "Blue Hour - 2160p.mp4"
    size = movie.stat().st_size
    require(library.mbps == 100 and board.decoder and board.uhd is None and size * 8 / SEEK_SECONDS > 50e6,
            "Expected the 62 Mbps Original at the 100 Mbps limit")
    session.recording.clear()
    board.trace.clear()
    observed = []  # Newly latched surface frames, in order
    times = {}  # PCM block sequence -> guest time in microseconds
    sequences = []
    marks = []  # (trace offset, observed index) for each command that moves the picture
    anchors = []  # Trace offset of the first picture of each continuous run

    def watch():
        require(session.page not in ("LibraryError", "PlayerError", "AppError"), "HDR playback failed")
        require(not capture.lost, "Lost PCM blocks")
        for block in session.recording:
            times[block.sequence] = block.time_us
            sequences.append(block.sequence)
        session.recording.clear()
        # Count a surface only where the overlay lets it through. An
        # opaque buffering screen may cover an older surface.
        if board.uhd and any(board.osd[(y * 1920 + x) * 4 + 3] < 255 for x, y in WINDOWS):
            surface, _ = board.uhd
            if not observed or observed[-1] != surface.frame:
                levels(board.decoder, surface)
                beacon(board.decoder, surface)
                observed.append(surface.frame)

    def wait(condition, name, timeout=24):
        def step():
            watch()
            return condition()
        until(step, name, timeout)

    def command():
        marks.append((len(board.trace), len(observed)))

    def anchor(running=False):
        """The first picture of the run the last command started.

        While a run continues, the guest can report a few more of its
        pictures before it handles the command. Skip those.
        """
        offset = marks[-1][0]
        last = [int(n) for n, _ in PICTURE.findall(board.trace, 0, offset)[-1:]] if running else []
        for found in PICTURE.finditer(board.trace, offset):
            n = int(found[1])
            if not last or not last[0] < n <= last[0] + FPS:
                if len(anchors) < len(marks):
                    anchors.append(found.start())
                return n
            last = [n]
        return None

    def transition(target):
        """Old pictures, possibly a blank, then exactly `target` and newer."""
        start = marks[-1][1]
        before = observed[start - 1] if start else -1
        after = observed[start:]
        require(target in after, f"Picture {target} was never latched")
        i = after.index(target)
        preroll = range(target // FPS * FPS, target)
        require(all(n >= before and n not in preroll for n in after[:i]),
                f"Preroll or an unrelated picture appeared before {target}: {after[:i]}")
        tail = after[i:]
        require(all(b >= a for a, b in zip(tail, tail[1:])),
                f"A stale surface returned after picture {target}: {tail[:12]}")

    def remote(action):
        answer = session.pool.submit(library.remote, action)
        until(answer.done, "Play On command")
        require(answer.result(), "The second Jellyfin client could not see the TV")

    def page(second):
        return re.search(rb"LUMO MP4 page %d \d+ \d+ ms" % second, board.trace, marks[-1][0])

    command()
    key("ok")
    wait(lambda: session.page == "Player" and capture.running and board.uhd is not None, "start the Original", 30)
    opening = board.trace.decode(errors="replace")
    require(f"LUMO Jellyfin Direct Play {size} bytes" in opening and
            "LUMO Jellyfin HEVC 2160p HDR10 AAC" in opening and "LUMO HLS" not in opening,
            "Unexpected stream selection")
    require("exceeds the" not in opening, "The 100 Mbps limit rejected the Original")
    wait(lambda: anchor() is not None, "first picture")
    require(anchor() == 0, "Playback did not start at picture 0")
    transition(0)
    wait(lambda: observed[-1] >= 6 * FPS, "six seconds of the Original")

    key("ok")
    wait(lambda: session.page == "Paused" and not capture.running, "pause the Original")
    paused = observed[-1]
    show(0.4)
    watch()
    require(observed[-1] == paused and not capture.running, "Paused 4K video kept advancing")

    # Seek far beyond the 8-second compressed queue while paused. The
    # target is between keyframes, so the preroll must stay hidden.
    target = round(SEEK_FAR * 100) * FPS // 100
    require(target % FPS and SEEK_FAR - paused / FPS > 16, "The seek must leave the queue between IDRs")
    command()
    remote("SeekFar")
    wait(lambda: capture.cursor == round(SEEK_FAR * 100) and page(int(SEEK_FAR)) and observed[-1] == target,
         "far seek while paused")
    require(not capture.running, "The seek resumed paused audio")
    transition(target)
    print(f"Paused at {paused / FPS:.2f} s, seeked to {SEEK_FAR:.2f} s beyond the queue and latched "
          f"picture {target} without preroll", flush=True)

    key("ok")
    wait(lambda: session.page == "Player" and capture.running, "resume after the seek")
    wait(lambda: anchor() is not None, "picture after resuming")
    require(anchor() == target, f"Resumed at picture {anchor()}, not {target}")
    wait(lambda: observed[-1] >= (SEEK_FAR + 4) * FPS, "four seconds after the seek")
    transition(target)

    # One second back restarts within the same second's group of pictures.
    command()
    key("left")
    wait(lambda: anchor(running=True) is not None, "backward step")
    back = anchor(running=True)
    wait(lambda: back in observed[marks[-1][1]:] and observed[-1] >= back + 2 * FPS, "two seconds after stepping back")
    transition(back)
    require(0 < marks[-1][1] and 0 < observed[marks[-1][1] - 1] - back <= FPS + 6,
            f"Stepped back to {back} from {observed[marks[-1][1] - 1]}")
    print(f"Stepped back to picture {back} and continued", flush=True)

    view.sources[0].mode.setCurrentIndex(2)
    select(session, until, 0)
    wait(lambda: board.raster and not capture.running and board.uhd is None, "leave 4K HDR10 for HDMI")
    held = capture.cursor
    phone_sees(lambda state: abs(state["Blue Hour"][0] - held * 100_000) <= 100_000)
    key("home")
    wait(lambda: session.page == "Home", "Home from HDMI")
    key("up")
    key("right")
    key("ok")
    wait(lambda: session.page == "Library", "return to Jellyfin")
    command()
    key("ok")
    wait(lambda: session.page == "Player" and capture.running and anchor() is not None, "resume after HDMI", 30)
    resumed = anchor()
    require(abs(resumed - held * FPS // 100) <= 1, f"Resumed at picture {resumed}, left at block {held}")
    wait(lambda: resumed in observed[marks[-1][1]:], "latched resume picture")
    transition(resumed)
    print(f"Returned from HDMI and resumed at picture {resumed}", flush=True)

    wait(lambda: session.page == "Library" and not capture.running and board.uhd is None,
         "end of the Original and return to SDR", SEEK_SECONDS - resumed / FPS + 20)
    log = bytes(board.trace)
    require(b"LUMO clip complete" in log, "Incomplete playback")
    ends = [offset for offset, _ in marks[1:]] + [len(log)]
    pictures, dropped, errors = 0, 0, []
    for begin, end in zip(anchors, ends, strict=True):
        require(b"LUMO waiting" not in log[begin:end], "Rebuffered during continuous playback")
        run = [(int(n), int(t)) for n, t in PICTURE.findall(log, begin, end)]
        require(all(b > a for (a, _), (b, _) in zip(run, run[1:])), "Repeated or reordered guest pictures")
        pictures += len(run)
        dropped += run[-1][0] + 1 - run[0][0] - len(run)
        for n, t in run:
            block, part = divmod(n * 100, FPS)
            if block + 1 in times:
                errors.append(abs(t - times[block + 1] - part * 10_000 / FPS))
    breaks = [b for a, b in zip(sequences, sequences[1:]) if b != a + 1]
    restarts = {target, back, resumed}
    print(f"{pictures} guest pictures, {dropped} dropped, {len(observed)} latched surfaces checked, "
          f"{len(errors)} timed against sound, max A/V {max(errors) / 1000:.2f} ms", flush=True)
    require(sequences[0] == 1 and all((b - 1) * FPS // 100 in restarts for b in breaks),
            f"PCM restarted away from a seek: blocks {breaks}")
    require(len(errors) >= 0.95 * pictures, "Too few pictures matched to PCM blocks")
    require(dropped < 0.001 * (pictures + dropped), "Dropped at least 0.1% of guest pictures")
    require(max(errors) <= FRAME_US, "Picture and sound separated by more than one frame")
    phone_sees(lambda state: state["Blue Hour"] == [0, True])
    print("Jellyfin confirmed completion and the virtual display returned to SDR.", flush=True)
