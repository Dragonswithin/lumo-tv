#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Play generated films through the sinks into a stand-in for the base, on this computer only.

Run it as `project_step.py python3 -BI web/movie/test.py`. It needs the GStreamer plugins of the
computer with encoders for H.264, HEVC, VP9, VP8, AAC and Opus, and FFmpeg with x265, whose way to
cut a film is part of the test. No sound server, display or TV is used.

Most films run faster than a clock, which leaves little time for each packet. Set
LUMO_MOVIE_SPEED=0 on a computer that is busy or runs this with a low priority. Then all of them
have the speed of a real film.
"""
from pathlib import Path
import contextlib
import os
import struct
import subprocess
import sys
import tempfile
import threading
import time
import wave

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import limits  # noqa: E402
from base import (Base, COUNTS, DRAINED, FAILED, H264, HEADER, HEVC, MOST_PICTURE,  # noqa: E402
                  PAUSE, PICTURE, REFUSED,
                  RESUME, SECOND, SHAPE, SOUND, SOUND_END, START, STOP, VIDEO_END, VP8, VP9, said)

LENGTH, FPS = 6, 25
PARTS = "sinks", "door", "pieces", "references"
SPEED = float(os.environ.get("LUMO_MOVIE_SPEED", 1))
# How each code is made here: the pictures for the encoder, and the encoder with what follows it.
MAKERS = {
    H264: ("I420", "x264enc key-int-max=50 bframes=2 bitrate=600 ! video/x-h264,profile=high ! "
                   "h264parse"),
    HEVC: ("I420", "x265enc key-int-max=50 bitrate=600 speed-preset=ultrafast ! h265parse"),
    "10 bits": ("I420_10LE", "x265enc key-int-max=50 bitrate=600 speed-preset=ultrafast ! "
                             "video/x-h265,profile=main-10 ! h265parse"),
    # With pictures that are not shown, which come in one piece with the next one.
    VP9: ("I420", "vp9enc keyframe-max-dist=50 target-bitrate=600000 deadline=1 cpu-used=4 "
                  "lag-in-frames=16 auto-alt-ref=true ! vp9parse"),
    VP8: ("I420", "vp8enc keyframe-max-dist=50 target-bitrate=600000 deadline=1 cpu-used=4"),
}
MAKERS |= {f"{count} references": ("I420", f"x264enc ref={count} bframes=2 bitrate=2000 ! "
                                           "video/x-h264,profile=high ! h264parse")
           for count in range(8, 17)}


def run(*command):
    subprocess.run([str(part) for part in command], check=True, timeout=60,
                   stdout=subprocess.DEVNULL)


def build(folder):
    (folder / "references.inc").write_text(limits.references())
    flags = subprocess.run(["pkg-config", "--cflags", "--libs", "gstreamer-1.0"], check=True,
                           stdout=subprocess.PIPE).stdout.decode().split()
    run("cc", "-std=gnu11", "-O2", "-g", "-Wall", "-Wextra", "-Werror", "-fPIC", "-shared",
        "-Wl,--no-undefined", "-I", folder, *(HERE / f"{name}.c" for name in PARTS), "-o",
        folder / "libgstlumomovie.so", *flags)


def clip(path, width=320, height=180, dots="1/1", length=LENGTH, muxer="mp4mux", sound=True,
         code=H264, room=()):
    """Key frames every two seconds, so that a seek has to begin before its place. `room` has the
    constant value of each channel, and such sound is stored without loss."""
    form, maker = MAKERS[code]
    voice = ["opusenc"] if muxer == "webmmux" else ["avenc_aac", "!", "aacparse"]
    track = [] if not sound else [
        "audiotestsrc", f"num-buffers={length * 50}", "samplesperbuffer=960", "volume=0.5", "!",
        "audio/x-raw,rate=48000,channels=2", "!", *voice, "!", "queue", "!", "mux."]
    if room:
        plain = path.with_suffix(".wav")
        with wave.open(str(plain), "wb") as file:
            file.setparams((len(room), 2, 48000, 0, "NONE", ""))
            file.writeframes(struct.pack(f"<{len(room)}h", *room) * 48000 * length)
        track = ["filesrc", f"location={plain}", "!", "wavparse", "!", "audioconvert", "!",
                 "flacenc", "!", "flacparse", "!", "queue", "!", "mux."]
    run("gst-launch-1.0", "-q", *muxer.split(), "name=mux", "!", "filesink", f"location={path}",
        "videotestsrc", f"num-buffers={length * FPS}", "pattern=ball", "!",
        f"video/x-raw,format={form},width={width},height={height},framerate={FPS}/1,"
        f"pixel-aspect-ratio={dots}",
        "!", *maker.split(), "!", "queue", "!", "mux.", *track)


def wait(check, seconds=5, what="time is over"):
    until = time.monotonic() + seconds
    while not (value := check()):
        assert time.monotonic() < until, what
        time.sleep(0.005)
    return value


def formats():
    """What the sink for pictures says about itself. WebKit offers this to a page, and stops
    decoding there."""
    return Gst.ElementFactory.find("rialtomsevideosink").get_static_pad_templates()[0].get_caps()


class Player:
    """What WebKit does: playbin3 with both sinks, and formats at which it stops decoding."""

    def __init__(self, path):
        self.bin = Gst.ElementFactory.make("playbin3", None)
        self.video = Gst.ElementFactory.make("rialtomsevideosink", None)
        self.audio = Gst.ElementFactory.make("rialtomseaudiosink", None)
        flags = "video+audio+native-video+native-audio"
        Gst.util_set_object_arg(self.bin, "flags", flags)
        self.bin.props.video_sink, self.bin.props.audio_sink = self.video, self.audio
        self.bin.connect("element-setup", self.setup)
        decode = self.bin.get_by_name("uridecodebin3")
        decode.props.caps = Gst.Caps.merge(formats(), decode.props.caps)
        self.bin.props.uri = path.as_uri()
        self.bus = self.bin.get_bus()

    @staticmethod
    def setup(_, element):
        klass = element.get_metadata(Gst.ELEMENT_METADATA_KLASS)
        assert "Decoder/Video" not in klass or "Sink" in klass, "it decodes"

    def state(self, state, seconds=5):
        self.bin.set_state(state)
        self.settle(state, seconds)

    def settle(self, state, seconds=5):
        result, now, _ = self.bin.get_state(int(seconds * Gst.SECOND))
        assert result == Gst.StateChangeReturn.SUCCESS and now == state, (result, now, self.error())

    def error(self):
        message = self.bus.pop_filtered(Gst.MessageType.ERROR)
        return message and message.parse_error()

    def expect(self, kind, seconds=12):
        kinds = Gst.MessageType.EOS | Gst.MessageType.ERROR
        message = self.bus.timed_pop_filtered(int(seconds * Gst.SECOND), kinds)
        assert message, "neither an end nor an error"
        assert message.type == kind, message.parse_error() if kind == Gst.MessageType.EOS else "EOS"

    def position(self, sink=None):
        known, time_ = (sink or self.video).query_position(Gst.Format.TIME)
        return time_ / Gst.SECOND if known else None

    def seek(self, seconds):
        flags = Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE
        assert self.bin.seek_simple(Gst.Format.TIME, flags, int(seconds * Gst.SECOND))

    def close(self):
        self.bin.set_state(Gst.State.NULL)


@contextlib.contextmanager
def stage(path=None, speed=1, **options):
    options["speed"] = max(1, speed * SPEED)
    with tempfile.TemporaryDirectory() as folder, Base(f"{folder}/movie", **options) as base:
        GLib.setenv("LUMO_MOVIE", base.path, True)
        player = Player(path) if path else None
        try:
            yield base, player
        finally:
            if player:
                player.close()


def check_leads(base):
    for m in base.of(PICTURE, SOUND):
        lead = (m.pts - m.position) / SECOND
        # 20 pictures are allowed in any case. The clock goes on while a message is on its way.
        assert lead <= (1.2 if m.kind == PICTURE else 0.6), (m.kind, lead)


def plays_to_the_end(files):
    for name in ["plain.mp4", "pieces.mp4", "film.mkv"]:
        with stage(files / name, speed=3) as (base, player):
            player.state(Gst.State.PLAYING)
            seen = []
            while not (message := player.bus.pop_filtered(
                    Gst.MessageType.EOS | Gst.MessageType.ERROR)):
                seen.append(player.position())
                time.sleep(0.01)
            assert message.type == Gst.MessageType.EOS, message.parse_error()
            known = [at for at in seen if at is not None]
            assert known == sorted(known) and known[-1] > LENGTH - 0.6, known[-1]
            assert abs(player.position() - LENGTH) < 0.13, player.position()
            pictures, sound = base.of(PICTURE), base.of(SOUND)
            assert len(pictures) == LENGTH * FPS and len(base.numbers()) == 1
            # A file in pieces has no way to make up for the delay of two pictures.
            first = min(m.pts for m in pictures)
            assert first <= 80_000 and base.of(START)[0].pts == 0, (name, first)
            assert abs(sum(len(m.data) for m in sound) / 192_000 - LENGTH) < 0.1
            began = (H264, *base.numbers())
            assert [said(m.pts) or m.pts for m in base.of(SHAPE)] == [began, 320 << 16 | 180]
            assert abs(base.of(VIDEO_END)[0].pts - first - LENGTH * SECOND) < 50_000
            assert not base.late, base.late[:3]
            check_leads(base)
            assert player.video.props.stats.get_value("rendered") == LENGTH * FPS
        assert base.messages[-1].kind == STOP


def measured_counts_follow_the_film(files):
    """Check the two values read by this WPE build, including across a flush."""
    def counts():
        stats = player.video.props.stats
        missing = stats.get_value("dropped") if stats.has_field("dropped") else None
        return stats.get_value("rendered"), missing

    def send(number, shown, missing):
        with base.lock:
            base.peer.sendall(HEADER.pack(number, COUNTS, (shown << 32) | missing, 0))

    path = files / "silent.mp4"
    old = GLib.getenv("LUMO_MOVIE_ALSO") or ""
    try:
        GLib.setenv("LUMO_MOVIE_ALSO", "vp8 no-video-counts", True)
        with stage(path, speed=3) as (base, player):
            player.state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.EOS)
            assert not base.of(COUNTS) and counts() == (2 * FPS, None), counts()

        GLib.setenv("LUMO_MOVIE_ALSO", "vp8 video-counts", True)
        with stage(path, speed=2) as (base, player):
            player.state(Gst.State.PAUSED)
            wait(lambda: base.of(COUNTS))
            first, = base.numbers()
            assert counts() == (0, None)
            send(first, 1, 0)
            wait(lambda: counts() == (1, 0))
            send(first, 12, 3)
            send(first, 12, 3)
            send(first, 10, 2)
            send(first, 14, 3)
            wait(lambda: counts() == (17, 3))
            player.seek(0.6)
            player.settle(Gst.State.PAUSED)
            wait(lambda: len(base.of(COUNTS)) == 2)
            second = base.numbers()[-1]
            send(first, 49, 1)
            send(second, 2, 1)
            wait(lambda: counts() == (20, 4))
            assert [m.number for m in base.of(COUNTS)] == [first, second]
            player.state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.EOS)
            assert counts() == (20, 4), counts()

        with stage(path) as (base, player):
            player.state(Gst.State.PAUSED)
            wait(lambda: base.of(COUNTS))
            assert counts() == (0, None)
            send(base.numbers()[0], 1, 0)
            wait(lambda: counts() == (1, 0))
    finally:
        GLib.setenv("LUMO_MOVIE_ALSO", old, True)


def the_sinks_know_the_end_when_the_page_hears_it(files):
    """WebKit leaves out an end that no sink knows of, as one from before a jump."""
    for name, place in [("silent.mp4", None), ("plain.mp4", None), ("plain.mp4", LENGTH - 0.03)]:
        with stage(files / name, speed=3) as (_, player):
            sinks = [player.video] if name == "silent.mp4" else [player.video, player.audio]
            known = []

            def hear(_, message):
                if message.type == Gst.MessageType.EOS and message.src == player.bin:
                    pads = [sink.get_static_pad("sink") for sink in sinks]
                    known.extend(bool(pad.get_sticky_event(Gst.EventType.EOS, 0)) for pad in pads)
                return Gst.BusSyncReply.PASS

            player.bus.set_sync_handler(hear)
            if place:
                player.state(Gst.State.PAUSED)
                player.seek(place)
                player.settle(Gst.State.PAUSED)
            player.state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.EOS)
            assert known == [True] * len(sinks), (name, place, known)


def a_late_end_cannot_finish_a_seek_or_a_replay(files):
    """Hold the first drain until a seek, then seek again after a real EOS."""
    with stage(files / "silent.mp4", speed=2) as (base, player):
        original, pending, sent = base.say, [], []

        def reply(peer, kind, pts=0):
            if kind == DRAINED and not pending:
                pending.append(base.film.number)
                return
            if pending and not sent and base.film.number != pending[0]:
                peer.sendall(HEADER.pack(pending[0], DRAINED, 0, 0))
                sent.append(base.film.number)
            original(peer, kind, pts)

        base.say = reply
        player.state(Gst.State.PLAYING)
        wait(lambda: pending)
        for n, where in enumerate((0.4, 0.1), start=2):
            player.state(Gst.State.PAUSED)
            player.seek(where)
            player.settle(Gst.State.PAUSED)
            wait(lambda: len(base.numbers()) == n)
            assert not player.bus.timed_pop_filtered(100 * Gst.MSECOND, Gst.MessageType.EOS)
            player.state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.EOS)
            assert base.film.drained and base.film.number == base.numbers()[-1]
            assert not player.bus.timed_pop_filtered(100 * Gst.MSECOND, Gst.MessageType.EOS)
        assert sent == [base.numbers()[1]]


def a_paused_film_has_enough_for_its_first_picture(files):
    with stage(files / "plain.mp4") as (base, player):
        player.state(Gst.State.PAUSED)
        wait(lambda: len(base.of(PICTURE)) >= 20)
        time.sleep(0.5)
        assert [m.kind for m in base.messages[:3]] == [START, PAUSE, SHAPE]
        assert len(base.of(PICTURE)) <= 30 and base.film.ready and not base.of(RESUME)
        assert player.position() == 0
        player.state(Gst.State.PLAYING)
        wait(lambda: (player.position() or 0) > 0.5)
        player.state(Gst.State.PAUSED)
        time.sleep(0.15)
        there = player.position()
        time.sleep(0.4)
        assert there == player.position() and 0.5 < there < 0.8, there
        player.state(Gst.State.PLAYING)
        wait(lambda: player.position() > there + 0.3)
        assert not base.late and len(base.numbers()) == 1


def a_seek_starts_anew(files):
    with stage(files / "plain.mp4", speed=2) as (base, player):
        player.state(Gst.State.PLAYING)
        wait(lambda: (player.position() or 0) > 0.3)
        for place, state in [(3.4, Gst.State.PLAYING), (1.0, Gst.State.PLAYING),
                             (4.9, Gst.State.PAUSED), (0.0, Gst.State.PAUSED)]:
            player.state(state)
            count = len(base.numbers())
            player.seek(place)
            player.settle(state)
            wait(lambda: len(base.numbers()) == count + 1)
            number = base.numbers()[-1]
            origin = base.of(START)[-1].pts / SECOND
            assert abs(origin - place) < 0.001, (origin, place)
            pictures = wait(lambda: base.of(PICTURE, number=number))
            # The nearest key frame, with its settings in front.
            assert abs(pictures[0].pts / SECOND - place // 2 * 2) < 0.001, pictures[0].pts
            assert pictures[0].data.lstrip(b"\0")[1] & 31 in (7, 9), pictures[0].data[:8]
            if state == Gst.State.PLAYING:
                wait(lambda: (player.position() or 0) > place + 0.2)
            else:
                time.sleep(0.2)
                assert abs(player.position() - place) < 0.001
            assert not base.late, base.late[:3]
        # From the end back to the middle, as for playing again.
        player.state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.EOS)
        player.state(Gst.State.PAUSED)
        player.seek(4)
        player.state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.EOS)
        assert not base.late and len(base.numbers()) == 6
        # It stays the same film for the base.
        assert {said(m.pts) for m in base.of(SHAPE)} - {None} == {(H264, base.numbers()[0])}


def many_seeks_in_a_row(files):
    with stage(files / "plain.mp4", speed=2) as (base, player):
        player.state(Gst.State.PLAYING)
        for step in range(40):
            player.seek(step * 37 % 50 / 10)
            time.sleep(step % 5 * 0.012)
        player.settle(Gst.State.PLAYING)
        player.expect(Gst.MessageType.EOS)
        assert not base.late, base.late[:3]


def leaves_and_comes_back(files):
    with stage(files / "plain.mp4", speed=2) as (base, player):
        for round_ in range(3):
            player.state(Gst.State.PLAYING)
            wait(lambda: (player.position() or 0) > 0.2)
            player.close()
            wait(lambda: base.messages[-1].kind == STOP)
            assert len(base.numbers()) == round_ + 1
        assert base.connections == 1


def only_one_film_plays(files):
    with stage(files / "plain.mp4", speed=2) as (base, player):
        player.state(Gst.State.PLAYING)
        wait(lambda: (player.position() or 0) > 0.2)
        second = Player(files / "silent.mp4")
        try:
            second.bin.set_state(Gst.State.PLAYING)
            time.sleep(0.5)
            assert len(base.numbers()) == 1 and not player.error()
            player.close()
            second.expect(Gst.MessageType.EOS)
            assert len(base.numbers()) == 2 and not base.late
            assert not base.of(SOUND, number=base.numbers()[-1])
        finally:
            second.close()


def a_film_without_a_picture_leaves_the_next_one_alone(files):
    with stage(files / "plain.mp4", refuses=REFUSED) as (base, player):
        player.bin.set_state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.ERROR)
        base.refuses = None
        player.close()
        player.state(Gst.State.PLAYING)
        wait(lambda: (player.position() or 0) > 0.2)
        assert base.connections == 1


def a_film_that_failed_lets_the_next_one_begin(files):
    """A page can leave the player of a broken film as it is and open another one. The base says that
    the film failed, or the sink refuses one of its pictures."""
    pictures, sound = samples(files / "plain.mp4", "video"), samples(files / "plain.mp4", "audio")
    for who in ("base", "sink"):
        with stage(speed=2) as (base, _):
            tracks, second = Tracks(files), Player(files / "silent.mp4")
            tracks.push("video", pictures[:40])
            tracks.push("audio", sound[:75])
            try:
                tracks.line.set_state(Gst.State.PLAYING)
                wait(lambda: base.film and base.film.position > SECOND // 2)
                second.bin.set_state(Gst.State.PLAYING)
                time.sleep(0.3)
                assert len(base.numbers()) == 1 and not second.error()
                if who == "base":
                    with base.lock:
                        base.say(base.peer, FAILED)
                else:
                    tracks.push("video", [heavy(pictures[40], MOST_PICTURE)])
                # The first one is still there, and nobody has paused it.
                second.expect(Gst.MessageType.EOS)
                assert len(base.numbers()) == 2 and not base.late
            finally:
                second.close()
                tracks.line.set_state(Gst.State.NULL)


def a_turn_is_not_a_change_of_size(files):
    """The decoder cannot turn or mirror the coded pixels. No side-on picture may slip through.
    The same sink must accept an ordinary film immediately after the refusal."""
    plain = files / "original.mp4"
    clip(plain, width=640, height=360, length=1, sound=False)
    with stage(plain, speed=2) as (base, player):
        for turn in (90, 180, 270):
            path = files / f"turn-{turn}.mp4"
            run("ffmpeg", "-nostdin", "-v", "error", "-display_rotation", turn, "-i", plain,
                "-an", "-c", "copy", path)
            player.bin.props.uri = path.as_uri()
            player.bin.set_state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.ERROR, seconds=3)
            player.close()
            assert not base.of(PICTURE), turn
        player.bin.props.uri = plain.as_uri()
        player.state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.EOS)
        assert len(base.of(PICTURE)) == FPS


def a_film_with_too_many_references_ends_at_once(files):
    """The decoder would leave out a part of the film or all of it. Nobody can ask for the number of
    references, so the page has to hear of it before the film begins."""
    for width, rows, count, plays in [
            (1920, 1080, 16, False), (1920, 1080, 9, False), (1920, 1080, 8, True),
            (1920, 976, 10, False), (1920, 960, 11, False), (1920, 960, 10, True),
            (1920, 800, 16, True), (1280, 960, 11, True), (1280, 960, 16, True),
            (1616, 960, 16, False), (1440, 1080, 11, False)]:
        reference_clip(files, width, rows, count, plays)


def measured_widths_with_the_same_picture_area(files):
    """The M60-D1 loses frames at one size while playing another with the same area."""
    refused = files / "ten.mp4"
    allowed = files / "nine.mp4"
    for path, count in [(refused, 10), (allowed, 9)]:
        clip(path, width=1440, height=1080, length=1, sound=False, code=f"{count} references")
    with stage(refused, speed=2) as (base, player):
        player.bin.set_state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.ERROR, seconds=3)
        player.close()
        assert not base.of(PICTURE)
        player.bin.props.uri = allowed.as_uri()
        player.state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.EOS)
        assert len(base.of(PICTURE)) == FPS

    for width, rows, count, plays in [
            (1600, 960, 16, False),
            (1536, 960, 16, True),
            (1552, 960, 16, False),
            (1664, 960, 12, True),
            (1664, 960, 14, False),
            (1792, 960, 11, True),
            (1792, 960, 12, False),
            (1536, 976, 16, True),
            (1536, 1008, 16, False),
            (1664, 1040, 10, True),
            (1680, 1040, 10, False),
            (1792, 1080, 9, True),
            (1808, 1080, 9, False),
    ]:
        reference_clip(files, width, rows, count, plays)


def reference_clip(files, width, rows, count, plays):
    path = files / f"references-{width}-{rows}-{count}.mp4"
    clip(path, width=width, height=rows, length=1, sound=False, code=f"{count} references")
    with stage(path, speed=2) as (base, player):
        player.bin.set_state(Gst.State.PLAYING)
        player.expect(Gst.MessageType.EOS if plays else Gst.MessageType.ERROR)
        assert len(base.of(PICTURE)) == (FPS if plays else 0), (width, rows, count)


def the_number_of_references_is_read_right(files):
    """x264 writes the settings in every way that films use: with and without colors, with lists of
    its own, with pictures in halves, and with numbers in which an extra byte is needed."""
    program, streams, right = files / "references", [], []
    flags = subprocess.run(["pkg-config", "--cflags", "--libs", "glib-2.0"], check=True,
                           stdout=subprocess.PIPE).stdout.decode().split()
    run("cc", "-std=gnu11", "-g", "-Wall", "-Wextra", "-Werror", "-fsanitize=address,undefined",
        "-fno-sanitize-recover=all", "-I", os.environ["TMPDIR"],
        HERE / "test_references.c", HERE / "references.c", "-o",
        program, *flags)
    for profile, rows, count, more in [
            ("high", 1080, 16, ""), ("high", 1080, 8, ""), ("high", 1080, 9, "cqm=jvt"),
            ("high", 960, 10, ""), ("high", 960, 11, ""), ("high", 976, 10, ""),
            ("high", 1080, 4, "cqm=jvt"), ("high", 800, 16, "cqm=jvt"), ("main", 1080, 12, ""),
            ("main", 1080, 5, ""), ("constrained-baseline", 1080, 10, ""), ("high", 720, 16, ""),
            ("constrained-baseline", 1080, 3, ""), ("high", 1080, 12, "interlaced=1"),
            ("high", 1080, 4, "interlaced=1"), ("high", 1080, 15, "fps=30000/1001:force-cfr=1")]:
        stream = files / f"{len(streams)}.h264"
        line = Gst.parse_launch(
            f"videotestsrc num-buffers=2 ! video/x-raw,format=I420,width=1920,height={rows} ! "
            f'x264enc ref={count} option-string="{more}" ! video/x-h264,profile={profile},'
            f"stream-format=byte-stream ! filesink location={stream}")
        line.set_state(Gst.State.PLAYING)
        message = line.get_bus().timed_pop_filtered(
            30 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
        assert message and message.type == Gst.MessageType.EOS, (more, message)
        line.set_state(Gst.State.NULL)
        streams.append(stream)
        limit = 16 if rows <= 800 else 10 if rows <= 960 else 8
        right.append("fits" if count <= limit else "too many")
    answers = subprocess.run([program, *streams], check=True, stdout=subprocess.PIPE)
    assert answers.stdout.decode().split("\n")[:-1] == right, answers.stdout.decode()


def says_what_fails(files):
    for answer in [REFUSED, FAILED]:
        with stage(files / "plain.mp4", refuses=answer) as (base, player):
            player.bin.set_state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.ERROR)
    with stage(files / "plain.mp4") as (base, player):
        player.state(Gst.State.PLAYING)
        wait(lambda: (player.position() or 0) > 0.2)
        base.peer.shutdown(2)
        player.expect(Gst.MessageType.ERROR)
        player.close()
        # The next film connects again.
        player.bin.set_state(Gst.State.PLAYING)
        wait(lambda: (player.position() or 0) > 0.2)
        assert base.connections == 2
    GLib.setenv("LUMO_MOVIE", "/nowhere", True)
    player = Player(files / "plain.mp4")
    player.bin.set_state(Gst.State.PLAYING)
    player.expect(Gst.MessageType.ERROR)
    player.close()


class Tracks:
    """Both sinks behind sources of the test, like the media source of a page."""

    def __init__(self, files, sound=True):
        self.line = Gst.Pipeline.new(None)
        self.bus = self.line.get_bus()
        self.source = {}
        for kind, sink in [("video", "rialtomsevideosink"), ("audio", "rialtomseaudiosink")]:
            if kind == "audio" and not sound:
                continue
            source = Gst.ElementFactory.make("appsrc", kind)
            source.props.format, source.props.max_bytes = Gst.Format.TIME, 0
            target = Gst.ElementFactory.make(sink, None)
            self.line.add(source)
            self.line.add(target)
            assert source.link(target)
            self.source[kind] = source, target

    def push(self, kind, samples):
        for sample in samples:
            flow = self.source[kind][0].emit("push-sample", sample)
            assert flow in (Gst.FlowReturn.OK, Gst.FlowReturn.FLUSHING), flow

    def end(self, kind):
        self.source[kind][0].emit("end-of-stream")

    def flush(self, kind, seeks):
        pad = self.source[kind][0].get_static_pad("src")
        assert pad.push_event(Gst.Event.new_flush_start())
        assert pad.push_event(Gst.Event.new_flush_stop(seeks))


def samples(path, track):
    """The compressed pictures of a file, or its plain sound."""
    chain = {
        "video": "h264parse ! video/x-h264,stream-format=avc,alignment=au",
        "hevc": "h265parse ! video/x-h265,stream-format=hvc1,alignment=au",
        "vp8": "identity",
        "audio": "avdec_aac ! audioconvert ! audio/x-raw,format=S16LE,layout=interleaved",
    }[track]
    demuxer = "matroskademux" if track == "vp8" else "qtdemux"
    track = "audio" if track == "audio" else "video"
    line = Gst.parse_launch(f"filesrc location={path} ! {demuxer} name=d d.{track}_0 ! queue ! "
                            f"{chain} ! appsink name=out sync=false max-buffers=0")
    line.set_state(Gst.State.PLAYING)
    out, found = line.get_by_name("out"), []
    while sample := out.emit("try-pull-sample", 3 * Gst.SECOND):
        found.append(sample)
    line.set_state(Gst.State.NULL)
    assert found
    return found


def moved(sample, by):
    buffer = sample.get_buffer().copy()
    buffer.pts += int(by * Gst.SECOND)
    if buffer.dts != Gst.CLOCK_TIME_NONE:
        buffer.dts += int(by * Gst.SECOND)
    return Gst.Sample.new(buffer, sample.get_caps(), None, None)


def another_size_in_the_middle(files):
    small, wide = samples(files / "plain.mp4", "video"), samples(files / "wide.mp4", "video")
    with stage(speed=3) as (base, _):
        tracks = Tracks(files, sound=False)
        tracks.push("video", small + [moved(sample, LENGTH) for sample in wide])
        tracks.end("video")
        tracks.line.set_state(Gst.State.PLAYING)
        message = tracks.bus.timed_pop_filtered(9 * Gst.SECOND,
                                                Gst.MessageType.EOS | Gst.MessageType.ERROR)
        assert message and message.type == Gst.MessageType.EOS
        tracks.line.set_state(Gst.State.NULL)
        # 720x576 of a wide picture are 1047 square dots across.
        shapes = [(at, m.pts >> 16, m.pts & 0xffff) for at, m in enumerate(base.messages)
                  if m.kind == SHAPE and not said(m.pts)]
        assert [shape[1:] for shape in shapes] == [(320, 180), (1047, 576)], shapes
        assert base.messages[shapes[-1][0] + 1].kind == PICTURE
        assert len(base.numbers()) == 1 and not base.late


def every_code_plays_and_jumps(files):
    """`first` tells from the bytes of a key frame whether its settings are in front."""
    def of_hevc(data):
        return data.lstrip(b"\0")[1] >> 1 & 63 in (32, 35)

    def of_vp9(data):
        return data[0] >> 1 == 0x41 and data[1:4] == b"\x49\x83\x42"

    def of_vp8(data):
        return not data[0] & 1 and data[3:6] == b"\x9d\x01\x2a"

    for name, code, first in [("hevc.mp4", HEVC, of_hevc), ("deep.mkv", HEVC, of_hevc),
                              ("film.webm", VP9, of_vp9), ("old.webm", VP8, of_vp8)]:
        with stage(files / name, speed=2) as (base, player):
            player.state(Gst.State.PLAYING)
            wait(lambda: (player.position() or 0) > 0.5, what=name)
            player.seek(3.4)
            player.settle(Gst.State.PLAYING)
            player.expect(Gst.MessageType.EOS)
            before, after = base.numbers()
            for number in (before, after):
                # If the sound is here first, another film's code can come before the right one.
                both = base.of(SHAPE, PICTURE, number=number)
                told = [said(m.pts) or m.pts for m in both[:[m.kind for m in both].index(PICTURE)]]
                assert told[-2:] == [(code, before), 320 << 16 | 180], (name, told)
                assert len(told) <= 3, (name, told)
                assert len(told) == len(base.of(SHAPE, number=number)), name
                assert first(base.of(PICTURE, number=number)[0].data), name
            pictures = base.of(PICTURE, number=after)
            assert abs(pictures[0].pts / SECOND - 2) < 0.05, (name, pictures[0].pts)
            # HEVC can put pictures behind a key frame that are shown before it and need others from
            # before the jump. The base gets these, too.
            shown = [m for m in pictures if m.pts >= pictures[0].pts]
            assert len(shown) == (LENGTH - 2) * FPS, (name, len(shown))
            if code == VP9:
                # A picture that is not shown comes in one piece with the next. The end of the piece
                # says so.
                assert any(m.data[-1] & 0xe0 == 0xc0 for m in pictures), "none is hidden"
            sound = base.of(SOUND, number=after)
            assert abs(sum(len(m.data) for m in sound) / 192_000 - (LENGTH - 3.4)) < 0.1, name
            assert not base.late, (name, base.late[:3])
            check_leads(base)


def a_hidden_picture_goes_along(files):
    """In VP8 it comes alone, with a time just before that of the next one. The decoder needs it."""
    pictures = samples(files / "old.webm", "vp8")
    place = 60
    with stage(speed=3) as (base, _):
        tracks = Tracks(files, sound=False)
        tracks.push("video", pictures[:place] + [hidden(pictures[place])] + pictures[place:])
        tracks.end("video")
        tracks.line.set_state(Gst.State.PLAYING)
        assert tracks.bus.timed_pop_filtered(9 * Gst.SECOND, Gst.MessageType.EOS)
        tracks.line.set_state(Gst.State.NULL)
        came = base.of(PICTURE)
        assert [bool(m.data[0] & 16) for m in came].index(False) == place
        assert len(came) == len(pictures) + 1 and not base.late
        assert came[place + 1].pts - came[place].pts == 1000


def hidden(sample):
    old = sample.get_buffer()
    data = old.extract_dup(0, old.get_size())
    buffer = Gst.Buffer.new_wrapped(bytes([data[0] & ~16]) + data[1:])
    buffer.pts = old.pts - Gst.MSECOND
    buffer.set_flags(Gst.BufferFlags.DELTA_UNIT | Gst.BufferFlags.DECODE_ONLY)
    return Gst.Sample.new(buffer, sample.get_caps(), None, None)


def another_code_needs_a_new_start(files):
    """The decoder is open for one code. In the middle the film ends with an error, and after a seek
    the other code plays."""
    old, new = samples(files / "plain.mp4", "video"), samples(files / "hevc.mp4", "hevc")
    for seeks in (False, True):
        with stage(speed=3) as (base, _):
            tracks = Tracks(files, sound=False)
            tracks.push("video", old[:50])
            tracks.line.set_state(Gst.State.PLAYING)
            wait(lambda: len(base.of(PICTURE)) == 50)
            if seeks:
                tracks.flush("video", True)
            tracks.push("video", new if seeks else [moved(sample, 2) for sample in new])
            tracks.end("video")
            message = tracks.bus.timed_pop_filtered(9 * Gst.SECOND,
                                                    Gst.MessageType.EOS | Gst.MessageType.ERROR)
            tracks.line.set_state(Gst.State.NULL)
            codes = [said(m.pts) for m in base.of(SHAPE) if said(m.pts)]
            if seeks:
                assert message.type == Gst.MessageType.EOS, message.parse_error()
                # A decoder that got no picture out of one code can still have some in the other.
                assert codes == list(zip([H264, HEVC], base.numbers(), strict=True)), codes
                assert len(base.of(PICTURE, number=base.numbers()[1])) == LENGTH * FPS
            else:
                assert message and message.type == Gst.MessageType.ERROR, "it goes on"
                assert codes == [(H264, base.numbers()[0])] and len(base.of(PICTURE)) == 50, codes


def the_sink_takes_what_the_tv_plays(files):
    """WebKit asks for profile and level only in H.264, and never for the size. In the other codes a
    page hears yes to all of them, so what the decoder does not play has to end here."""
    size = "video/x-h264,profile=high,level=(string)5.1,width=%d,height=%d"
    for caps, plays in [("video/x-h264,profile=high,level=(string)4.2", True),
                        ("video/x-h264,profile=high,level=(string)5.1", True),
                        (size % (1920, 1080), True), (size % (1080, 1920), True),
                        (size % (3840, 2160), False), (size % (1920, 2160), False),
                        ("video/x-h264,profile=high-10", False),
                        ("video/x-h265", True),
                        ("video/x-h265,profile=main-10,level=(string)5.1", True),
                        ("video/x-h265,profile=main-12", False),
                        ("video/x-h265,profile=main-10,level=(string)6", False),
                        ("video/x-vp9", True), ("video/x-vp9,profile=(string)0", True),
                        ("video/x-vp9,profile=(string)2", False),
                        ("video/x-vp9,profile=(string)0,alignment=(string)frame", False),
                        ("video/x-vp8", True), ("video/x-av1", False)]:
        assert formats().can_intersect(Gst.Caps.from_string(caps)) == plays, caps
    deep = Gst.Caps.from_string("video/x-vp9,profile=(string)2,width=320,height=180")
    with stage() as (base, _):
        tracks = Tracks(files, sound=False)
        sample = Gst.Sample.new(Gst.Buffer.new_wrapped(b"\x92\x49\x83\x42"), deep, None, None)
        tracks.source["video"][0].emit("push-sample", sample)
        tracks.line.set_state(Gst.State.PLAYING)
        assert tracks.bus.timed_pop_filtered(5 * Gst.SECOND, Gst.MessageType.ERROR), "it plays"
        tracks.line.set_state(Gst.State.NULL)
        assert not base.of(PICTURE)


def what_came_later_needs_the_word_of_the_base(files):
    """The class of the sink exists once in a program, so another one asks here."""
    ask = ("import gi; gi.require_version('Gst', '1.0'); from gi.repository import Gst; "
           "Gst.init(None); sink = Gst.ElementFactory.make('rialtomsevideosink', None); "
           "caps = sink.get_static_pad('sink').query_caps(None).to_string(); "
           "print([name in caps for name in ('x-h264', 'x-h265', 'x-vp9', 'x-vp8')])")
    for words, vp8 in [(None, False), ("", False), ("dolby-vision", False), ("vp80 vp", False),
                       ("dolby-vision vp8", True)]:
        surroundings = dict(os.environ, GST_REGISTRY=str(files / "registry"))
        surroundings.pop("LUMO_MOVIE_ALSO")
        if words is not None:
            surroundings["LUMO_MOVIE_ALSO"] = words
        (files / "registry").unlink(missing_ok=True)
        heard = subprocess.run([sys.executable, "-I", "-c", ask], env=surroundings, check=True,
                               timeout=60, stdout=subprocess.PIPE).stdout.decode().strip()
        assert heard == str([True, True, True, vp8]), (words, heard)


def a_track_repeats_itself(files):
    """A page replaced what was loaded, and the browser hands it over again from a key frame."""
    pictures, sound = samples(files / "plain.mp4", "video"), samples(files / "plain.mp4", "audio")
    with stage() as (base, _):
        tracks = Tracks(files)
        tracks.push("audio", sound)
        tracks.end("audio")
        tracks.push("video", pictures[:40])
        tracks.line.set_state(Gst.State.PLAYING)
        wait(lambda: len(base.of(PICTURE)) >= 38 and base.film.position > SECOND)
        tracks.flush("video", False)
        tracks.push("video", pictures)
        tracks.end("video")
        message = tracks.bus.timed_pop_filtered(9 * Gst.SECOND,
                                                Gst.MessageType.EOS | Gst.MessageType.ERROR)
        assert message and message.type == Gst.MessageType.EOS, message and message.parse_error()
        tracks.line.set_state(Gst.State.NULL)
        times = [m.pts for m in base.of(PICTURE)]
        assert len(times) == len(set(times)), "a picture came twice"
        assert len(base.numbers()) == 1
        assert len(times) == LENGTH * FPS, "a picture is missing"
        assert abs(sum(len(m.data) for m in base.of(SOUND)) / 192_000 - LENGTH) < 0.1


def another_quality_for_what_waits(files):
    """A page puts another quality in the place of what the browser has, but the base has not."""
    small, wide = samples(files / "plain.mp4", "video"), samples(files / "wide.mp4", "video")
    replaced = small[:50] + [moved(sample, 2) for sample in wide] + small[100:]
    # The base has pictures up to 1.6 or 2.4 seconds when others come from two seconds on. In the
    # second case it has some that are replaced. The others there build on pictures that it never
    # got, so it goes on with the next key frame.
    for had, goes_on in [(40, 40), (60, 100)]:
        with stage() as (base, _):
            tracks = Tracks(files, sound=False)
            tracks.push("video", small[:had])
            tracks.line.set_state(Gst.State.PLAYING)
            wait(lambda: len(base.of(PICTURE)) == had, what=f"{had} pictures")
            tracks.flush("video", False)
            tracks.push("video", replaced)
            tracks.end("video")
            message = tracks.bus.timed_pop_filtered(9 * Gst.SECOND,
                                                    Gst.MessageType.EOS | Gst.MessageType.ERROR)
            assert message and message.type == Gst.MessageType.EOS, base.error
            tracks.line.set_state(Gst.State.NULL)
            times = [m.pts for m in base.of(PICTURE)]
            wanted = [sample.get_buffer().pts // 1000
                      for sample in small[:had] + replaced[goes_on:]]
            assert times == wanted, (had, len(times), sorted(set(wanted) ^ set(times))[:3])
            assert len(base.numbers()) == 1


class Source:
    """The sinks behind pads that go on after their end, like those of a page's media source."""

    def __init__(self, *kinds):
        self.line = Gst.Pipeline.new(None)
        self.bus = self.line.get_bus()
        self.tracks = {}
        for kind in kinds:
            sink = Gst.ElementFactory.make(f"rialtomse{kind}sink", None)
            self.line.add(sink)
            pad = Gst.Pad.new(kind, Gst.PadDirection.SRC)
            pad.set_active(True)
            assert pad.link(sink.get_static_pad("sink")) == Gst.PadLinkReturn.OK
            self.tracks[kind] = pad, None

    def bring(self, kind, samples, begin=0):
        """All of them and the end, in a thread of its own. A flush stops it."""
        pad = self.tracks[kind][0]

        def run():
            segment = Gst.Segment()
            segment.init(Gst.Format.TIME)
            segment.start = segment.time = segment.position = int(begin * Gst.SECOND)
            pad.push_event(Gst.Event.new_stream_start(kind))
            if samples:
                pad.push_event(Gst.Event.new_caps(samples[0].get_caps()))
            pad.push_event(Gst.Event.new_segment(segment))
            if all(pad.push(s.get_buffer().copy()) == Gst.FlowReturn.OK for s in samples):
                pad.push_event(Gst.Event.new_eos())

        thread = threading.Thread(target=run, daemon=True)
        self.tracks[kind] = pad, thread
        thread.start()

    def flush(self, kind, seeks=False):
        pad, thread = self.tracks[kind]
        assert pad.push_event(Gst.Event.new_flush_start())
        thread.join(3)
        assert not thread.is_alive(), "the sink holds its thread in a flush"
        assert pad.push_event(Gst.Event.new_flush_stop(seeks))


def a_seek_after_a_repeat_loses_nothing(files):
    """The page replaces what was loaded and jumps before any of it has come."""
    pictures = samples(files / "plain.mp4", "video")
    with stage() as (base, _):
        source = Source("video")
        source.line.set_state(Gst.State.PLAYING)
        source.bring("video", pictures)
        wait(lambda: base.film and base.film.position > SECOND // 2)
        source.flush("video")
        source.flush("video", seeks=True)
        # The key frame that this place needs is before it.
        source.bring("video", pictures[50:100], begin=3)
        message = source.bus.timed_pop_filtered(
            9 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
        assert message and message.type == Gst.MessageType.EOS, base.error
        source.line.set_state(Gst.State.NULL)
        times = [m.pts for m in base.of(PICTURE, number=base.numbers()[-1])]
        assert [m.pts for m in base.of(START)] == [0, 3 * SECOND]
        assert len(times) == 50, (len(times), times[:1])


def a_pause_after_one_track_keeps_the_end(files):
    """The sound or the pictures are over, and the viewer pauses before the rest is."""
    pictures, sound = samples(files / "plain.mp4", "video"), samples(files / "plain.mp4", "audio")
    for shown, heard in [(75, 50), (25, 120)]:
        with stage() as (base, _):
            source = Source("video", "audio")
            source.line.set_state(Gst.State.PLAYING)
            source.bring("video", pictures[:shown])
            source.bring("audio", sound[:heard])
            wait(lambda: base.film and base.film.position > 1.5 * SECOND)
            for state in (Gst.State.PAUSED, Gst.State.PLAYING):
                source.line.set_state(state)
                assert source.line.get_state(3 * Gst.SECOND).state == state
                assert not source.bus.timed_pop_filtered(200 * Gst.MSECOND, Gst.MessageType.EOS)
            message = source.bus.timed_pop_filtered(
                5 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
            assert message and message.type == Gst.MessageType.EOS, (shown, heard, "no end")
            there = base.film.position / SECOND
            assert there > 2.4, (shown, heard, there)
            assert not source.bus.timed_pop_filtered(300 * Gst.MSECOND, Gst.MessageType.EOS)
            source.line.set_state(Gst.State.NULL)


def more_pictures_after_the_end(files):
    """A page adds to a film whose end is known, and the browser hands over the pictures around this
    place and the new ones. The base takes none after the end of a stream, so there is a new one."""
    ends = Gst.MessageType.EOS | Gst.MessageType.ERROR
    pictures, sound = samples(files / "plain.mp4", "video"), samples(files / "plain.mp4", "audio")

    def until(some, end):
        return [s for s in some if s.get_buffer().pts < end * Gst.SECOND]

    before, after = until(pictures, 2.4), until(pictures[50:], 4)
    # The sound can come again, too, or stay. Then its thread waits for its end or is done. A media
    # element pauses at its end, and has to be played again.
    for when, again in [("over", "both"), ("over, paused", "pictures"), ("soon", "pictures"),
                        ("soon, paused", "both")]:
        with stage(speed=2) as (base, _):
            source = Source("video", "audio")
            source.line.set_state(Gst.State.PLAYING)
            source.bring("video", before)
            source.bring("audio", until(sound, 2.4))
            if "over" in when:
                message = source.bus.timed_pop_filtered(9 * Gst.SECOND, ends)
                assert message and message.type == Gst.MessageType.EOS
                # The clock of the base goes on.
                time.sleep(0.3)
            else:
                wait(lambda: base.of(VIDEO_END) and base.of(SOUND_END) and
                     base.film.position > 2 * SECOND)
                assert not base.film.drained
            if "paused" in when:
                source.line.set_state(Gst.State.PAUSED)
                source.line.get_state(3 * Gst.SECOND)
            source.flush("video")
            if again == "both":
                source.flush("audio")
            source.bring("video", after)
            wait(lambda: len(base.numbers()) == 2, what="no new start")
            if again == "both":
                source.bring("audio", until(sound, 4)[90:])
            if "paused" in when:
                assert source.line.get_state(3 * Gst.SECOND)[:2] == (
                    Gst.StateChangeReturn.SUCCESS, Gst.State.PAUSED)
                assert not base.film.drained
                source.line.set_state(Gst.State.PLAYING)
            message = source.bus.timed_pop_filtered(6 * Gst.SECOND, ends)
            assert message and message.type == Gst.MessageType.EOS, (when, again, base.error)
            there = base.film.position / SECOND
            assert not source.bus.timed_pop_filtered(200 * Gst.MSECOND, ends)
            source.line.set_state(Gst.State.NULL)
            assert not base.late and there >= 3.96, (when, again, there, base.late[:3])
            first, second = base.of(START)
            where = second.pts / SECOND
            # Where the last picture or the last sound was over, or where the film was held.
            assert 2.39 < where < 2.43 if "over" in when else 2 < where < 2.43, (when, where)
            assert [m.number for m in base.of(VIDEO_END)] == [first.number, second.number]
            times = [m.pts for m in base.of(PICTURE, number=second.number)]
            assert times == [s.get_buffer().pts // 1000 for s in after], (when, again, times)


def the_same_end_comes_again(files):
    """The page takes away what is behind this place and brings nothing, so the end stays."""
    pictures = [s for s in samples(files / "plain.mp4", "video") if s.get_buffer().pts < Gst.SECOND]
    ends = Gst.MessageType.EOS | Gst.MessageType.ERROR
    for is_over in (False, True):
        with stage() as (base, _):
            source = Source("video")
            source.line.set_state(Gst.State.PLAYING)
            source.bring("video", pictures)
            if is_over:
                message = source.bus.timed_pop_filtered(5 * Gst.SECOND, ends)
                assert message and message.type == Gst.MessageType.EOS
            else:
                wait(lambda: base.of(VIDEO_END) and base.film.position > SECOND // 2)
            source.flush("video")
            source.bring("video", [])
            message = source.bus.timed_pop_filtered(5 * Gst.SECOND, ends)
            assert message and message.type == Gst.MessageType.EOS, (is_over, base.error)
            assert base.film.drained and base.film.position / SECOND > 0.95
            source.line.set_state(Gst.State.NULL)
            assert len(base.of(VIDEO_END)) == len(base.numbers()) == 1


def a_slow_source_holds_the_film(files):
    pictures = samples(files / "plain.mp4", "video")
    with stage() as (base, _):
        tracks = Tracks(files, sound=False)
        tracks.push("video", pictures[:30])
        tracks.line.set_state(Gst.State.PLAYING)
        wait(lambda: base.film and base.film.held and base.film.position > SECOND // 2,
             what="the clock ran away")
        time.sleep(0.5)
        held = base.film.position
        assert 1 < held / SECOND < 1.2, held
        tracks.push("video", pictures[30:100])
        wait(lambda: base.film.position > held + SECOND // 2)
        assert not base.late and [m.kind for m in base.of(PAUSE, RESUME)][-2:] == [PAUSE, RESUME]
        tracks.line.set_state(Gst.State.NULL)


def loads_while_it_is_paused(files):
    """WebKit pauses a file after a seek until enough of it is there, and the queue fills up."""
    pictures = samples(files / "plain.mp4", "video")
    with stage() as (base, _):
        tracks = Tracks(files, sound=False)
        tracks.push("video", pictures[:30])
        tracks.line.set_state(Gst.State.PLAYING)
        wait(lambda: base.film and base.film.held and base.film.position > SECOND // 2)
        tracks.line.set_state(Gst.State.PAUSED)
        tracks.push("video", pictures[30:])
        time.sleep(0.5)
        held = base.film.position
        tracks.line.set_state(Gst.State.PLAYING)
        wait(lambda: base.film.position > held + SECOND // 2, what="it stayed held")
        assert not base.late
        tracks.line.set_state(Gst.State.NULL)


def the_sound_can_be_longer(files):
    """A seek behind the last picture. The sound comes first, so the base waits for pictures. None
    of it may be lost when it turns out that there are none."""
    sound = samples(files / "plain.mp4", "audio")[:60]
    with stage(speed=2) as (base, _):
        tracks = Tracks(files)
        tracks.push("audio", sound)
        tracks.line.set_state(Gst.State.PLAYING)
        wait(lambda: base.of(SHAPE))
        time.sleep(0.2)
        tracks.end("video")
        tracks.end("audio")
        assert tracks.bus.timed_pop_filtered(5 * Gst.SECOND, Gst.MessageType.EOS), "it still waits"
        assert not base.late and len(base.numbers()) == 1
        assert sum(len(m.data) for m in base.of(SOUND)) == sum(
            sample.get_buffer().get_size() for sample in sound)
        tracks.line.set_state(Gst.State.NULL)


def the_pictures_can_be_longer(files):
    """The base waits a while for sound that is late. It has to know that none is missing."""
    pictures, sound = (samples(files / "plain.mp4", kind) for kind in ("video", "audio"))
    with stage() as (base, _):
        tracks = Tracks(files)
        tracks.push("video", pictures[:60])
        tracks.push("audio", sound[:30])
        tracks.end("video")
        tracks.end("audio")
        tracks.line.set_state(Gst.State.PLAYING)
        assert tracks.bus.timed_pop_filtered(8 * Gst.SECOND, Gst.MessageType.EOS), "it still waits"
        assert not base.late and not base.stops and base.film.drained
        assert [m.pts for m in base.of(SOUND_END)] == [ends(sound[29])]
        tracks.line.set_state(Gst.State.NULL)


def ends(sample):
    """The end of a sample in microseconds."""
    return (sample.get_buffer().pts + sample.get_buffer().duration) // 1000


def a_gap_in_the_sound(files):
    """Some files say that nothing comes for a while, and others just go on at a later time."""
    pictures, sound = (samples(files / "plain.mp4", kind) for kind in ("video", "audio"))
    before, after = sound[:30], [moved(sample, 1.5) for sample in sound[30:60]]
    for says_so in (True, False):
        with stage() as (base, _):
            tracks = Tracks(files)
            tracks.push("video", pictures)
            tracks.push("audio", before)
            tracks.line.set_state(Gst.State.PLAYING)
            if says_so:
                last = before[-1].get_buffer()
                wait(lambda: base.of(SOUND) and base.of(SOUND)[-1].pts >= last.pts // 1000)
                pad = tracks.source["audio"][0].get_static_pad("src")
                gap = Gst.Event.new_gap(last.pts + last.duration, 3 * Gst.SECOND // 2)
                assert pad.push_event(gap)
            tracks.push("audio", after)
            wait(lambda: base.film and base.film.position > ends(after[0]),
                 what="it stands still in the gap")
            assert not base.late and not base.stops
            assert ends(before[-1]) in [m.pts for m in base.of(SOUND_END)]
            tracks.line.set_state(Gst.State.NULL)


def large_pictures_wait_by_their_bytes(files):
    """The base goes on with 4.5 MB of pictures, even if they are only a moment of the film. Its
    queue has room for two of the largest ones, and must not be full while the film is held."""
    pictures = [heavy(sample, 700_000) for sample in samples(files / "plain.mp4", "video")]
    with stage() as (base, _):
        tracks = Tracks(files, sound=False)
        tracks.push("video", pictures)
        tracks.line.set_state(Gst.State.PAUSED)
        wait(lambda: len(base.of(PICTURE)) >= 10)
        time.sleep(0.3)
        assert MOST_PICTURE <= sum(len(m.data) for m in base.of(PICTURE)) < 2 * MOST_PICTURE
        tracks.line.set_state(Gst.State.PLAYING)
        wait(lambda: base.film.position > SECOND, what="it still waits")
        assert not base.late
        tracks.line.set_state(Gst.State.NULL)


def heavy(sample, size):
    """The same picture with more bytes, in a unit that means nothing to a decoder."""
    # H.264, 7.3.2.3: a message of the encoder's user, and the length of it in bytes of 255 at most.
    length = b"\xff" * (size // 255) + bytes([size % 255])
    message = bytes([6, 5]) + length + b"\x55" * size + b"\x80"
    old = sample.get_buffer()
    data = len(message).to_bytes(4, "big") + message + old.extract_dup(0, old.get_size())
    buffer = Gst.Buffer.new_wrapped(data)
    buffer.pts, buffer.dts, buffer.duration = old.pts, old.dts, old.duration
    buffer.set_flags(old.get_flags() & Gst.BufferFlags.DELTA_UNIT)
    return Gst.Sample.new(buffer, sample.get_caps(), None, None)


def the_page_has_its_own_volume(files):
    loud = samples(files / "plain.mp4", "audio")[:60]

    def peak(volume, mute):
        with stage(speed=3) as (base, _):
            tracks = Tracks(files)
            sink = tracks.source["audio"][1]
            sink.props.volume, sink.props.mute = volume, mute
            tracks.end("video")
            tracks.push("audio", loud)
            tracks.end("audio")
            tracks.line.set_state(Gst.State.PLAYING)
            assert tracks.bus.timed_pop_filtered(5 * Gst.SECOND, Gst.MessageType.EOS)
            tracks.line.set_state(Gst.State.NULL)
            data = b"".join(m.data for m in base.of(SOUND))
            return max(abs(value) for value in memoryview(data).cast("h"))

    whole, half, none = peak(1, False), peak(0.5, False), peak(1, True)
    assert whole > 15_000 and abs(half - whole / 2) <= 1 and none == 0, (whole, half, none)
    assert peak(4, False) == 32768 or peak(4, False) == 32767


def box(name, *parts):
    data = b"".join(parts)
    return struct.pack(">I4s", len(data) + 8, name.encode()) + data


LASTS = 40  # each picture of the pieces below, in units of the track


def header(places, first=None, lists=1, usual=False, signed=False, delay=2, extras=0, sound=False):
    """The header of a piece. `places` has for each picture, in the order of decoding, where it is
    shown. `first` is what the first one says instead. `usual` says once for all how long they last,
    and `extras` has more numbers in front of what matters."""
    first = places[0] if first is None else first
    delays = [round((place - at + delay) * LASTS)
              for at, place in enumerate([first, *places[1:]])]
    form = ">i" if signed else ">I"
    flags = (0 if usual else 0x100) | 0x200 | (0 if sound else 0x800) | (0x405 if extras else 0)
    each = [(b"" if usual else struct.pack(">I", LASTS)) + struct.pack(">I", 1000) +
            (struct.pack(">I", 0x10000) if extras else b"") +
            (b"" if sound else struct.pack(form, value)) for value in delays]
    size = -(-len(each) // lists)
    runs = [box("trun", struct.pack(">II", signed << 24 | flags, len(part)),
                bytes(8) if extras else b"", *part)
            for part in (each[at:at + size] for at in range(0, len(each), size))]
    head = struct.pack(">II", (8 if usual else 0) | (3 if extras else 0), 1) + (
        bytes(12) if extras else b"") + (struct.pack(">I", LASTS) if usual else b"")
    return box("traf", box("tfhd", head), box("tfdt", struct.pack(">IQ", 1 << 24, 5000)), *runs)


def piece(*tracks):
    return box("moof", box("mfhd", struct.pack(">II", 0, 1)), *tracks)


def through(*parts):
    """What the filter before WebKit's reader makes of these parts."""
    line = Gst.parse_launch("appsrc name=in format=bytes ! lumopieces ! "
                            "appsink name=out sync=false max-buffers=0")
    line.set_state(Gst.State.PLAYING)
    for part in parts:
        # The end of what a page hands over is an empty one.
        buffer = Gst.Buffer.new_wrapped(part) if part else Gst.Buffer.new()
        line.get_by_name("in").emit("push-buffer", buffer)
    line.get_by_name("in").emit("end-of-stream")
    found = []
    while sample := line.get_by_name("out").emit("try-pull-sample", 3 * Gst.SECOND):
        found.append(sample.get_buffer().extract_dup(0, sample.get_buffer().get_size()))
    line.set_state(Gst.State.NULL)
    return found


def a_piece_gets_its_first_picture_back(files):
    # The first picture is shown after the two that follow it. FFmpeg gives it their first place.
    places = [2, 1, 0, 6, 4, 3, 5, 10, 8, 7, 9]
    shapes = [{}, {"lists": 2}, {"lists": 11}, {"usual": True}, {"extras": 1},
              {"usual": True, "extras": 1, "lists": 3}, {"signed": True, "delay": -3}]
    for shape in shapes:
        wrong, right = piece(header(places, 0, **shape)), piece(header(places, **shape))
        assert wrong != right and through(wrong) == [right], shape
        assert through(right) == [right], shape
    # With one and with three pictures before it, and with a time that is off by a rounding.
    for places, first in [([1, 0, 3, 2, 5, 4], 0), ([3, 1, 0, 2, 7, 5, 4, 6], 0),
                          ([2, 1, 0, 3, 4, 5], 0.05), ([2, 1, 0, 3, 4, 5], -0.05)]:
        assert through(piece(header(places, first))) == [piece(header(places))], (places, first)

    wrong, right = piece(header([2, 1, 0, 3, 4, 5], 0)), piece(header([2, 1, 0, 3, 4, 5]))
    sound = header([0, 1, 2, 3], sound=True)
    both = [header([2, 1, 0, 3, 4, 5], first) for first in (0, None)]
    assert through(piece(sound, both[0], sound)) == [piece(sound, both[1], sound)]
    # What comes before and after it stays, and so does the next piece, if it is right.
    front, film = box("styp", b"msdh") + box("sidx", bytes(40)), bytes(range(256)) * 9
    large = struct.pack(">I4sQ", 1, b"mdat", len(film) + 16) + film
    parts = [front + wrong + box("mdat", film) + right + large + wrong, wrong + large, large]
    assert through(*parts) == [
        front + right + box("mdat", film) + right + large + right, right + large, large]


def other_pieces_stay_as_they_are(files):
    wrong = piece(header([2, 1, 0, 3, 4, 5], 0))
    alone = [piece(header(places, first, **shape)) for places, first, shape in [
        ([0, 1, 2, 3, 4], None, {}),                      # nothing is out of order
        ([0, 4, 2, 1, 3], None, {}),
        ([2, 1, 0, 6, 4, 3, 5], None, {}),
        ([0, 1, 2, 3, 4], None, {"sound": True}),
        ([2, 1, 0, 3, 4, 5], 0, {"sound": True}),
        ([2, 0], 0, {}), ([0], None, {}), ([], None, {}), # too few to know
        ([2, 1, 0, 3, 4, 5], -1, {}),                     # early, but alone there
        ([0, 0, 1, 2, 3, 4], None, {}),                   # no place is empty
        ([20, *range(20), *range(21, 30)], 0, {}),        # or one that no code can mean
        ([0, 1, 2, 5, 6, 7], None, {}),                   # a hole of the film
    ] if places]
    # A list that promises more than it has, one that says it has no delays and holds more than it
    # says, one with a length of nothing, and one without the distances between the pictures.
    many, bare = bytearray(wrong), bytearray(wrong)
    bare[wrong.index(b"trun") + 6] &= ~0x08
    many[wrong.index(b"trun") + 8:wrong.index(b"trun") + 12] = b"\xff\xff\xff\xff"
    none = bytearray(wrong)
    none[wrong.index(b"trun") - 4:wrong.index(b"trun")] = bytes(4)
    still = wrong.replace(struct.pack(">I", LASTS) + struct.pack(">I", 1000), bytes(4) +
                          struct.pack(">I", 1000))
    unknown = bytearray(piece(header([2, 1, 0, 3, 4, 5], 0, usual=True)))
    unknown[unknown.index(b"tfhd") + 7] = 0
    for part in [*alone, bytes(many), bytes(bare), bytes(none), still, bytes(unknown), b"",
                 b"moof", bytes(300), b"\xff" * 300]:
        assert through(part) == [part], part
    # Cut off anywhere, or with any byte broken, it only must not read or write behind its end.
    # The sanitizers of `movie-asan` see that.
    for at in range(len(wrong)):
        assert through(wrong[:at]) == [wrong[:at]]
        broken = bytearray(wrong)
        broken[at] ^= 0xff
        assert [len(part) for part in through(bytes(broken))] == [len(wrong)]


def pieces_of_ffmpeg_show_every_picture(files):
    """The same with the program that makes them: a film whose key pictures have others behind them
    that are shown before them, which x265 does if nobody forbids it."""
    run("ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
        f"testsrc2=s=320x180:r={FPS}:d={LENGTH}", "-c:v", "libx265", "-preset", "ultrafast",
        "-x265-params", "open-gop=1:keyint=50:min-keyint=50:scenecut=0:bframes=3:b-adapt=0:"
        "log-level=error", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", files / "groups.mp4")
    folder = files / "cut"
    folder.mkdir()
    run("ffmpeg", "-nostdin", "-v", "error", "-y", "-i", files / "groups.mp4", "-c", "copy",
        "-tag:v", "hvc1", "-f", "hls", "-hls_time", "2", "-hls_playlist_type", "vod",
        "-hls_segment_type", "fmp4", "-hls_segment_filename", folder / "%d.mp4",
        folder / "main.m3u8")
    parts = [(folder / name).read_bytes() for name in ("init.mp4", "0.mp4", "1.mp4", "2.mp4")]
    before, after = shown_times(parts), shown_times(through(*parts))
    assert len(after) == LENGTH * FPS
    assert len(set(before)) == len(after) - 2, "FFmpeg does it right now, this can go"
    steps = {round((b - a) * FPS / Gst.SECOND, 3) for a, b in zip(sorted(after), sorted(after)[1:])}
    assert steps == {1}, steps


def shown_times(parts):
    """When WebKit's reader for MP4 says that each picture is shown."""
    line = Gst.parse_launch("appsrc name=in format=bytes caps=video/quicktime,"
                            "variant=(string)mse-bytestream ! qtdemux name=d d.video_0 ! "
                            "appsink name=out sync=false max-buffers=0")
    line.set_state(Gst.State.PLAYING)
    for part in parts:
        line.get_by_name("in").emit("push-buffer", Gst.Buffer.new_wrapped(part))
    line.get_by_name("in").emit("end-of-stream")
    found = []
    while sample := line.get_by_name("out").emit("try-pull-sample", 3 * Gst.SECOND):
        found.append(sample.get_buffer().pts)
    line.set_state(Gst.State.NULL)
    return found


def webkit_takes_the_sinks(files):
    """GStreamerQuirkRialto.cpp and GStreamerRegistryScanner.cpp ask for this."""
    find = Gst.ElementFactory.find
    video, audio = find("rialtomsevideosink"), find("rialtomseaudiosink")
    assert video.get_rank() > Gst.Rank.MARGINAL and audio
    assert {"Decoder", "Video"} <= set(video.get_metadata("klass").split("/"))
    for factory, kind in ((video, "video/x-h264"), (audio, "audio/x-raw")):
        caps = [t.static_caps.get() for t in factory.get_static_pad_templates()]
        assert len(caps) == 1 and not caps[0].is_any()
        assert caps[0].get_structure(0).get_name() == kind


def many_channels_become_two(files):
    """Speech in a film is in the center only. It has to be as loud as the studios mean it."""
    for room, left, right in [((1000, 2000, 4000, 8000, 3000, 5000), 4207, 5914),
                              ((0, 0, 20000, 0, 0, 0), 10000, 10000),
                              ((0, 0, 0, 0, 1000, 2000, 4000, 8000), 2500, 5000),
                              ((-30000, 30000, 30000, 30000, 30000, 30000), 8787, 32767),
                              ((5000,), 5000, 5000), ((300, -400), 300, -400)]:
        clip(files / "room.mkv", muxer="matroskamux", length=2, room=room)
        with stage(files / "room.mkv", speed=3) as (base, player):
            player.state(Gst.State.PLAYING)
            player.expect(Gst.MessageType.EOS)
            sound = b"".join(m.data for m in base.of(SOUND))
            assert len(sound) == 2 * 192_000, len(sound)
            heard = set(struct.iter_unpack("<2h", sound))
            assert all(abs(a - left) < 5 and abs(b - right) < 5 for a, b in heard), (room, heard)


def main():
    scratch = Path(os.environ["TMPDIR"])
    assert str(scratch).startswith("/var/tmp/project-step."), "Use project_step.py"
    with tempfile.TemporaryDirectory() as folder:
        files = Path(folder)
        clip(files / "plain.mp4")
        clip(files / "pieces.mp4", muxer="mp4mux fragment-duration=500")
        clip(files / "film.mkv", muxer="matroskamux")
        clip(files / "hevc.mp4", code=HEVC)
        clip(files / "deep.mkv", muxer="matroskamux", code="10 bits")
        clip(files / "film.webm", muxer="webmmux", code=VP9)
        clip(files / "old.webm", muxer="webmmux", code=VP8)
        clip(files / "silent.mp4", length=2, sound=False)
        clip(files / "wide.mp4", width=720, height=576, dots="16/11", length=2, sound=False)
        chosen = sys.argv[1:]
        tests = [webkit_takes_the_sinks, the_sink_takes_what_the_tv_plays,
                 what_came_later_needs_the_word_of_the_base, plays_to_the_end,
                 measured_counts_follow_the_film, the_sinks_know_the_end_when_the_page_hears_it,
                 a_late_end_cannot_finish_a_seek_or_a_replay,
                 every_code_plays_and_jumps, a_hidden_picture_goes_along,
                 another_code_needs_a_new_start,
                 a_paused_film_has_enough_for_its_first_picture,
                 a_seek_starts_anew, many_seeks_in_a_row, leaves_and_comes_back,
                 only_one_film_plays, a_film_without_a_picture_leaves_the_next_one_alone,
                 a_film_that_failed_lets_the_next_one_begin,
                 a_turn_is_not_a_change_of_size, a_film_with_too_many_references_ends_at_once,
                 measured_widths_with_the_same_picture_area,
                 the_number_of_references_is_read_right, says_what_fails,
                 another_size_in_the_middle, a_track_repeats_itself, another_quality_for_what_waits,
                 a_seek_after_a_repeat_loses_nothing, a_pause_after_one_track_keeps_the_end,
                 more_pictures_after_the_end, the_same_end_comes_again, a_slow_source_holds_the_film,
                 loads_while_it_is_paused, the_sound_can_be_longer, the_pictures_can_be_longer,
                 a_gap_in_the_sound, large_pictures_wait_by_their_bytes,
                 the_page_has_its_own_volume, many_channels_become_two,
                 a_piece_gets_its_first_picture_back, other_pieces_stay_as_they_are,
                 pieces_of_ffmpeg_show_every_picture]
        for test in tests:
            if not chosen or test.__name__ in chosen:
                before = time.monotonic()
                test(files)
                print(f"{test.__name__.replace('_', ' ')}: {time.monotonic() - before:.1f} s",
                      flush=True)


if __name__ == "__main__":
    os.environ["GST_PLUGIN_PATH"] = os.environ["TMPDIR"]
    os.environ["GST_REGISTRY"] = os.environ["TMPDIR"] + "/registry"
    os.environ["GST_REGISTRY_FORK"] = "no"
    os.environ["LUMO_MOVIE_ALSO"] = "vp8"
    import gi
    gi.require_version("Gst", "1.0")
    from gi.repository import GLib, Gst
    # The plugin has to exist before GStreamer looks for it.
    build(Path(os.environ["TMPDIR"]))
    Gst.init(None)
    # As on the TV, where the engine has no decoder for pictures. A parser cuts them as the best
    # decoder likes it.
    for factory in Gst.ElementFactory.list_get_elements(
            Gst.ELEMENT_FACTORY_TYPE_DECODER | Gst.ELEMENT_FACTORY_TYPE_MEDIA_VIDEO, Gst.Rank.NONE):
        if factory.get_name() != "rialtomsevideosink":
            factory.set_rank(Gst.Rank.NONE)
    main()
