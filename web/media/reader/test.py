#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise the private nonblocking receiver in a foreground project step."""
from array import array
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import argparse
import hashlib
import os
from pathlib import Path
import select
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
HEADER = struct.Struct("<4s7I3Q")
DATA, SEGMENT, PLAYING, PAUSED, FLUSH, EOS, STOP = range(7)
GAP, DISCONT = 0x100, 0x200
P, V = b"LPC2", b"LWT2"
BLACK = b"LWV1" + struct.pack("<HHBB", 2, 2, 0, 1) + bytes([16, 16, 16, 16, 128, 128])


def record(channel, op, data=b"", *, length=None, group=0xFEDCBA98, pipeline=1, track=None,
           segment=None, seq=17, pts=0, running=0, duration=0):
    if track is None:
        track = 2 if channel == P else 3
    if segment is None:
        segment = 4 if channel == P else 5
    return HEADER.pack(channel, group, pipeline, track, segment, seq, op,
                       len(data) if length is None else length, pts, running, duration) + data


def build():
    source = (HERE / "receiver.h").read_text()
    ids = "MR_UI = 26183, MR_WEB = 26184"
    assert source.count(ids) == 1 and source.count('"/wire/') == 2
    uid = os.getuid()
    local = source.replace('"/wire/', '"./').replace(ids, f"MR_UI = {uid}, MR_WEB = {uid}")
    Path("test.c").write_bytes((HERE / "test.c").read_bytes())
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "glib-2.0"],
                                    text=True, timeout=5).split()
    wrong = local.replace(f"MR_UI = {uid},", f"MR_UI = {uid + 1},")
    for name, text, extra in (("fixed", source, []), ("wrong", wrong, []), ("test", local, []),
                              ("one", local, ["-DLUMO_ONE_WEB_NAMESPACE"])):
        Path("receiver.h").write_text(text)
        subprocess.run(["clang", "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror",
                        "-Wno-unused-parameter", *extra, "test.c", "-o", name, *flags],
                       check=True, timeout=10)


def evidence(records):
    return [r[:56] + hashlib.sha256(r[56:]).hexdigest().encode() for r in records]


def peer(path):
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(2)
    sock.connect(path)
    return sock


@contextmanager
def receiver(*expected, error=False, mode="normal", program="test", defer=False):
    """Run one visit. Assert exact forwarding per endpoint, including headers."""
    target = 0 if error else len(expected)
    with subprocess.Popen(["./" + program, mode, str(target)], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as process:
        try:
            assert select.select([process.stdout], [], [], 2)[0]
            assert process.stdout.read(1) == b"R", mode
            for path in ("video", "pcm"):
                st = os.stat(path)
                assert stat.S_ISSOCK(st.st_mode) and stat.S_IMODE(st.st_mode) == 0o666

            def begin():
                process.stdin.write(b"G")
                process.stdin.flush()

            def forwarded():
                assert select.select([process.stdout], [], [], 2)[0]

            if not defer:
                begin()
            yield SimpleNamespace(begin=begin, forwarded=forwarded)
            seen, _ = process.communicate(timeout=3)
            assert process.returncode == (11 if error else 0), (process.returncode, mode, seen[:56])
            assert len(seen) == 120 * len(expected), (len(seen), mode, seen[:56])
            packets = [seen[i:i + 120] for i in range(0, len(seen), 120)]
            for channel in (V, P):
                assert [r for r in packets if r[:4] == channel] == evidence(
                    [r for r in expected if r[:4] == channel])
            assert not os.path.lexists("video") and not os.path.lexists("pcm")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=2)


def send(*packets, channel=P, error=False, **options):
    with receiver(*options.pop("expected", () if error else packets), error=error,
                  defer=True, **options) as visit:
        with peer("pcm" if channel == P else "video") as sock:
            sock.sendall(b"".join(packets))
        visit.begin()


def controls():
    pcm = (record(P, SEGMENT), record(P, PAUSED), record(P, PLAYING),
           record(P, DISCONT, bytes(range(192)), duration=1000),
           record(P, PAUSED), record(P, PLAYING),
           record(P, GAP, bytes(19200), pts=1000, running=1000, duration=100000),
           record(P, EOS), record(P, FLUSH), record(P, SEGMENT, segment=7, pts=18_000_000_000),
           record(P, PLAYING, segment=7),
           record(P, DISCONT, b"abcd", segment=7, pts=18_000_000_000, duration=20),
           record(P, EOS, segment=7))
    video = (record(V, SEGMENT), record(V, PAUSED),
             record(V, DISCONT | GAP, BLACK, duration=41666), record(V, PLAYING),
             record(V, DATA, BLACK, pts=41666, running=41666, duration=41667),
             record(V, FLUSH), record(V, SEGMENT, segment=8, pts=18_000_000_000),
             record(V, PAUSED, segment=8),
             record(V, DISCONT, BLACK, pts=18_000_000_000, segment=8),
             record(V, PLAYING, segment=8), record(V, STOP, segment=8))
    with receiver(*pcm, *video):
        with peer("pcm") as a, peer("video") as v:
            # Idle longer than the partial record deadline before and after PAUSED.
            time.sleep(0.55)
            for i in range(3):
                v.sendall(video[i])
                a.sendall(pcm[i])
            time.sleep(0.55)
            for packet in (*video[3:], *pcm[3:]):
                sock = v if packet[:4] == V else a
                for offset in range(0, len(packet), 43):
                    sock.sendall(packet[offset:offset + 43])
    print("Paired preroll, pause, seek, five-hour PTS, replay after EOS and idle passed.")


def malformed():
    segment, playing, paused = [record(P, op) for op in (SEGMENT, PLAYING, PAUSED)]
    begin = (segment, playing)
    start = record(P, DISCONT, bytes(1920), duration=10_000)
    good = (*begin, start)
    for field in ("group", "pipeline", "track", "segment", "seq"):
        send(record(P, SEGMENT, **{field: 0}), error=True)
        send(*begin, record(P, PAUSED, **{field: 99}), expected=begin, error=True)
    for bad in (record(V, SEGMENT), playing, paused, record(P, STOP), record(P, SEGMENT, b"x"),
                record(P, SEGMENT, duration=1), record(P, SEGMENT, pts=2**64 - 1)):
        send(bad, error=True)
    for bad in (segment, playing, record(P, SEGMENT, segment=10), record(P, 7),
                record(P, STOP, running=1), record(P, PAUSED, b"ABCD", duration=20),
                record(P, DATA), record(P, DATA, b"ABCD", duration=20),
                record(P, DISCONT, length=3), record(P, DISCONT, length=19204),
                record(P, DISCONT, length=2**32 - 1), record(P, DISCONT | 0x400, b"ABCD", duration=20),
                record(P, DISCONT, b"ABCD", duration=21), record(P, DISCONT | GAP, b"ABCD", duration=20),
                record(P, DISCONT, b"ABCD", duration=20, running=(2**64 - 1) // 1000)):
        send(*begin, bad, expected=begin, error=True)
    for prefix, bad in (((segment,), start), ((segment, paused), start),
                        ((segment, paused), paused), (good, start),
                        ((*good, record(P, EOS)), start), ((*good, record(P, STOP)), playing),
                        ((*good, record(P, FLUSH)), start), ((*good, record(P, FLUSH)), segment)):
        send(*prefix, bad, expected=prefix, error=True)
    # One additional sample at a seek boundary is a measured AAC decoder behavior.
    clipped = (record(P, SEGMENT, pts=500_000), playing,
               record(P, DISCONT, bytes(1920), pts=500_000, duration=10_000))
    boundary = record(P, DATA, bytes(4), pts=509_979, running=9979, duration=20)
    send(*clipped, boundary, record(P, STOP))
    send(*clipped, boundary, record(P, DATA, bytes(4), pts=509_980, running=9980, duration=20),
         expected=(*clipped, boundary), error=True)
    send(*good, record(P, DATA, bytes(4), pts=9000, running=10000, duration=20),
         expected=good, error=True)
    send(*good, record(P, DATA, bytes(4), pts=9950, running=9950, duration=20),
         expected=good, error=True)
    # Unknown close, incomplete record and a failed synchronous forward all abort.
    for prefix, last in (((), b""), ((), segment[:55]), ((segment,), b""), (begin, start[:-1]),
                         ((*good, record(P, EOS)), b"!")):
        send(*prefix, last, expected=prefix, error=True)
    send(*good, expected=(segment,), mode="reject", error=True)

    offer = record(V, DISCONT, BLACK)
    held = (record(V, SEGMENT), record(V, PAUSED))
    for bad in (record(V, DISCONT, length=10), record(V, DISCONT, length=17),
                record(V, DISCONT, length=3110416), record(V, DISCONT | GAP, BLACK[:-1] + b"x"),
                record(V, DISCONT, BLACK + bytes(6)), record(V, DATA, BLACK)):
        send(*held, bad, channel=V, expected=held, error=True)
    for at, value in ((0, 0), (4, 0), (4, 1), (5, 255), (6, 1), (7, 255), (8, 2), (9, 2)):
        damaged = bytearray(BLACK)
        damaged[at] = value
        send(*held, record(V, DISCONT, damaged), channel=V, expected=held, error=True)
    send(*held, offer, offer, channel=V, expected=(*held, offer), error=True)
    print("Rejected invalid controls, geometry, clocks, flags, discontinuities and partial records.")


def ownership():
    result = subprocess.run(["./wrong", "normal", "0"], input=b"G", timeout=2)
    assert result.returncode == 12
    for program in ("test", "one"):
        # Setup failure releases only the path the receiver actually bound.
        Path("pcm").write_bytes(b"unrelated")
        try:
            result = subprocess.run(["./" + program, "normal", "0"], timeout=2)
            assert result.returncode == 12
            assert Path("pcm").read_bytes() == b"unrelated" and not os.path.lexists("video")
        finally:
            Path("pcm").unlink()
    first = (record(P, SEGMENT), record(P, PAUSED), record(P, STOP))
    second = tuple(record(P, op, track=20, segment=21) for op in (SEGMENT, PLAYING, EOS))
    send(*first, error=True, mode="baduid")
    send(*first, error=True, mode="zero")
    send(*first, mode="zero", program="one")
    send(*first, mode="normal", program="one")
    other = b"".join(record(V, op) for op in (SEGMENT, PAUSED, STOP))
    for mode, program in (("normal", "test"), ("switch", "one")):
        with receiver(*first[:1], mode=mode, program=program, error=True) as visit:
            with peer("pcm") as a:
                a.sendall(first[0])
                visit.forwarded()
                if mode == "normal":
                    # Real peer credentials, same uid, different child process.
                    child = """import socket, sys
data = sys.stdin.buffer.read()
with socket.socket(socket.AF_UNIX) as s:
    s.connect("video")
    try:
        s.sendall(data)
    except (BrokenPipeError, ConnectionResetError):
        pass
"""
                    subprocess.run([sys.executable, "-BI", "-c", child], input=other,
                                   check=True, timeout=2)
                else:
                    with peer("video") as v:
                        try:
                            v.sendall(other)
                        except (BrokenPipeError, ConnectionResetError):
                            pass
                assert a.recv(1) == b""
    for bad in ({"group": 7}, {"pipeline": 2}, {"track": 2}, {"segment": 4}):
        with receiver(first[0], error=True) as visit:
            with peer("pcm") as a:
                a.sendall(first[0])
                visit.forwarded()
                with peer("video") as v:
                    v.sendall(record(V, SEGMENT, **bad))
                    assert a.recv(1) == b""
    # Descriptors on a bytes-only stream must never reach the viewer.
    with receiver(error=True, defer=True) as visit:
        with peer("pcm") as a, open("test.c", "rb") as marker:
            rights = (socket.SOL_SOCKET, socket.SCM_RIGHTS, array("i", [marker.fileno()]))
            a.sendmsg([first[0]], [rights])
        visit.begin()
    with receiver(*first, *second, defer=True) as visit:
        # Request the next track before dispatching the previous HUP.
        for records in (first, second):
            with peer("pcm") as a:
                a.sendall(b"".join(records))
        visit.begin()
    for invalid in (first, (record(P, SEGMENT, track=20, segment=4),)):
        with receiver(*first, error=True, defer=True) as visit:
            for records in (first, invalid):
                with peer("pcm") as a:
                    a.sendall(b"".join(records))
            visit.begin()
    with receiver(first[0], error=True) as visit:
        with peer("pcm") as a:
            a.sendall(first[0])
            visit.forwarded()
            peer("pcm").close()
            assert a.recv(1) == b""
    print("Credentials, namespace exception, peer pairing, replacement and exclusive ownership passed.")


def timing():
    initial = (record(P, SEGMENT), record(P, PLAYING))
    data = record(P, DISCONT, bytes(1920), duration=10_000)
    for accepted, partial in (((), initial[0][:54]), (initial, data[:-2])):
        with receiver(*accepted, error=True) as visit:
            with peer("pcm") as a:
                start = time.monotonic()
                a.sendall(b"".join(accepted) + partial)
                if accepted:
                    visit.forwarded()
                # A second trickle must not renew the original deadline.
                time.sleep(0.32)
                a.sendall(b"\0")
                assert a.recv(1) == b""
                elapsed = time.monotonic() - start
                assert 0.42 <= elapsed <= 0.75, elapsed
    # Multiple valid dispatches while HUP is already pending.
    packets = [record(P, SEGMENT)] + [record(P, op) for _ in range(20) for op in (PLAYING, PAUSED)]
    send(*packets, record(P, STOP))
    # Largest legal picture, sent in pieces across many socket wakes.
    frame = b"LWV1" + struct.pack("<HHBB", 1920, 1080, 1, 0) + b"x" * (1920 * 1080 * 3 // 2)
    records = (record(V, SEGMENT), record(V, PAUSED), record(V, DISCONT, frame), record(V, STOP))
    with receiver(*records):
        with peer("video") as v:
            for packet in records:
                for i in range(0, len(packet), 4096):
                    v.sendall(packet[i:i + 4096])
    print("Partial header and body deadlines, HUP across dispatches and a full HD frame passed.")


def mp4():
    # Optional end-to-end transport. Only the same two UID and path
    # substitutions as the private sink's standalone native checks.
    for key in list(os.environ):
        if key.startswith("GST_"):
            del os.environ[key]
    os.environ.update(HOME=os.getcwd(), XDG_CACHE_HOME=os.getcwd(),
                      GST_PLUGIN_SYSTEM_PATH_1_0="", GST_PLUGIN_PATH_1_0="",
                      GST_REGISTRY=str(Path.cwd() / "local.bin"), GST_REGISTRY_FORK="no")
    sink = HERE.parent / "sink"
    for name in ("lumomedia.c", "pixels.h"):
        Path(name).write_bytes((sink / name).read_bytes())
    wire = (sink / "wire.h").read_text()
    ids = "UI_UID = 26183, WEB_UID = 26184"
    uid = os.getuid()
    assert wire.count(ids) == 1 and wire.count('"/wire/') == 2
    Path("wire.h").write_text(wire.replace('"/wire/', '"./').replace(
        ids, f"UI_UID = {uid}, WEB_UID = {uid}"))
    plugin = Path.cwd() / "libgstlumomedia.so"
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "gstreamer-video-1.0",
                                     "gstreamer-base-1.0", "gstreamer-1.0"], text=True).split()
    subprocess.run(["clang", "-std=gnu11", "-O2", "-fPIC", "-shared", "-Wl,--no-undefined",
                    "lumomedia.c", "-o", plugin, *flags], timeout=10, check=True)
    subprocess.run(["bash", HERE.parents[1] / "gpu/tests/gst/cues.sh", Path.cwd() / "clip.mp4"],
                   check=True, timeout=20, stdout=subprocess.DEVNULL)
    import gi
    gi.require_version("Gst", "1.0")
    from gi.repository import Gst
    Gst.init(None)
    lib = Path(subprocess.check_output(
        ["pkg-config", "--variable=pluginsdir", "gstreamer-1.0"], text=True).strip())
    for name in ("coreelements", "autodetect", "libav", "isomp4", "videoparsersbad",
                 "audioconvert", "audioresample"):
        assert Gst.Plugin.load_file(str(lib / f"libgst{name}.so"))
    assert Gst.Plugin.load_file(str(plugin))
    Gst.ElementFactory.find("lumoframes").set_rank(512)
    pipeline = Gst.parse_launch(
        "filesrc location=clip.mp4 ! qtdemux name=d "
        "d.video_0 ! queue ! h264parse ! avdec_h264 max-threads=2 ! autovideosink "
        "d.audio_0 ! queue ! avdec_aac ! audioconvert ! audioresample ! autoaudiosink")

    def state(target):
        pipeline.set_state(target)
        assert pipeline.get_state(2 * Gst.SECOND)[1] == target

    def seek(pts):
        flags = Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE
        assert pipeline.seek_simple(Gst.Format.TIME, flags, pts)

    with subprocess.Popen(["./test", "normal", "1"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as process, ThreadPoolExecutor(1) as pool:
        try:
            assert select.select([process.stdout], [], [], 2)[0]
            assert process.stdout.read(1) == b"R"
            evidence_stream = pool.submit(process.communicate, input=b"G", timeout=10)
            state(Gst.State.PAUSED)
            seek(2 * Gst.SECOND)
            state(Gst.State.PAUSED)
            state(Gst.State.PLAYING)
            time.sleep(0.16)
            state(Gst.State.PAUSED)
            state(Gst.State.PLAYING)
            for pts in (11_517_000_000, 11_917_000_000):
                seek(pts)
                msg = pipeline.get_bus().timed_pop_filtered(
                    3 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
                assert msg is not None and msg.type == Gst.MessageType.EOS
            pipeline.set_state(Gst.State.NULL)
            seen, _ = evidence_stream.result()
            assert process.returncode == 0 and len(seen) % 120 == 0
        finally:
            pipeline.set_state(Gst.State.NULL)
            if process.poll() is None:
                process.kill()
    records = [HEADER.unpack_from(seen, i) for i in range(0, len(seen), 120)]
    assert len({r[1:3] for r in records}) == 1 and len({r[3] for r in records}) == 2
    for channel in (P, V):
        stream = [r for r in records if r[0] == channel]
        events = [r[6] for r in stream if not r[7]]
        assert events.count(SEGMENT) == 4 and events.count(FLUSH) == 3
        assert events.count(PAUSED) >= 3 and events.count(EOS) == 2
        assert len({r[4] for r in stream}) == 4
        last = [r for r in stream if r[7]][-1]
        assert abs(last[9] + last[10] - 83_000) <= 22
    print("GStreamer H.264/AAC through both real sinks and the GLib receiver passed.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mp4", action="store_true")
    options = parser.parse_args()
    build()
    controls()
    timing()
    ownership()
    malformed()
    if options.mp4:
        mp4()


if __name__ == "__main__":
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (not __debug__ or scratch.parent != Path("/var/tmp") or
            scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("use a private foreground project step and Python assertions")
    os.umask(0o077)
    os.environ["G_DEBUG"] = "fatal-warnings"
    with tempfile.TemporaryDirectory(dir=scratch) as folder:
        os.chdir(folder)
        try:
            main()
        finally:
            os.chdir(scratch)
