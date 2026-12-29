#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Host-only sink tests in a private foreground project step."""
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import argparse
import os
from pathlib import Path
import select
import socket
import stat
import struct
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
HEADER = struct.Struct("<4s7I3Q")
Record = namedtuple("Record", "magic group pipeline track segment seq op size pts running duration data")
DATA, SEGMENT, PLAYING, PAUSED, FLUSH, EOS, STOP = range(7)
GAP, DISCONT = 0x100, 0x200
GROUP = 0xFEDCBA98
VIDEO = ("video/x-raw,format=I420,width=8,height=4,interlace-mode=progressive,"
         "framerate=20/1,colorimetry=bt709,pixel-aspect-ratio=1/1")
AUDIO = "audio/x-raw,format=S16LE,layout=interleaved,channels=2,rate=48000"


def command(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, timeout=20).stdout.decode()


def build(src, plugin):
    flags = command("pkg-config", "--cflags", "--libs", "gstreamer-video-1.0",
                    "gstreamer-base-1.0", "gstreamer-1.0").split()
    command("cc", "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror", "-fPIC",
            "-shared", "-Wl,--no-undefined", src, "-o", plugin, *flags)


@contextmanager
def listener(name):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        server.bind(name)
        server.listen(4)
        server.settimeout(2)
        try:
            yield server
        finally:
            os.unlink(name)


def receive(server, records):
    with server.accept()[0] as peer, peer.makefile("rb") as stream:
        peer.settimeout(3)
        while header := stream.read(HEADER.size):
            fields = HEADER.unpack(header)
            assert fields[0] == (b"LPC2" if server.getsockname() == "pcm" else b"LWT2")
            assert all(fields[1:6]) and len(records) < 1000
            size = fields[7]
            if size:
                assert fields[6] & ~(GAP | DISCONT) == 0
                if fields[0] == b"LPC2":
                    assert size <= 19200 and size % 4 == 0
                else:
                    assert size <= 1920 * 1080 * 3 // 2 + 10
            else:
                assert SEGMENT <= fields[6] <= STOP and not fields[10]
                if fields[6] != SEGMENT:
                    assert not any(fields[8:])
            data = stream.read(size)
            assert len(data) == size
            records.append(Record(*fields, data))


@contextmanager
def capture(pipeline, *servers):
    # Replacement tracks use the same listener. Accept them in order.
    def drain(server):
        for source, stream in zip(servers, records):
            if source == server:
                receive(server, stream)

    with ThreadPoolExecutor(max_workers=len(servers)) as pool:
        records = [[] for _ in servers]
        readers = [pool.submit(drain, server) for server in set(servers)]
        try:
            yield records
        finally:
            pipeline.set_state(Gst.State.NULL)
        for reader in readers:
            reader.result()


def expect(pipeline, error=False):
    msg = pipeline.get_bus().timed_pop_filtered(
        3 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
    assert msg is not None, "pipeline timeout"
    assert msg.type == (Gst.MessageType.ERROR if error else Gst.MessageType.EOS), (
        msg.src.get_name(), msg.parse_error() if msg.type == Gst.MessageType.ERROR else "EOS")


def state(pipeline, target):
    pipeline.set_state(target)
    result, current, _ = pipeline.get_state(2 * Gst.SECOND)
    if result == Gst.StateChangeReturn.FAILURE:
        expect(pipeline)
    assert current == target, (result, current, target)


def wait(check):
    until = time.monotonic() + 1
    while not check():
        assert time.monotonic() < until, "record timeout"
        time.sleep(0.002)


def source(pipeline, name, group=GROUP):
    src = pipeline.get_by_name(name)

    def replace(_pad, info):
        if info.get_event().type == Gst.EventType.STREAM_START:
            event = Gst.Event.new_stream_start(name)
            if isinstance(group, str):
                fields = f"GstEventStreamStart, stream-id=(string)test, group-id={group}"
                structure = Gst.Structure.from_string(fields)[0]
                event = Gst.Event.new_custom(Gst.EventType.STREAM_START, structure)
            elif group is not None:
                event.set_group_id(group)
            info.set_event(event)
        return Gst.PadProbeReturn.OK

    src.get_static_pad("src").add_probe(Gst.PadProbeType.EVENT_DOWNSTREAM, replace)
    return src


def push(src, data, pts, duration, gap=False):
    buffer = Gst.Buffer.new_wrapped(data)
    buffer.pts, buffer.duration = pts, duration
    if gap:
        buffer.set_flags(Gst.BufferFlags.GAP)
    assert src.emit("push-buffer", buffer) == Gst.FlowReturn.OK


def controls(stream):
    return [r.op for r in stream if not r.size]


def payloads(stream):
    return [r for r in stream if r.size]


def paired(streams):
    starts = [s[0] for s in streams]
    assert len({(r.group, r.pipeline) for r in starts}) == 1
    assert len({r.track for r in starts}) == len(starts)
    assert len({r.segment for r in starts}) == len(starts)


def markers(video, pcm):
    pipeline = Gst.parse_launch(
        f'appsrc name=v format=time caps="{VIDEO}" ! autovideosink '
        f'appsrc name=a format=time caps="{AUDIO}" ! autoaudiosink')
    v, a = source(pipeline, "v"), source(pipeline, "a")
    sound = []
    pictures = []
    with capture(pipeline, video, pcm) as (frames, blocks):
        pipeline.set_state(Gst.State.PAUSED)
        for i in range(80):
            packet = b"".join(struct.pack("<I", n + 1) for n in range(i * 480, i * 480 + 480))
            push(a, packet, i * 10_000_000, 10_000_000, gap=i == 43)
            sound.append(bytes(1920) if i == 43 else packet)
            if i % 5 == 0:
                packet = bytes([32 + i]) * 48
                push(v, packet, i * 10_000_000, 50_000_000, gap=i == 45)
                pixels = bytes([16]) * 32 + bytes([128]) * 16 if i == 45 else packet
                pictures.append(struct.pack("<4sHHBB", b"LWV1", 8, 4, 0, 0) + pixels)
        for src in (v, a):
            assert src.emit("end-of-stream") == Gst.FlowReturn.OK
        state(pipeline, Gst.State.PAUSED)
        wait(lambda: len(frames) >= 3 and len(blocks) >= 2)
        assert [r.op for r in frames] == [SEGMENT, PAUSED, DISCONT]
        assert [r.op for r in blocks] == [SEGMENT, PAUSED]
        state(pipeline, Gst.State.PLAYING)
        wait(lambda: len(payloads(frames)) >= 3)
        state(pipeline, Gst.State.PAUSED)
        wait(lambda: frames[-1].op == blocks[-1].op == PAUSED)
        counts = len(frames), len(blocks)
        lead = blocks[-2].running - frames[-2].running
        assert 150_000 <= lead <= 310_000, lead
        time.sleep(0.08)
        assert counts == (len(frames), len(blocks))
        state(pipeline, Gst.State.PLAYING)
        expect(pipeline)
    paired((frames, blocks))
    for stream, expected, step in ((frames, pictures, 50_000), (blocks, sound, 10_000)):
        assert controls(stream) == [SEGMENT, PAUSED, PLAYING, PAUSED, PLAYING, EOS], controls(stream)
        assert all(r.group == GROUP and r[1:6] == stream[0][1:6] for r in stream)
        sent = payloads(stream)
        assert [r.data for r in sent] == expected
        assert sent[0].op == DISCONT and sum(bool(r.op & GAP) for r in sent) == 1
        assert all(r.pts == r.running == step * i and r.duration == step
                   for i, r in enumerate(sent))
    print("Shared 32-bit group through both auto sinks. Preroll, pause, resume and EOS exact.")


def seek_markers(lib, video, pcm):
    # Use the approved local encoder and generated, numbered 24 fps test card.
    command("bash", HERE.parents[1] / "gpu/tests/gst/cues.sh", Path.cwd() / "clip.mp4")
    for name in ("libav", "isomp4", "videoparsersbad", "audioconvert", "audioresample"):
        assert Gst.Plugin.load_file(str(lib / f"libgst{name}.so"))
    pipeline = Gst.parse_launch(
        "filesrc location=clip.mp4 ! qtdemux name=d "
        "d.video_0 ! queue ! h264parse ! avdec_h264 max-threads=2 ! autovideosink "
        "d.audio_0 ! queue ! avdec_aac ! audioconvert ! audioresample ! autoaudiosink")
    flags = Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE

    def starts(stream):
        return [r for r in stream if r.op == SEGMENT]

    def number(record):
        assert record.data[:10] == struct.pack("<4sHHBB", b"LWV1", 320, 180, 0, 0)
        return sum((record.data[10 + 32 * 320 + 64 + i * 24] > 128) << (8 - i)
                   for i in range(9))

    with capture(pipeline, video, pcm) as (frames, blocks):
        state(pipeline, Gst.State.PAUSED)
        wait(lambda: len(payloads(frames)) == 1)
        assert pipeline.seek_simple(Gst.Format.TIME, flags, 2 * Gst.SECOND)
        state(pipeline, Gst.State.PAUSED)
        wait(lambda: len(payloads(frames)) == len(starts(blocks)) == 2)
        assert [number(r) for r in payloads(frames)] == [0, 48]
        assert not payloads(blocks)
        state(pipeline, Gst.State.PLAYING)
        wait(lambda: len(payloads(frames)) >= 5)
        assert pipeline.seek_simple(Gst.Format.TIME, flags, 11_517_000_000)
        expect(pipeline)
        # Replay after EOS can reuse the connection but must re-segment.
        assert pipeline.seek_simple(Gst.Format.TIME, flags, 11_917_000_000)
        expect(pipeline)
    paired((frames, blocks))
    for stream in (frames, blocks):
        assert len({r.segment for r in starts(stream)}) == 4
        assert all(r[1:4] == stream[0][1:4] for r in stream)
        assert len(starts(stream)) == 4 and controls(stream).count(FLUSH) == 3
        assert controls(stream).count(EOS) == 2
        assert stream[-1].op == EOS
        for i, start in enumerate(starts(stream)):
            records = [r for r in stream if r.segment == start.segment]
            assert all(r.seq == start.seq for r in records)
            assert records[0] == start and records[1].op in (PAUSED, PLAYING)
            assert records[-1].op == (EOS if start == starts(stream)[-1] else FLUSH)
            packets = payloads(records)
            if packets:
                assert packets[0].op & DISCONT and packets[0].running == 0
            if i >= 2:
                span = 483_000 if i == 2 else 83_000
                assert abs(packets[-1].running + packets[-1].duration - span) <= 22
                if stream is frames:
                    first = 276 if i == 2 else 286
                    assert [number(r) for r in packets] == list(range(first, 288))
    print("Decoded paired H.264/AAC. Paused and playing seeks retired both tracks cleanly.")


def replacement(pcm):
    # Reuse a decoder group and original event sequence to prove neither
    # can cause late samples to be accepted as the replacement track.
    pipelines = []
    for _ in range(2):
        pipeline = Gst.parse_launch(f'appsrc name=src format=time caps="{AUDIO}" ! lumopcm name=sink')
        src = source(pipeline, "src")
        pad = pipeline.get_by_name("sink").get_static_pad("sink")
        with capture(pipeline, pcm, pcm) as (old, new):
            pipeline.set_state(Gst.State.PLAYING)
            push(src, bytes([1]) * 1920, 0, 10_000_000)
            wait(lambda: payloads(old))
            event = Gst.Event.new_stream_start("replacement")
            event.set_group_id(GROUP)
            assert pad.send_event(event)
            assert pad.send_event(Gst.Event.new_caps(Gst.Caps.from_string(AUDIO)))
            segment = Gst.Segment.new()
            segment.init(Gst.Format.TIME)
            segment.start = 5 * 3600 * Gst.SECOND
            event = Gst.Event.new_segment(segment)
            event.set_seqnum(old[0].seq)
            assert pad.send_event(event)
            push(src, bytes([2]) * 19200, segment.start, 100_000_000)
            wait(lambda: payloads(new))
        assert controls(old) == [SEGMENT, PAUSED, PLAYING, STOP]
        assert controls(new) == [SEGMENT, PLAYING, PAUSED, STOP], controls(new)
        assert old[0].group == new[0].group == GROUP
        assert old[0].pipeline == new[0].pipeline and old[0].seq == new[0].seq
        assert old[0].track != new[0].track and old[0].segment != new[0].segment
        assert [r.data for r in payloads(old)] == [bytes([1]) * 1920]
        assert [r.data for r in payloads(new)] == [bytes([2]) * 19200]
        assert new[0].pts == new[2].pts == 18_000_000_000 and not new[2].running
        pipelines.append(old[0].pipeline)
    assert pipelines[0] != pipelines[1]
    print("Replacement with reused group and sequence, independent pipelines and five-hour PTS passed.")


def rejected(video, pcm):
    for group in (None, "(uint)0", "(string)15", "(guint64)4294967297"):
        pipeline = Gst.parse_launch(f'appsrc name=src format=time caps="{AUDIO}" ! lumopcm')
        src = source(pipeline, "src", group)
        try:
            pipeline.set_state(Gst.State.PLAYING)
            push(src, bytes(1920), 0, 10_000_000)
            expect(pipeline, error=True)
        finally:
            pipeline.set_state(Gst.State.NULL)
        assert not select.select([pcm], [], [], 0.01)[0]
    for size, duration in ((19204, 100_020_833), (5, 20_833), (1920, 15_000_000)):
        pipeline = Gst.parse_launch(f'appsrc name=src format=time caps="{AUDIO}" ! lumopcm')
        src = source(pipeline, "src")
        with capture(pipeline, pcm) as (records,):
            pipeline.set_state(Gst.State.PLAYING)
            push(src, bytes(size), 0, duration)
            src.emit("end-of-stream")
            expect(pipeline, error=True)
        assert not payloads(records) and EOS not in controls(records)
    pipeline = Gst.parse_launch(f'appsrc name=src format=time caps="{AUDIO}" ! lumopcm')
    src = source(pipeline, "src")
    with capture(pipeline, pcm) as (records,):
        pipeline.set_state(Gst.State.PLAYING)
        push(src, bytes([1]) * 1920, 0, 10_000_000)
        push(src, bytes([2]) * 1920, 5_000_000, 10_000_000)
        src.emit("end-of-stream")
        expect(pipeline, error=True)
    assert [r.data for r in payloads(records)] == [bytes([1]) * 1920]
    assert EOS not in controls(records)
    large = VIDEO.replace("width=8,height=4", "width=1920,height=1080")
    for close in (False, True):
        pipeline = Gst.parse_launch(f'videotestsrc num-buffers=1 ! {large} ! lumoframes')
        try:
            pipeline.set_state(Gst.State.PLAYING)
            with video.accept()[0] as peer:
                if close:
                    peer.close()
                start = time.monotonic()
                expect(pipeline, error=True)
                assert time.monotonic() - start < 1
                if not close:
                    peer.settimeout(1)
                    sent = sum(len(chunk) for chunk in iter(lambda: peer.recv(65536), b""))
                    assert HEADER.size * 3 < sent < 1920 * 1080 * 3 // 2
        finally:
            pipeline.set_state(Gst.State.NULL)
    print("Malformed groups, invalid PCM, stalled and disconnected peers failed closed.")


def wrong_peer(lib, plugin):
    for path, src, caps, sink in (("video", "videotestsrc", VIDEO, "lumoframes"),
                                  ("pcm", "audiotestsrc", AUDIO, "lumopcm")):
        modules = [lib / "libgstcoreelements.so", lib / f"libgst{src}.so", plugin]
        with listener(path) as server:
            result = subprocess.run(["gst-launch-1.0", "-q", "--gst-plugin-load=" +
                                     ",".join(map(str, modules)), src, "num-buffers=1",
                                     "!", caps, "!", sink], capture_output=True, timeout=3)
            assert result.returncode > 0 and b"Private media stream rejected" in result.stderr
            with server.accept()[0] as peer:
                peer.settimeout(1)
                assert peer.recv(1) == b""
    print("Wrong peer UID rejected before any header or payload.")


def during_write(video):
    # The second picture is larger than the socket queue. Start a pause
    # after its header, then drain it and check framing on both sides.
    caps = VIDEO.replace("width=8,height=4", "width=1920,height=1080")
    pipeline = Gst.parse_launch(f'appsrc name=src format=time caps="{caps}" ! lumoframes name=out')
    samples = []
    pipeline.get_by_name("out").connect("lumo-sample", lambda _, s: samples.append(s.get_buffer().pts))
    src = source(pipeline, "src")
    size = 1920 * 1080 * 3 // 2
    try:
        pipeline.set_state(Gst.State.PAUSED)
        for i in range(4):
            push(src, bytes([i + 32]) * size, i * 50_000_000, 50_000_000, gap=i == 3)
        assert src.emit("end-of-stream") == Gst.FlowReturn.OK
        with video.accept()[0] as peer, peer.makefile("rb") as stream, ThreadPoolExecutor(1) as pool:
            peer.settimeout(2)

            def header(op):
                fields = HEADER.unpack(stream.read(HEADER.size))
                assert fields[6] == op, fields
                assert fields[7] == (size + 10 if op in (DATA, GAP, DISCONT) else 0)

            def picture(i):
                assert stream.read(10) == struct.pack("<4sHHBB", b"LWV1", 1920, 1080, 0, 0)
                assert stream.read(size) == bytes([i + 32]) * size

            header(SEGMENT)
            header(PAUSED)
            header(DISCONT)
            picture(0)
            state(pipeline, Gst.State.PLAYING)
            header(PLAYING)
            header(DATA)
            pause = pool.submit(state, pipeline, Gst.State.PAUSED)
            time.sleep(0.02)
            picture(1)
            pause.result()
            header(PAUSED)
            state(pipeline, Gst.State.PLAYING)
            header(PLAYING)
            header(DATA)
            picture(2)
            header(GAP)
            assert stream.read(10) == struct.pack("<4sHHBB", b"LWV1", 1920, 1080, 0, 0)
            assert stream.read(size) == bytes([16]) * (size * 2 // 3) + bytes([128]) * (size // 3)
            header(EOS)
            expect(pipeline)
    finally:
        pipeline.set_state(Gst.State.NULL)
    assert samples == [0, 50_000_000, 100_000_000]
    print("Pause preserved all three full HD frames and suppressed stale GAP sample bytes.")


def interrupted_flush(pcm):
    pipeline = Gst.parse_launch(f'appsrc name=src format=time caps="{AUDIO}" ! lumopcm name=sink')
    src = source(pipeline, "src")
    with capture(pipeline, pcm, pcm) as (old, new):
        pipeline.set_state(Gst.State.PLAYING)
        push(src, bytes([1]) * 1920, 0, 10_000_000)
        wait(lambda: payloads(old))
        pad = pipeline.get_by_name("sink").get_static_pad("sink")
        assert pad.send_event(Gst.Event.new_flush_start())
        state(pipeline, Gst.State.READY)
        pipeline.set_state(Gst.State.PLAYING)
        push(src, bytes([2]) * 1920, 0, 10_000_000)
        src.emit("end-of-stream")
        expect(pipeline)
    assert controls(old)[-2:] == [FLUSH, STOP]
    assert controls(new) == [SEGMENT, PAUSED, PLAYING, EOS]
    assert new[0].pipeline == old[0].pipeline and new[0].track != old[0].track
    assert [r.data for r in payloads(new)] == [bytes([2]) * 1920]
    print("Stopping during a flush and reusing the same sink preserved only the new track.")


def native():
    global Gst
    for key in list(os.environ):
        if key.startswith("GST_"):
            del os.environ[key]
    os.environ.update(HOME=os.getcwd(), XDG_CACHE_HOME=os.getcwd(),
                      GST_PLUGIN_SYSTEM_PATH_1_0="", GST_PLUGIN_PATH_1_0="",
                      GST_REGISTRY=str(Path.cwd() / "test.bin"), GST_REGISTRY_FORK="no")
    lib = Path(command("pkg-config", "--variable=pluginsdir", "gstreamer-1.0").strip())
    plugin = Path.cwd() / "libgstlumomedia.so"
    build(HERE / "lumomedia.c", plugin)
    listing = command("gst-inspect-1.0", plugin)
    assert "lumoframes:" in listing and "lumopcm:" in listing
    # Only the disposable copy can reach the local test peers.
    for source_file in ("lumomedia.c", "pixels.h"):
        Path(source_file).write_bytes((HERE / source_file).read_bytes())
    wire = (HERE / "wire.h").read_text()
    ids = "UI_UID = 26183, WEB_UID = 26184"
    assert wire.count(ids) == 1 and wire.count('"/wire/') == 2
    wire = wire.replace('"/wire/', '"./')
    uid = os.getuid()
    Path("wire.h").write_text(wire.replace(ids, f"UI_UID = {uid + 1}, WEB_UID = {uid}"))
    build("lumomedia.c", plugin)
    wrong_peer(lib, plugin)
    Path("wire.h").write_text(wire.replace(ids, f"UI_UID = {uid}, WEB_UID = {uid}"))
    build("lumomedia.c", plugin)
    import gi
    gi.require_version("Gst", "1.0")
    from gi.repository import Gst
    Gst.init(None)
    for name in ("coreelements", "app", "autodetect", "videotestsrc", "audiotestsrc"):
        assert Gst.Plugin.load_file(str(lib / f"libgst{name}.so"))
    assert Gst.Plugin.load_file(str(plugin))
    # An explicitly loaded plugin arrives after Gst.init processed rank overrides.
    Gst.ElementFactory.find("lumoframes").set_rank(512)
    with listener("video") as video, listener("pcm") as pcm:
        markers(video, pcm)
        interrupted_flush(pcm)
        during_write(video)
        replacement(pcm)
        rejected(video, pcm)
        if args.mp4:
            seek_markers(lib, video, pcm)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--mp4", action="store_true")
    args = parser.parse_args()
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (not __debug__ or scratch.parent != Path("/var/tmp") or
            scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("use private foreground scratch and Python assertions")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=scratch) as folder:
        os.chdir(folder)
        try:
            native()
        finally:
            os.chdir(scratch)
