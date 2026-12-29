#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Run python3 -BI test.py under the foreground scratch wrapper.

Use --timed to check the optional PCM and frame timestamp protocol,
or --ahead to check the same protocol with early audio scheduling.
Add --mp4 for the three-second clip or --cues for the 12-second timed
card. Both need cached FFmpeg plus host libav, H.264 and MP4 plugins.
All outputs stay in scratch. Neither test starts WebKit or executes ARM.
"""
from concurrent.futures import ThreadPoolExecutor
from collections import namedtuple
from array import array
import argparse
import hashlib
from pathlib import Path
import os
import select
import socket
import stat
import statistics
import struct
import subprocess
import sys
import tempfile
import time


def command(*args):
    return subprocess.run(args, stdout=subprocess.PIPE, check=True, timeout=20).stdout.decode()


def gst_flags():
    flags = command("pkg-config", "--cflags", "--libs", "gstreamer-video-1.0",
                    "gstreamer-base-1.0", "gstreamer-1.0").split()
    if options.timed:
        flags += ["-DLUMO_TIMED_AUDIO", "-I" + str(Path(__file__).resolve().parent)]
    if options.ahead:
        flags += ["-DLUMO_AUDIO_AHEAD"]
    return flags


def build(source, plugin):
    command("cc", "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror", "-fPIC",
            "-shared", "-Wl,--no-undefined", source, "-o", plugin, *gst_flags())


def check_copy(source):
    command("cc", "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror",
            "-fno-builtin-memcpy", "-Wl,--wrap=memcpy", source.with_name("planes.c"),
            "-o", "planes", *gst_flags())
    command("./planes")
    print("Packed planes copied once. Padded, inverted and out-of-bounds checks passed.")


def listener(name):
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(name)
    server.listen(4)
    server.settimeout(1)
    return server


def receive(server, limit=1920 * 1080 * 3 // 2 + 10):
    peer, _ = server.accept()
    with peer:
        peer.settimeout(1)
        data = bytearray()
        while chunk := peer.recv(65536):
            data += chunk
            assert len(data) <= limit
    return data


def clocked(server, limit, pipeline, arrivals, interrupted=False):
    # Record the pipeline running time when each whole payload reaches
    # the reader. Leave header validation to records(), including EOS.
    with server.accept()[0] as peer, peer.makefile("rb") as stream:
        peer.settimeout(2)
        data = bytearray()
        while header := stream.read(40):
            if interrupted and len(header) < 40:
                break
            assert len(header) == 40
            size = struct.unpack_from("<I", header, 12)[0]
            assert len(data) + 40 + size <= limit
            payload = stream.read(size)
            if interrupted and len(payload) < size:
                break
            assert len(payload) == size
            if size:
                arrivals.append(pipeline.get_current_running_time() // 1000)
            data += header
            data += payload
    return data


def lead(blocks, arrivals, ahead):
    assert len(blocks) == len(arrivals)
    pairs = [(b, b.running - t) for b, t in zip(blocks, arrivals)]
    # Include the initial fill and the last sample in the peak bound.
    peak = max(delta + b.duration for b, delta in pairs)
    assert peak <= (350_000 if ahead else 100_000), peak
    typical = statistics.median(delta for b, delta in pairs if b.running >= 500_000)
    assert abs(typical - (250_000 if ahead else 0)) <= 50_000, typical
    return typical


def idle(server):
    assert not select.select([server], [], [], 0.02)[0]


def finish(pipeline, error=False, seconds=3):
    try:
        pipeline.set_state(Gst.State.PLAYING)
        message = pipeline.get_bus().timed_pop_filtered(
            seconds * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
        assert message is not None, "pipeline timeout"
        assert message.type == (Gst.MessageType.ERROR if error else Gst.MessageType.EOS)
        return message
    finally:
        pipeline.set_state(Gst.State.NULL)


def pause(pipeline):
    pipeline.set_state(Gst.State.PAUSED)
    assert pipeline.get_state(Gst.SECOND)[1] == Gst.State.PAUSED


def video_caps(color, width=6, height=4, ratio="1/1"):
    aspect = f",pixel-aspect-ratio=(fraction){ratio}" if ratio else ""
    return (f"video/x-raw,format=I420,width={width},height={height},interlace-mode=progressive,"
            f"framerate=24/1,colorimetry={color}{aspect}")


def samples(pipeline):
    from gi.repository import GObject
    sink = pipeline.get_by_name("out")
    signal = GObject.signal_query(GObject.signal_lookup("lumo-sample", sink.__gtype__))
    assert signal.signal_flags == GObject.SignalFlags.RUN_LAST
    assert signal.return_type == GObject.TYPE_NONE
    assert signal.param_types == (Gst.Sample.__gtype__,)
    kept = []
    # The signal argument is borrowed. Keep a boxed copy with its own
    # references to the original buffer and caps beyond pipeline teardown.
    sink.connect("lumo-sample", lambda _, sample: kept.append(sample.copy()))
    return kept


def check_aspect(server):
    from gi.repository import GstVideo
    # Exercise set_info independently. A matching pad template must not
    # let inconsistent decoded geometry through the second check.
    sink = Gst.ElementFactory.make("lumoframes")
    square = Gst.Caps.from_string(video_caps("bt709"))
    info = GstVideo.VideoInfo.new_from_caps(square)
    for numerator, denominator in ((2, 1), (1, 2), (0, 0)):
        info.par_n, info.par_d = numerator, denominator
        assert not sink.do_set_info(sink, square, info)
    idle(server)

    # Fixed appsrc caps cannot negotiate an upstream rescale. A rejected
    # change must never let stale geometry describe the next picture.
    for ratios in (("1/1",), ("8/9",), ("4/3",), ("0/1",), (None,), ("1/1", "16/15")):
        pipeline = Gst.parse_launch("appsrc name=src format=time ! lumoframes name=out")
        source = pipeline.get_by_name("src")
        kept = samples(pipeline)
        pad = pipeline.get_by_name("out").get_static_pad("sink")
        offered = pad.query_caps(None).get_structure(0)
        assert offered.get_fraction("pixel-aspect-ratio") == (True, 1, 1)
        for i, ratio in enumerate(ratios):
            caps = Gst.Caps.from_string(video_caps("bt709", ratio=ratio))
            assert pad.query_accept_caps(caps) == (ratio == "1/1")
            source.props.caps = caps
            buf = Gst.Buffer.new_wrapped(bytes([i + 1]) * 48)
            buf.pts = i * Gst.SECOND // 24
            buf.duration = Gst.SECOND // 24
            assert source.emit("push-buffer", buf) == Gst.FlowReturn.OK
        assert source.emit("end-of-stream") == Gst.FlowReturn.OK
        rejected = ratios[-1] != "1/1"
        result = finish(pipeline, error=rejected)
        if rejected:
            details = result.parse_error_details()
            assert result.src == source
            assert details.get_value("flow-return") == Gst.FlowReturn.NOT_NEGOTIATED
        if ratios[0] == "1/1":
            assert len(kept) == 2  # One valid preroll and one render.
            assert all(s.get_caps().is_equal(Gst.Caps.from_string(video_caps("bt709")))
                       for s in kept)
            payload = receive(server)
            if options.timed:
                frames = records(payload, b"LWT1", eos=not rejected)
                assert len(frames) == 1
                payload = frames[0].data
            assert payload == struct.pack("<4sHHBB", b"LWV1", 6, 4, 0, 0) + bytes([1]) * 36
        else:
            assert not kept
        idle(server)
    print("Square pixels passed. Missing and anamorphic ratios stopped negotiation safely.")


def check_planes(server, color, full, sd, count):
    # Each Y row has two padding bytes. Each chroma row has one.
    pipeline = Gst.parse_launch("appsrc name=src format=time ! lumoframes name=out")
    source = pipeline.get_by_name("src")
    caps = Gst.Caps.from_string(video_caps(color))
    source.props.caps = caps
    kept = samples(pipeline)
    assert not pipeline.get_by_name("out").props.show_preroll_frame
    expected = bytearray()
    originals = []
    for i in range(count):
        raw = bytearray()
        expected += struct.pack("<4sHHBB", b"LWV1", 6, 4, full, sd)
        for width, rows, start in [(6, 4, 16), (3, 2, 88), (3, 2, 176)]:
            for row in range(rows):
                values = bytes(range(start + row + i, start + row + i + width))
                raw += values + bytes([255]) * (-width % 4)
                expected += values
        buffer = Gst.Buffer.new_wrapped(bytes(raw))
        originals.append(bytes(raw))
        buffer.pts = i * Gst.SECOND // 24
        buffer.duration = Gst.SECOND // 24
        assert source.emit("push-buffer", buffer) == Gst.FlowReturn.OK
    assert source.emit("end-of-stream") == Gst.FlowReturn.OK
    pause(pipeline)
    assert len(kept) == 1
    idle(server)
    start = time.monotonic()
    finish(pipeline)
    if count == 12:
        assert time.monotonic() - start >= 0.4, "presentation ignored the clock"
    assert receive(server) == expected
    idle(server)
    del source, pipeline, buffer
    assert len(kept) == count + 1
    assert kept[0].get_buffer() == kept[1].get_buffer()
    for index, sample in enumerate(kept):
        i = max(0, index - 1)
        assert sample.get_caps().is_equal(caps)
        original = sample.get_buffer()
        assert original.extract_dup(0, original.get_size()) == originals[i]
        assert original.pts == i * Gst.SECOND // 24
        segment = sample.get_segment()
        assert segment.format == Gst.Format.TIME
        assert segment.to_running_time(Gst.Format.TIME, original.pts) == original.pts


def check_incomplete(server):
    for length in (None, 0, 47):
        pipeline = Gst.parse_launch("appsrc name=src format=time ! lumoframes name=out")
        source = pipeline.get_by_name("src")
        source.props.caps = Gst.Caps.from_string(video_caps("bt709"))
        kept = samples(pipeline)
        if length is not None:
            # The padded 6×4 test frame needs all 48 bytes.
            buffer = Gst.Buffer.new_allocate(None, length, None)
            buffer.pts = 0
            assert source.emit("push-buffer", buffer) == Gst.FlowReturn.OK
        assert source.emit("end-of-stream") == Gst.FlowReturn.OK
        finish(pipeline, error=length is not None)
        assert not kept
        idle(server)


def check_renegotiation(server):
    pipeline = Gst.parse_launch("appsrc name=src format=time ! lumoframes name=out")
    source = pipeline.get_by_name("src")
    kept = samples(pipeline)
    expected = bytearray()
    # A padded 6×4 frame and a packed 8×4 frame occupy the same 48 bytes.
    # Sampling the most recent caps asynchronously would confuse them.
    for i, color in enumerate(("bt709", "bt601")):
        width = 6 + 2 * i
        source.props.caps = Gst.Caps.from_string(video_caps(color, width))
        buffer = Gst.Buffer.new_wrapped(bytes([i + 1]) * 48)
        buffer.pts = i * Gst.SECOND // 24
        buffer.duration = Gst.SECOND // 24
        assert source.emit("push-buffer", buffer) == Gst.FlowReturn.OK
        expected += struct.pack("<4sHHBB", b"LWV1", width, 4, 0, i) + bytes([i + 1]) * (width * 6)
    assert source.emit("end-of-stream") == Gst.FlowReturn.OK
    finish(pipeline)
    assert receive(server) == expected
    assert len(kept) == 3
    for sample, width, color in zip(kept, (6, 6, 8), ("bt709", "bt709", "bt601")):
        assert sample.get_caps().is_equal(Gst.Caps.from_string(video_caps(color, width)))


def check_control(server):
    sink = Gst.ElementFactory.make("lumoframes")
    pad = sink.get_static_pad("sink")
    caps = video_caps("bt709")
    for wrong in ("format=NV12", "width=5", "height=3", "width=1922",
                  "height=1082", "interlace-mode=interleaved"):
        key, value = wrong.split("=")
        bad = Gst.Caps.from_string(caps)
        bad.set_value(key, int(value) if value.isnumeric() else value)
        assert not pad.query_accept_caps(bad), wrong
    for color in ("bt2020", "unknown", "0:3:0:0", "2:0:0:0", "2:3:14:1"):
        pipeline = Gst.parse_launch(
            f"videotestsrc num-buffers=2 ! {video_caps(color)} ! lumoframes name=out")
        kept = samples(pipeline)
        finish(pipeline, error=True)
        assert not kept
        idle(server)
    pipeline = Gst.parse_launch(f"videotestsrc num-buffers=6 ! {caps} ! lumoframes name=out")
    kept = samples(pipeline)
    pause(pipeline)
    assert len(kept) == 1
    assert pipeline.seek_simple(Gst.Format.TIME, Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE,
                                Gst.SECOND // 4)
    pause(pipeline)
    assert len(kept) == 2
    idle(server)
    finish(pipeline)
    pictures = receive(server)
    assert pictures and len(pictures) % 46 == 0
    assert all(pictures[i:i+4] == b"LWV1" for i in range(0, len(pictures), 46))
    assert len(kept) == 2 + len(pictures) // 46
    assert kept[0].get_segment().start == kept[0].get_buffer().pts == 0
    assert kept[1].get_buffer() == kept[2].get_buffer()
    for sample in kept[1:]:
        segment = sample.get_segment()
        assert segment.format == Gst.Format.TIME
        assert segment.start == segment.time == Gst.SECOND // 4
        assert sample.get_buffer().pts >= segment.start
    # Withhold reads. A partial record requires EOF and no more attempts
    # until the stream ends. An unbounded write would trip finish's limit.
    large = video_caps("bt709", 1920, 1080)
    pipeline = Gst.parse_launch(f"videotestsrc num-buffers=3 ! {large} ! lumoframes name=out")
    kept = samples(pipeline)
    finish(pipeline)
    assert 0 < len(receive(server)) < 1920 * 1080 * 3 // 2 + 10
    assert len(kept) == 1, "a partial write reported a completed picture"
    idle(server)


def check_audio(server):
    sink = Gst.ElementFactory.make("lumocount")
    assert sink.props.sync and not sink.props.enable_last_sample
    caps = "audio/x-raw,format=S16LE,channels=2,rate=48000,layout=interleaved"
    for wave, nonzero in [("silence", 0), ("sine", 1)]:
        pipeline = Gst.parse_launch(
            f"audiotestsrc wave={wave} samplesperbuffer=256 num-buffers=3 ! {caps} ! autoaudiosink")
        pause(pipeline)
        idle(server)
        finish(pipeline)
        assert receive(server) == struct.pack("<4sQI", b"LWA1", 3 * 256 * 4, nonzero)
        idle(server)


def check_peer(lib, plugin):
    checks = [
        ("video", "videotestsrc", video_caps("bt709"), "lumoframes"),
        ("audio", "audiotestsrc", "audio/x-raw,format=S16LE,channels=2,rate=48000,"
         "layout=interleaved", "lumocount"),
    ]
    if options.timed:
        checks.append(("pcm", *checks[1][1:]))
    for path, src, caps, dst in checks:
        with listener(path) as server:
            modules = [lib / "libgstcoreelements.so", lib / f"libgst{src}.so", plugin]
            command("gst-launch-1.0", "-q", "--gst-plugin-load=" + ",".join(map(str, modules)),
                    src, "num-buffers=1", "!", caps, "!", dst)
            assert receive(server) == b"", "sent data before verifying the peer"
        Path(path).unlink()


Block = namedtuple("Block", "seq flags pts running duration data")


def records(data, magic, eos=True):
    blocks = []
    index = 0
    while index < len(data):
        tag, seq, flags, size, pts, run, duration = struct.unpack_from("<4sIIIQQQ", data, index)
        index += 40
        assert tag == magic and seq > 0 and index + size <= len(data)
        if flags == 4:
            assert eos and seq == blocks[-1].seq and index == len(data)
            assert size == pts == run == duration == 0
            return blocks
        assert flags & ~3 == 0
        if not blocks or seq != blocks[-1].seq:
            assert flags & 2
        payload = data[index:index + size]
        index += size
        if magic == b"LWT1":
            frame, w, h, full, sd = struct.unpack_from("<4sHHBB", payload)
            assert frame == b"LWV1" and size == 10 + w * h * 3 // 2
        else:
            assert 4 <= size <= 48_000 and not size % 4
            assert duration == (size // 4) * 1_000_000 // 48_000
        blocks.append(Block(seq, flags, pts, run, duration, payload))
    assert blocks and not eos
    return blocks


def check_timed(video, audio, pcm):
    # Seek while an earlier stream is open. Flush must terminate that
    # stream without EOS. The new timeline starts at a different PTS.
    pipeline = Gst.parse_launch(
        f"videotestsrc num-buffers=12 ! {video_caps('bt709')} ! lumoframes name=out")
    segments = []

    def event(_, info):
        item = info.get_event()
        if item.type == Gst.EventType.SEGMENT:
            segments.append(item.get_seqnum())
        return Gst.PadProbeReturn.OK

    pad = pipeline.get_by_name("out").get_static_pad("sink")
    pad.add_probe(Gst.PadProbeType.EVENT_DOWNSTREAM, event)
    pipeline.set_state(Gst.State.PLAYING)
    with video.accept()[0] as first:
        first.settimeout(1)
        prior = first.recv(86, socket.MSG_WAITALL)
        pause(pipeline)
        assert pipeline.seek_simple(Gst.Format.TIME, Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE,
                                    Gst.SECOND // 4)
        pause(pipeline)
        while chunk := first.recv(512):
            prior += chunk
    assert records(prior, b"LWT1", eos=False)[0].seq == segments[0]
    idle(video)
    finish(pipeline)
    frames = records(receive(video), b"LWT1")
    assert len(segments) == 2 and segments[0] != segments[1]
    assert all(frame.seq == segments[1] for frame in frames)
    assert frames[0].pts == 250_000 and frames[0].running == 0

    caps = "audio/x-raw,format=S16LE,layout=interleaved,channels=2,rate=48000"
    pipeline = Gst.parse_launch(
        f"audiotestsrc samplesperbuffer=480 num-buffers=80 ! {caps} ! autoaudiosink name=auto")
    pause(pipeline)
    sink = pipeline.get_by_name("auto").iterate_sinks().next()[1]
    assert sink.get_factory().get_name() == "lumocount"
    assert sink.props.sync and sink.props.ts_offset == (-250_000_000 if options.ahead else 0)
    idle(pcm)
    arrivals = []
    with ThreadPoolExecutor(max_workers=1) as pool:
        sound = pool.submit(clocked, pcm, 160_000, pipeline, arrivals)
        finish(pipeline)
        blocks = records(sound.result(), b"LPC1")
    assert [block.running for block in blocks] == list(range(0, 800_000, 10_000))
    assert all(block.pts == block.running for block in blocks)
    assert receive(audio) == struct.pack("<4sQI", b"LWA1", 80 * 480 * 4, 1)
    measured = lead(blocks, arrivals, options.ahead)
    print(f"80 clocked blocks, median lead {measured / 1000:.2f} ms.")
    if options.ahead:
        # One oversize buffer, invalid duration, or repeated timestamp
        # must not release a burst into the receiver.
        for sizes, duration in [([4801 * 4], None), ([1920], 0), ([1920, 1920], None)]:
            pipeline = Gst.parse_launch("appsrc name=src format=time ! lumocount")
            source = pipeline.get_by_name("src")
            source.props.caps = Gst.Caps.from_string(caps)
            for size in sizes:
                buf = Gst.Buffer.new_wrapped(bytes(size))
                buf.pts = 0
                buf.duration = size * Gst.SECOND // 192000 if duration is None else duration
                assert source.emit("push-buffer", buf) == Gst.FlowReturn.OK
            assert source.emit("end-of-stream") == Gst.FlowReturn.OK
            finish(pipeline, error=True)
            if len(sizes) == 2:
                assert len(records(receive(pcm), b"LPC1", eos=False)) == 1
            idle(pcm)
            idle(audio)
        print("Rejected oversized PCM, inconsistent duration and overlapping timestamps.")
        return

    # Split one buffer across the 12,000-pair boundary and do not leak
    # arbitrary bytes in a GAP. The summary still describes all pairs.
    pipeline = Gst.parse_launch("appsrc name=src format=time ! lumocount")
    source = pipeline.get_by_name("src")
    source.props.caps = Gst.Caps.from_string(caps)
    for i, size in enumerate((48008, 8)):
        buf = Gst.Buffer.new_wrapped(bytes([i + 1]) * size)
        buf.pts = i * (12002 * Gst.SECOND // 48000)
        buf.duration = size * Gst.SECOND // 192000
        if i:
            buf.set_flags(Gst.BufferFlags.GAP | Gst.BufferFlags.DISCONT)
        assert source.emit("push-buffer", buf) == Gst.FlowReturn.OK
    assert source.emit("end-of-stream") == Gst.FlowReturn.OK
    pause(pipeline)
    idle(pcm)
    finish(pipeline)
    blocks = records(receive(pcm), b"LPC1")
    assert [block.flags for block in blocks] == [2, 0, 3]
    assert [block.running for block in blocks] == [0, 250000, 250041]
    assert all(block.pts == block.running for block in blocks)
    assert b"".join(block.data for block in blocks) == b"\1" * 48008 + bytes(8)
    assert receive(audio) == struct.pack("<4sQI", b"LWA1", 48016, 1)

    # An unread optional stream must not strand the aggregate report.
    finish(Gst.parse_launch(f"audiotestsrc samplesperbuffer=12000 num-buffers=80 ! "
                            f"{caps} ! lumocount sync=false"))
    assert 0 < len(receive(pcm)) < 80 * 48000
    assert receive(audio) == struct.pack("<4sQI", b"LWA1", 80 * 48000, 1)
    idle(pcm)
    print("Timed headers, flush, segment identity, PCM splitting, GAP, EOS and pressure passed.")


def check_transport(layout, video, audio, pcm):
    pipeline = Gst.parse_launch(layout)
    channels = [(video, 6_230_000, b"LWT1"), (pcm, 650_000, b"LPC1")]

    def watch(pool):
        arrivals = [[], []]
        readers = [pool.submit(clocked, server, limit, pipeline, times, True)
                   for (server, limit, _), times in zip(channels, arrivals)]
        return arrivals, readers

    def advance(arrivals):
        sizes = [len(times) for times in arrivals]
        pipeline.set_state(Gst.State.PLAYING)
        deadline = time.monotonic() + 1.5
        while any(len(times) < size + 6 for size, times in zip(sizes, arrivals)):
            assert time.monotonic() < deadline, "playback failed to advance"
            time.sleep(0.005)

    def interrupted(readers):
        # Each old connection must reach EOF without a clean end marker.
        return [records(future.result(timeout=1), tag, eos=False)
                for future, (_, _, tag) in zip(readers, channels)]

    def restarted(old, new, target_us):
        for before, after, offset in zip(old, new, (0, 21_333)):
            assert before[0].seq != after[0].seq
            assert after[0].running == 0 and after[0].pts == target_us + offset
            for section in (before, after):
                assert all(b.seq == section[0].seq for b in section)
                assert all(a.running < b.running for a, b in zip(section, section[1:]))
        # Decoder clipping can keep one extra whole pair at a seek.
        assert abs(new[1][0].duration - new[1][1].running) <= 22

    with ThreadPoolExecutor(max_workers=2) as pool:
        try:
            arrivals, readers = watch(pool)
            advance(arrivals)
            pause(pipeline)
            time.sleep(0.05)  # Drain anything already written at pause.
            position = pipeline.query_position(Gst.Format.TIME)
            assert position[0] and position[1] > 0
            held = list(map(len, arrivals))
            time.sleep(0.2)
            assert list(map(len, arrivals)) == held
            assert pipeline.query_position(Gst.Format.TIME) == position
            advance(arrivals)
            pause(pipeline)
            assert pipeline.seek_simple(Gst.Format.TIME,
                                        Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE, Gst.SECOND)
            pause(pipeline)
            old = interrupted(readers)
            idle(video)
            idle(pcm)
            idle(audio)
            arrivals, readers = watch(pool)
            advance(arrivals)
            # Seek during active playback to a clipped AAC boundary.
            # At 0.5 s this host keeps 577 pairs for a 576-pair interval.
            assert pipeline.seek_simple(Gst.Format.TIME, Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE,
                                        Gst.SECOND // 2)
            middle = interrupted(readers)
            restarted(old, middle, 1_000_000)
            arrivals, readers = watch(pool)
            advance(arrivals)
            pipeline.set_state(Gst.State.NULL)
            new = interrupted(readers)
            restarted(middle, new, 500_000)
            idle(video)
            idle(pcm)
            idle(audio)
        finally:
            pipeline.set_state(Gst.State.NULL)
    print("MP4 pause held. Resume, paused and active flushing seeks, and stop passed.")


def short_movie(source, cache):
    # Regenerate the lab sample with the pinned local encoder. Compare
    # every tagged record with the independent reference decode digest.
    lock = source.parents[5] / "tools/jellyfin.lock"
    sha, size, url = next(line.split() for line in lock.read_text().splitlines()
                          if "/jellyfin-ffmpeg_" in line)
    archive = cache / url.rsplit("/", 1)[-1]
    assert archive.stat().st_size == int(size)
    with archive.open("rb") as f:
        assert hashlib.file_digest(f, "sha256").hexdigest() == sha
    command("bsdtar", "-xf", archive, "--no-same-owner", "ffmpeg")
    os.environ.pop("FFREPORT", None)
    command("./ffmpeg", "-nostdin", "-v", "error", "-cpuflags", "0", "-filter_threads", "1",
            "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=3",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=3",
            "-vf", "scale=in_color_matrix=bt601:out_color_matrix=bt709:flags=bitexact+accurate_rnd",
            "-pix_fmt", "yuv420p", "-color_range", "tv", "-color_primaries", "bt709",
            "-color_trc", "bt709", "-colorspace", "bt709", "-threads:v", "1", "-c:v", "libx264",
            "-x264-params", "bframes=0:keyint=12:scenecut=0:asm=0", "-qp", "18", "-preset",
            "veryfast", "-af", "volume=0.015625", "-ac", "2", "-c:a", "aac", "-b:a", "96k",
            "-movflags", "+faststart", "-map_metadata", "-1", "clip.mp4")
    assert hashlib.sha256(Path("clip.mp4").read_bytes()).hexdigest() == (
        "95b7b4cb646f74b968d2aba81e36377976f3e90652c3eb2878c227f361b2a4ee")


def check_anamorphic(video):
    # Keep the coded raster and change both H.264 and MP4 aspect metadata.
    # The normal path has no scaler to turn this into square pixels.
    command("./ffmpeg", "-nostdin", "-v", "error", "-i", "clip.mp4", "-map", "0:v:0",
            "-c:v", "copy", "-bsf:v", "h264_metadata=sample_aspect_ratio=3/4",
            "-aspect", "4:3", "anamorphic.mp4")
    pipeline = Gst.parse_launch(
        "filesrc location=anamorphic.mp4 ! qtdemux name=d d.video_0 ! queue ! "
        "h264parse ! avdec_h264 max-threads=2 ! lumoframes name=out")
    kept = samples(pipeline)
    offered = []
    pipeline.get_by_name("d").connect(
        "pad-added", lambda _, pad: offered.append(pad.get_current_caps()))
    result = finish(pipeline, error=True)
    assert len(offered) == 1
    caps = offered[0].get_structure(0)
    assert caps.get_name() == "video/x-h264"
    assert caps.get_fraction("pixel-aspect-ratio") == (True, 3, 4)
    # Rejection may propagate as far upstream as the dynamic demux pad.
    assert result.parse_error_details().get_value("flow-return") in (
        Gst.FlowReturn.NOT_LINKED, Gst.FlowReturn.NOT_NEGOTIATED)
    assert not kept
    idle(video)


def check_cues(blocks):
    assert len(blocks) == 563
    assert all(abs(b.running - i * 1024 * 1e6 / 48000) < 1.1 for i, b in enumerate(blocks))
    pcm = array("h", b"".join(b.data for b in blocks))
    if sys.byteorder != "little":
        pcm.byteswap()
    # audioconvert may add a one-unit dither. Check quiet intervals
    # and both sides of every cue independently of the reference decode.
    assert all(abs(x) <= 1 for x in pcm[1_152_000:])
    for second in range(12):
        start = second * 96000
        active = pcm[start + second % 2:start + 96000:2]
        other = pcm[start + 1 - second % 2:start + 96000:2]
        assert 48 <= max(map(abs, active)) <= 64 and max(map(abs, other)) <= 1
        assert max(map(abs, active[:23760] + active[30240:])) <= 1
        onset = next(i for i, x in enumerate(active) if abs(x) >= 8)
        assert 24000 <= onset < 24144


def check_movie(lib, source, cache, video, audio, pcm=None):
    if options.cues:
        os.environ["LUMO_SOURCES"] = str(cache)
        command("bash", source.parents[1] / "cues.sh", "clip.mp4")
        expected = "01408e97e59228f5b4ca36b2ae43d31822fa2b955e5af171f3e87f583187cdfa"
        seconds = 12
    else:
        short_movie(source, cache)
        expected = "9de32ddeac3e9950e1e88d88e1179be4a23a3c4bdd52be667714cd983d865ecc"
        seconds = 3
    count = seconds * 24
    size = seconds * 192_000
    for name in ("libav", "isomp4", "videoparsersbad", "audioconvert", "audioresample", "volume"):
        assert Gst.Plugin.load_file(str(lib / f"libgst{name}.so"))
    if not options.cues:
        check_anamorphic(video)
    layout = (
        "filesrc location=clip.mp4 ! qtdemux name=d "
        "d.video_0 ! queue ! h264parse ! avdec_h264 max-threads=2 ! lumoframes name=out "
        "d.audio_0 ! queue ! avdec_aac ! audioconvert ! audioresample ! volume ! "
        "audioconvert ! audioresample ! autoaudiosink")
    pipeline = Gst.parse_launch(layout)
    pts = []
    pipeline.get_by_name("out").connect("lumo-sample",
                                       lambda _, sample: pts.append(sample.get_buffer().pts))
    audio.settimeout(seconds + 3)
    with ThreadPoolExecutor(max_workers=3) as pool:
        counts = pool.submit(receive, audio, 16)
        if pcm:
            picture_times, audio_times = [], []
            frames = pool.submit(clocked, video, count * 86450 + 40, pipeline, picture_times)
            sound = pool.submit(clocked, pcm, size + 40_000, pipeline, audio_times)
        else:
            frames = pool.submit(receive, video, count * 86410)
        finish(pipeline, seconds=seconds + 3)
        packets = frames.result()
        if pcm:
            pictures = records(packets, b"LWT1")
            blocks = records(sound.result(), b"LPC1")
            assert len(pictures) == count
            assert all(abs(b.running - i * 1e6 / 24) < 1.1 for i, b in enumerate(pictures))
            total = sum(len(b.data) for b in blocks)
            if options.cues:
                assert total in (size, size + 4)
                check_cues(blocks)
                size = total
            else:
                assert total == size
            assert any(any(b.data) for b in blocks)
            assert blocks[0].pts == 21333 and pictures[0].pts == 0
            for stream in (pictures, blocks):
                assert stream[0].running == 0
                assert all(a.running < b.running for a, b in zip(stream, stream[1:]))
                tolerance = 22 if options.cues and stream is blocks else 2
                assert abs(seconds * 1_000_000 - stream[-1].running - stream[-1].duration) <= tolerance
            video_lead = lead(pictures, picture_times, False)
            audio_lead = lead(blocks, audio_times, options.ahead)
            print(f"MP4 median lead in ms. PCM {audio_lead / 1000:.2f}, "
                  f"video {video_lead / 1000:.2f}.")
            packets = b"".join(p.data for p in pictures)
        assert hashlib.sha256(packets).hexdigest() == expected
        assert counts.result() == struct.pack("<4sQI", b"LWA1", size, 1)
        assert len(pts) == count + 1 and pts[0] == pts[1] and len(set(pts)) == count
    print(f"MP4 matched {count} pictures. Counted {size:,} PCM bytes with nonzero samples.")
    if pcm:
        check_transport(layout, video, audio, pcm)


def native(source, cache):
    global Gst
    # No machine-wide registry, hardware sinks or network plugins.
    for key in list(os.environ):
        if key.startswith("GST_"):
            del os.environ[key]
    os.environ.update(HOME=os.getcwd(), XDG_CACHE_HOME=os.getcwd(),
                      GST_PLUGIN_SYSTEM_PATH_1_0="", GST_PLUGIN_PATH_1_0="",
                      GST_REGISTRY=str(Path.cwd() / "lab.bin"), GST_REGISTRY_FORK="no")
    plugin = Path.cwd() / "libgstlumolab.so"
    check_copy(source)
    build(source, plugin)
    listing = command("gst-inspect-1.0", plugin)
    assert "lumoframes:" in listing and "lumocount:" in listing

    # Testing substitutes only the guest identities and the socket
    # paths in a private copy. No such override exists in the ARM plugin.
    uid = os.getuid()
    text = source.read_text()
    ids = "UI_UID = 26183, WEB_UID = 26184"
    assert text.count(ids) == 1 and text.count('"/wire/') == 3
    assert (b"/wire/pcm" in plugin.read_bytes()) == options.timed
    text = text.replace('"/wire/', '"./')
    lib = Path(command("pkg-config", "--variable=pluginsdir", "gstreamer-1.0").strip())
    Path("host.c").write_text(text.replace(ids, f"UI_UID = {uid + 1}, WEB_UID = {uid}"))
    build("host.c", plugin)
    check_peer(lib, plugin)
    Path("host.c").write_text(text.replace(ids, f"UI_UID = {uid}, WEB_UID = {uid}"))
    build("host.c", plugin)
    import gi
    gi.require_version("Gst", "1.0")
    gi.require_version("GstVideo", "1.0")
    from gi.repository import Gst
    Gst.init(None)
    for name in ("coreelements", "app", "autodetect", "videotestsrc", "audiotestsrc"):
        assert Gst.Plugin.load_file(str(lib / f"libgst{name}.so"))
    assert Gst.Plugin.load_file(str(plugin))
    with listener("video") as video, listener("audio") as audio:
        check_aspect(video)
        if options.timed:
            with listener("pcm") as pcm:
                check_timed(video, audio, pcm)
                if cache:
                    check_movie(lib, source, cache, video, audio, pcm)
            return
        for args in [("bt709", 0, 0, 12), ("bt601", 0, 1, 2),
                     ("1:3:5:1", 1, 0, 2), ("1:4:16:4", 1, 1, 2), ("2:3:0:0", 0, 0, 2)]:
            check_planes(video, *args)
        check_control(video)
        check_incomplete(video)
        check_renegotiation(video)
        check_audio(audio)
        if cache:
            check_movie(lib, source, cache, video, audio)
    print("Clocked I420, sample ownership, caps changes, seek, stalled output and silent PCM passed.")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("tests require Python assertions")
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid() or
            stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("use private foreground scratch")
    source = Path(__file__).resolve().with_name("lumolab.c")
    parser = argparse.ArgumentParser()
    parser.add_argument("--timed", action="store_true")
    parser.add_argument("--ahead", action="store_true")
    movie = parser.add_mutually_exclusive_group()
    movie.add_argument("--mp4", action="store_true")
    movie.add_argument("--cues", action="store_true")
    options = parser.parse_args()
    options.timed |= options.ahead or options.cues
    cache = Path(os.environ.get("LUMO_SOURCES", source.parents[5] / "sources")).resolve()
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=scratch) as folder:
        os.chdir(folder)
        try:
            native(source, cache if options.mp4 or options.cues else None)
        finally:
            os.chdir(scratch)
