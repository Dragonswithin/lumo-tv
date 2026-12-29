#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Host-only playbin exercise with measured synthetic audio feedback."""
from array import array
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import argparse
import hashlib
import os
from pathlib import Path
import select
import socket
import stat
import statistics
import struct
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
HEADER = struct.Struct("<4s7I3Q")
FEEDBACK = struct.Struct("<4s5IQ")
Record = namedtuple("Record", "magic group pipeline track segment seq op size pts running duration at")
DATA, SEGMENT, PLAYING, PAUSED, FLUSH, EOS, STOP = range(7)
LATENCY = 235_000


def now():
    return time.monotonic_ns() // 1000


@contextmanager
def listen(path):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        server.settimeout(3)
        server.bind(path)
        server.listen(2)
        try:
            yield server
        finally:
            os.unlink(path)


class Track:
    def __init__(self, pcm, capture=None):
        self.pcm = pcm
        self.capture = capture
        self.records = []
        self.updates = []
        self.play = self.position = self.end = 0
        self.active = self.tail = self.silent = False
        self.terminal = self.late = None
        self.retries = 0

    def observe(self, r):
        if r.op == SEGMENT:
            self.identity = r.pipeline, r.track, r.segment
            self.play = self.position = self.end = 0
            self.base = r.running
            self.tail = self.active = False
            self.terminal = None
        elif r.op == PLAYING:
            self.play += 1
            self.active = True
            self.start = self.next = r.at
            self.origin = self.position
        elif r.op in (PAUSED, FLUSH, STOP):
            if self.play:
                self.late = FEEDBACK.pack(b"LCK1", *self.identity, self.play, 2, self.position)
            self.active = False
        elif r.op == EOS:
            self.tail = True
        elif r.size:
            self.end = max(self.end, r.running - self.base + r.duration)
        self.records.append(r)

    def feedback(self, peer):
        stamp = now()
        if not self.pcm or not self.active or self.silent or stamp < self.next:
            return
        if self.terminal:
            self.retries += 1
            try:
                peer.sendall(self.terminal)
            except BrokenPipeError:
                # A final retry can race a new URI after this track's
                # EOS. The reader must still see clean EOF.
                self.active = False
            self.next = stamp + 15_000
            return
        if self.late:
            peer.sendall(self.late)
            self.late = None
        elapsed = stamp - self.start - LATENCY
        status = 1 if elapsed <= 0 else (3 if self.tail else 2)
        self.position = min(self.end, self.origin + max(0, elapsed))
        data = FEEDBACK.pack(b"LCK1", *self.identity, self.play, status, self.position)
        peer.sendall(data)
        self.updates.append((stamp, status, self.position))
        self.next = stamp + 15_000
        if status == 3:
            self.terminal = data

    def read(self, server):
        with server.accept()[0] as peer:
            peer.settimeout(2)
            pending = bytearray()
            while True:
                if select.select([peer], [], [], 0.004)[0]:
                    data = peer.recv(131072)
                    if not data:
                        assert not pending
                        return
                    pending += data
                    while len(pending) >= HEADER.size:
                        fields = HEADER.unpack_from(pending)
                        assert fields[0] == (b"LPC2" if self.pcm else b"LWT2")
                        size = HEADER.size + fields[7]
                        if len(pending) < size:
                            break
                        self.observe(Record(*fields, now()))
                        if self.capture is not None and fields[7]:
                            self.capture(pending[HEADER.size:size])
                        del pending[:size]
                self.feedback(peer)

    def frames(self):
        return [r for r in self.records if r.size]


def wait(check, seconds=2):
    until = now() + seconds * 1_000_000
    while not check():
        if now() >= until:
            raise AssertionError("timed out waiting for playback")
        time.sleep(0.002)


def resumed(audio, video, offset, count):
    # The two socket readers can publish in either order. audio.start
    # still names the previous play until its reader handles PLAYING.
    playing = next((r for r in audio.records[offset:] if r.op == PLAYING), None)
    frames = video.frames()
    if playing is None or len(frames) <= count:
        return False
    skew = frames[count].at - playing.at
    assert abs(skew) < LATENCY, ("resume video minus audio PLAYING (us)", skew)
    return True


def check_resume_observer():
    # Force each reader to win without depending on scheduler timing.
    for skew in (-1_000, 1_000, -LATENCY, LATENCY):
        audio, video = Track(True), Track(False)
        for index, t in enumerate((audio, video)):
            record = Record(b"LPC2" if t.pcm else b"LWT2", 1, 1, 2 + index, 4 + index, 6,
                            SEGMENT, 0, 0, 0, 0, 0)
            t.observe(record)
            t.observe(record._replace(op=PLAYING, at=1))
            if not t.pcm:
                t.observe(record._replace(op=DATA, size=16, at=2))
            t.observe(record._replace(op=PAUSED, at=3))
        offset, count = len(audio.records), len(video.frames())
        at = 3 * LATENCY
        start = audio.records[-1]._replace(op=PLAYING, at=at)
        frame = video.frames()[-1]._replace(at=at + skew)
        video.observe(video.records[-1]._replace(op=PLAYING, at=at - LATENCY))
        if skew < 0:
            video.observe(frame)
            assert frame.at - audio.start >= LATENCY  # Stale anchor would fail.
            assert not resumed(audio, video, offset, count)
            audio.observe(start)
        else:
            audio.observe(start)
            assert not resumed(audio, video, offset, count)
            video.observe(frame)
        try:
            ready = resumed(audio, video, offset, count)
        except AssertionError:
            assert abs(skew) == LATENCY
        else:
            assert ready and abs(skew) < LATENCY


def make_player(flavor, outer):
    # No call to use_clock, set_clock or provide_clock. Let playbin
    # discover the provider through the actual automatic sink bins.
    player = Gst.ElementFactory.make(flavor)
    player.set_property("uri", (Path.cwd() / "clip.mp4").as_uri())
    for kind in ("audio", "video"):
        wrapper = Gst.ElementFactory.make(f"auto{kind}sink")
        if outer and kind == "audio":
            # WebKit builds this bin before the automatic sink chooses
            # its child. Without CLOCK_PROVIDE the pipeline kept system time.
            container = Gst.Bin.new("audio-sink")
            assert container.add(wrapper)
            assert container.add_pad(Gst.GhostPad.new("sink", wrapper.get_static_pad("sink")))
            wrapper = container
        player.set_property(f"{kind}-sink", wrapper)
    return player


def reset_audio_offset(player, audio):
    # Match an outer player setting the public offset after the first
    # quarter second is queued, before the synthetic speaker advances.
    wait(lambda: audio.end >= 250_000 or audio.position > 0)
    assert not audio.position, ("speaker advanced before PCM preload (us)", audio.end)
    children = player.iterate_recurse()
    while True:
        result, child = children.next()
        assert result == Gst.IteratorResult.OK, "missing active PCM sink"
        factory = child.get_factory()
        if factory and factory.get_name() == "lumopcm":
            child.set_property("ts-offset", 0)
            assert child.get_property("ts-offset") == 0 and audio.position == 0
            break
    # Feedback caps position at the received end. Check uncapped demand
    # too, since an underrun can freeze the clock before the next frame.
    due = audio.start + LATENCY
    wait(lambda: audio.updates and audio.updates[-1][0] >= due + 400_000)
    for stamp, status, position in audio.updates:
        if status == 2:
            assert position == stamp - due, ("PCM underrun after ts-offset reset (us)",
                                             position, stamp - due)
    ahead = [r.running - audio.base + due - r.at for r in audio.frames()
             if 250_000 <= r.running - audio.base < 400_000]
    assert ahead and min(ahead) > 0, ("late PCM after ts-offset reset (us)", ahead)
    print(f"Reset ts-offset during startup. Minimum PCM lead {min(ahead)} us.")


def check(lead, flavor, outer, reset_offset=False):
    player = make_player(flavor, outer)
    audio, video = Track(True), Track(False)

    def state(target):
        player.set_state(target)
        result, current, _ = player.get_state(2 * Gst.SECOND)
        if current != target:
            msg = player.get_bus().timed_pop_filtered(0, Gst.MessageType.ERROR)
            raise AssertionError((result, current, target, msg.parse_error() if msg else None))

    def freeze(clock):
        t, count = clock.get_time(), len(video.frames())
        time.sleep(0.08)
        assert clock.get_time() == t and len(video.frames()) == count
        return t, count

    def resume(clock):
        held, count = freeze(clock)
        offset = len(audio.records)
        state(Gst.State.PLAYING)
        wait(lambda: resumed(audio, video, offset, count))
        assert clock.get_time() == held + 50 * Gst.MSECOND
        time.sleep(0.04)
        assert clock.get_time() == held + 50 * Gst.MSECOND
        wait(lambda: clock.get_time() >= held + 150 * Gst.MSECOND)

    with listen("pcm") as a, listen("video") as v, ThreadPoolExecutor(2) as pool:
        readers = [pool.submit(audio.read, a), pool.submit(video.read, v)]
        try:
            state(Gst.State.PAUSED)
            wait(lambda: len(video.frames()) == 1)
            assert not audio.frames()
            state(Gst.State.PLAYING)
            clock = player.get_clock()
            assert clock.get_name() == "lumo-media-clock"
            wait(lambda: audio.play and audio.frames())
            if reset_offset:
                reset_audio_offset(player, audio)
            wait(lambda: len(video.frames()) >= 12)
            frames = video.frames()[1:12]
            errors = [r.at - audio.start - LATENCY - r.running for r in frames]
            assert min(errors) >= -lead * 1000 - 2000
            assert abs(statistics.median(errors) + lead * 1000) < 40_000, errors
            initial = [r.running for r in audio.frames() if r.at - audio.start < LATENCY]
            assert 200_000 <= max(initial) <= 250_000
            print(f"{flavor} selected {clock.get_name()}. Median video minus synthetic audio "
                  f"{statistics.median(errors) / 1000:.2f} ms with {lead} ms requested lead.")

            state(Gst.State.PAUSED)
            wait(lambda: video.records[-1].op == audio.records[-1].op == PAUSED)
            resume(clock)
            audio.silent = True
            time.sleep(0.06)
            held, _ = freeze(clock)
            audio.silent = False
            wait(lambda: clock.get_time() > held)

            state(Gst.State.PAUSED)
            flags = Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE
            assert player.seek_simple(Gst.Format.TIME, flags, 2 * Gst.SECOND)
            state(Gst.State.PAUSED)
            wait(lambda: video.frames()[-1].pts == 2_000_000 and not audio.play)
            resume(clock)
            assert player.seek_simple(Gst.Format.TIME, flags, 11_517_000_000)
            wait(lambda: audio.terminal)
            # Audio has already ended. Its clock must still pace the
            # final pictures, including a user pause in this interval.
            state(Gst.State.PAUSED)
            freeze(clock)
            state(Gst.State.PLAYING)
            msg = player.get_bus().timed_pop_filtered(
                2 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
            assert msg is not None and msg.type == Gst.MessageType.EOS
            wait(lambda: video.records[-1].op == EOS)
            assert audio.records[-1].op == EOS and audio.retries >= 3
            assert video.records[-1].at > audio.records[-1].at
            assert len({r.segment for r in video.frames()}) == 3
        finally:
            player.set_state(Gst.State.NULL)
            for reader in readers:
                reader.result()
    print("Delayed startup, resume, feedback loss, seeks, tail retries and natural EOS passed.")


def fragmented():
    # A durationless GAP at the last PCM boundary can be 666 ns beyond
    # the microsecond clock ceiling. Require the subsequent real EOS on
    # both wires and the bus, even if all pictures and cues arrived.
    player = make_player("playbin3", True)
    stereo = array("h")
    markers = []

    def picture(data):
        assert len(data) == 86410 and data[:10] == struct.pack("<4sHHBB", b"LWV1", 320, 180, 0, 0)
        y = 10 + 32 * 320 + 64
        number = sum((data[y + i * 24] > 128) << (8 - i) for i in range(9))
        flashes = tuple(data[10 + 90 * 320 + x] > 128 for x in (48, 272))
        markers.append((number, flashes))

    audio, video = Track(True, stereo.frombytes), Track(False, picture)
    with listen("pcm") as a, listen("video") as v, ThreadPoolExecutor(2) as pool:
        readers = [pool.submit(audio.read, a), pool.submit(video.read, v)]
        try:
            for state in (Gst.State.PAUSED, Gst.State.PLAYING):
                player.set_state(state)
                assert player.get_state(2 * Gst.SECOND)[1] == state
            assert player.get_clock().get_name() == "lumo-media-clock"
            msg = player.get_bus().timed_pop_filtered(15 * Gst.SECOND, Gst.MessageType.EOS |
                                                       Gst.MessageType.ERROR)
            if msg is None:
                raise AssertionError(("missing fragmented EOS (last audio/video ops, pairs)",
                                      audio.records[-1].op, video.records[-1].op, len(stereo) // 2))
            assert msg.type == Gst.MessageType.EOS, msg.parse_error()
        finally:
            player.set_state(Gst.State.NULL)
            for reader in readers:
                reader.result()
    for track in (audio, video):
        assert [r.op for r in track.records if not r.size] == [SEGMENT, PAUSED, PLAYING, EOS]
        assert track.records[-1].op == EOS
    assert audio.records[0][1:3] == video.records[0][1:3]
    assert len(markers) == len(video.frames()) == 288
    for i, (frame, (number, flashes)) in enumerate(zip(video.frames(), markers)):
        assert frame.running == frame.pts == i * 1_000_000 // 24 and number == i
        assert frame.duration == 41666
        assert flashes == tuple(12 <= i % 24 < 15 and i // 24 % 2 == side for side in (0, 1))
    # This decoder emits the entire final AAC packet, including 512
    # silent pairs beyond the 12 seconds of presented samples.
    assert len(audio.frames()) == 563 and len(stereo) == 576512 * 2 and audio.end == 12_010_666
    for i, block in enumerate(audio.frames()):
        assert block.running == block.pts == i * 1024 * 1_000_000 // 48000
        assert block.size == 4096 and block.duration == 21333
    if sys.byteorder != "little":
        stereo.byteswap()
    # Conversion to S16 can dither silence by one quantization step.
    for second in range(12):
        start = second * 96000
        active, quiet = (stereo[start + side:start + 96000:2] for side in (second % 2, 1 - second % 2))
        assert max(map(abs, quiet)) <= 2 and 48 <= max(map(abs, active)) <= 64
        assert 24000 <= next(i for i, x in enumerate(active) if abs(x) >= 8) < 24144
        assert max(map(abs, active[:23760] + active[30240:])) <= 2
    assert max(map(abs, stereo[576000 * 2:])) <= 2
    print("Fragmented MP4 reached both sink ends and bus EOS with 288 pictures, "
          "576512 stereo pairs and 12 alternating cues.")


def replay_clips():
    # Two finite MP4s finish naturally and have different frame sizes.
    # Use only the same pinned offline encoder as the numbered test card.
    repo = HERE.parents[2]
    lock = (repo / "tools/jellyfin.lock").read_text()
    digest, size, url = next(line.split() for line in lock.splitlines() if "/jellyfin-ffmpeg_" in line)
    cache = Path(os.environ.get("LUMO_SOURCES", repo / "sources"))
    archive = cache / url.rsplit("/", 1)[-1]
    assert archive.stat().st_size == int(size)
    with archive.open("rb") as f:
        assert hashlib.file_digest(f, "sha256").hexdigest() == digest
    subprocess.run(["bsdtar", "-xf", archive, "--no-same-owner", "ffmpeg"], check=True, timeout=10)
    os.environ.pop("FFREPORT", None)
    for name, geometry, duration, tone in (("clip", "160x90", 1, 440), ("next", "192x108", 1.5, 880)):
        subprocess.run([
            "./ffmpeg", "-nostdin", "-v", "error", "-cpuflags", "0", "-filter_threads", "1",
            "-f", "lavfi", "-i", f"testsrc2=size={geometry}:rate=24:duration={duration}",
            "-f", "lavfi", "-i", f"sine=frequency={tone}:sample_rate=48000:duration={duration}",
            "-pix_fmt", "yuv420p", "-color_range", "tv", "-color_primaries", "bt709",
            "-color_trc", "bt709", "-colorspace", "bt709", "-threads:v", "1", "-c:v", "libx264",
            "-x264-params", "bframes=0:keyint=12:scenecut=0:asm=0", "-qp", "18", "-preset",
            "veryfast", "-af", "volume=0.015625", "-ac", "2", "-c:a", "aac", "-b:a", "96k",
            "-movflags", "+faststart", "-map_metadata", "-1", f"{name}.mp4"
        ], timeout=10, check=True)


def replay():
    player = make_player("playbin3", True)
    audio, video = [Track(True) for _ in range(3)], [Track(False) for _ in range(3)]

    def visit(server, tracks):
        for track in tracks:
            track.read(server)
            assert track.records[-1].op == EOS

    def state(target):
        player.set_state(target)
        assert player.get_state(2 * Gst.SECOND)[1] == target

    def finish(index, count):
        assert player.get_clock().get_name() == "lumo-media-clock"
        msg = player.get_bus().timed_pop_filtered(4 * Gst.SECOND, Gst.MessageType.EOS |
                                                   Gst.MessageType.ERROR)
        assert msg is not None and msg.type == Gst.MessageType.EOS, (
            msg.parse_error() if msg else "missing natural EOS")
        for track in (audio[index], video[index]):
            wait(lambda: sum(r.op == EOS for r in track.records) == count)
            assert track.records[-1].op == EOS and track.play == 1

    with listen("pcm") as a, listen("video") as v, ThreadPoolExecutor(2) as pool:
        readers = (pool.submit(visit, a, audio), pool.submit(visit, v, video))
        try:
            state(Gst.State.PAUSED)
            state(Gst.State.PLAYING)
            finish(0, 1)
            # Explicit rewind at EOS. Keep the same two peers and clock.
            flags = Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE
            assert player.seek_simple(Gst.Format.TIME, flags, 0)
            finish(0, 2)
            # READY reopens both sockets, including for the same URI.
            # The visit, listener pair and playbin all stay alive.
            for index, name in enumerate(("clip.mp4", "next.mp4"), start=1):
                state(Gst.State.READY)
                player.set_property("uri", (Path.cwd() / name).as_uri())
                state(Gst.State.PAUSED)
                state(Gst.State.PLAYING)
                finish(index, 1)
        finally:
            player.set_state(Gst.State.NULL)
        for reader in readers:
            reader.result()
    pipelines, tracks, segments = set(), set(), set()
    for a, v in zip(audio, video):
        # A new URI may reuse the old decoder group. Require correct
        # pairing within each playback, never a group change across it.
        assert a.records[0][1:3] == v.records[0][1:3]
    for medium in (audio, video):
        for i, track in enumerate(medium):
            records = track.records
            starts = [r for r in records if r.op == SEGMENT]
            ops = [r.op for r in records if not r.size]
            expected = [SEGMENT, PAUSED, PLAYING, EOS]
            if i == 0:
                expected += [FLUSH, SEGMENT, PLAYING, EOS]
            print("PCM" if track.pcm else "I420", "identities",
                  [r[1:6] for r in starts], "controls", ops)
            assert ops == expected
            assert all(r[1:4] == starts[0][1:4] for r in records)
            pipelines.add(starts[0].pipeline)
            tracks.add(starts[0].track)
            second_movie = i == 2
            for s in starts:
                segments.add(s.segment)
                same = [r for r in records if r.segment == s.segment]
                assert all(r.seq == s.seq for r in same)
                frames = [r for r in same if r.size]
                assert frames[0].op & 0x200 and frames[0].running == 0
                assert all(a.running < b.running for a, b in zip(frames, frames[1:]))
                if track.pcm:
                    pairs = sum(r.size // 4 for r in frames)
                    assert 0 <= pairs - (72000 if second_movie else 48000) <= 1, pairs
                else:
                    pixels = 192 * 108 if second_movie else 160 * 90
                    assert len(frames) == (36 if second_movie else 24)
                    assert all(r.size == 10 + pixels * 3 // 2 for r in frames)
                expected_end = 1_500_000 if second_movie else 1_000_000
                assert abs(frames[-1].running + frames[-1].duration - expected_end) <= 22
    assert len(pipelines) == 1 and len(tracks) == 6 and len(segments) == 8
    print("Natural EOS, flushing replay and two fresh opens in a single playbin3 visit passed.")


def native(lead, play_again, reset_offset=False, fragments=False):
    global Gst
    for key in list(os.environ):
        if key.startswith("GST_"):
            del os.environ[key]
    os.environ.update(HOME=os.getcwd(), XDG_CACHE_HOME=os.getcwd(),
                      GST_PLUGIN_SYSTEM_PATH_1_0="", GST_PLUGIN_PATH_1_0="",
                      GST_REGISTRY=str(Path.cwd() / "local.bin"), GST_REGISTRY_FORK="no")
    for name in ("lumomedia.c", "pixels.h", "clock.h", "test_clock.c"):
        Path(name).write_bytes((HERE / name).read_bytes())
    wire = (HERE / "wire.h").read_text()
    ids = "UI_UID = 26183, WEB_UID = 26184"
    uid = os.getuid()
    assert wire.count(ids) == 1 and wire.count('"/wire/') == 2
    Path("wire.h").write_text(wire.replace('"/wire/', '"./').replace(
        ids, f"UI_UID = {uid}, WEB_UID = {uid}"))
    plugin = Path.cwd() / "libgstlumomedia.so"
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "gstreamer-video-1.0",
                                     "gstreamer-audio-1.0", "gstreamer-base-1.0", "gstreamer-1.0"],
                                    text=True).split()
    compiler = ["clang", "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror",
                "-DLUMO_MEDIA_CLOCK", f"-DLUMO_VIDEO_LEAD_MS={lead}"]
    subprocess.run([*compiler, "test_clock.c", "-o", "test-clock", *flags],
                   timeout=10, check=True)
    subprocess.run(["./test-clock"], timeout=3, check=True)
    subprocess.run([*compiler, "-fPIC", "-shared", "-Wl,--no-undefined", "lumomedia.c",
                    "-o", plugin, *flags], timeout=10, check=True)
    if play_again:
        replay_clips()
    elif fragments:
        subprocess.run([sys.executable, "-BI", HERE.parent / "mse/build.py", Path.cwd() / "clip.mp4"],
                       check=True, timeout=50)
    else:
        subprocess.run(["bash", HERE.parents[1] / "gpu/tests/gst/cues.sh", Path.cwd() / "clip.mp4"],
                       check=True, timeout=20, stdout=subprocess.DEVNULL)
    import gi
    gi.require_version("Gst", "1.0")
    from gi.repository import Gst
    Gst.init(None)
    lib = Path(subprocess.check_output(
        ["pkg-config", "--variable=pluginsdir", "gstreamer-1.0"], text=True).strip())
    for name in ("coreelements", "autodetect", "libav", "isomp4", "videoparsersbad",
                 "audioconvert", "audioresample", "playback", "typefindfunctions",
                 "videoconvertscale", "volume"):
        assert Gst.Plugin.load_file(str(lib / f"libgst{name}.so"))
    assert Gst.Plugin.load_file(str(plugin))
    Gst.ElementFactory.find("lumoframes").set_rank(512)
    if play_again:
        return replay()
    if fragments:
        return fragmented()
    check_resume_observer()
    check(lead, "playbin", False, reset_offset)
    check(lead, "playbin3", True, reset_offset)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--lead", type=int, default=0)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--replay", action="store_true")
    mode.add_argument("--reset-offset", action="store_true")
    mode.add_argument("--fragmented", action="store_true")
    args = parser.parse_args()
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (not __debug__ or scratch.parent != Path("/var/tmp") or
            scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("use a private foreground project step and Python assertions")
    os.umask(0o077)
    os.environ["G_DEBUG"] = "fatal-warnings"
    with tempfile.TemporaryDirectory(dir=scratch) as folder:
        os.chdir(folder)
        try:
            native(args.lead, args.replay, args.reset_offset, args.fragmented)
        finally:
            os.chdir(scratch)
