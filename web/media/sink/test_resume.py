#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Host-only video resume test. Inspect the sink's real waits with GstTestClock."""
import os
from pathlib import Path
import signal
import stat
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import test as fixture

LEAD_MS = 24


def pts(frame):
    return frame * Gst.SECOND // 24


def interrupt(mode, tail):
    caps = fixture.VIDEO.replace("20/1", "24/1")
    player = Gst.parse_launch(
        f'appsrc name=v stream-type=seekable format=time caps="{caps}" ! lumoframes')
    src = fixture.source(player, "v")
    src.connect("seek-data", lambda _src, _offset: True)
    clock = GstCheck.TestClock.new()
    player.use_clock(clock)
    lead = LEAD_MS * Gst.MSECOND
    boundary = pts(51) - lead

    def push(i):
        fixture.push(src, bytes([i]) * 48, pts(i), pts(i + 1) - pts(i))

    def pending(deadline, release=False):
        fixture.wait(clock.peek_id_count)
        actual = clock.get_next_entry_time()
        assert actual == deadline, (mode, actual, deadline)
        if release:
            assert clock.crank()

    with fixture.listener("video") as peer, fixture.capture(player, peer) as (records,):
        player.set_state(Gst.State.PAUSED)
        for i in range(49, 53):
            push(i)
        fixture.state(player, Gst.State.PAUSED)
        fixture.state(player, Gst.State.PLAYING)
        pending(pts(49) - lead, release=True)
        pending(pts(50) - lead)
        clock.set_time(boundary - 50 * Gst.MSECOND)
        fixture.state(player, Gst.State.PAUSED)
        fixture.state(player, Gst.State.PLAYING)
        pending(pts(50) - lead)

        # Model the one permitted PCM advance. Both buffers are due.
        # A missing render wait would jump directly to picture 52.
        clock.set_time(boundary)
        assert clock.crank()
        pending(boundary, release=True)
        pending(boundary + Gst.USECOND)
        if mode in ("resume", "paused-seek"):
            fixture.state(player, Gst.State.PAUSED)
            assert not clock.peek_id_count()
        if mode in ("advance", "resume"):
            if mode == "advance":
                assert clock.crank()
            else:
                fixture.state(player, Gst.State.PLAYING)
            pending(pts(52) - lead)
            assert clock.get_time() == boundary + (Gst.USECOND if mode == "advance" else 0)
        elif mode in ("seek", "paused-seek"):
            flags = Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE
            assert player.seek_simple(Gst.Format.TIME, flags, pts(96))
            push(96)
            if mode == "seek":
                pending(boundary, release=True)
            fixture.wait(lambda: len(fixture.payloads(records)) >= 3)
        # In the stop case capture closes the pipeline during the wait.
    assert not clock.peek_id_count()
    events = [r.data[10] if r.size else r.op for r in records]
    assert events == [fixture.SEGMENT, fixture.PAUSED, 49, fixture.PLAYING, fixture.PAUSED,
                      fixture.PLAYING, 50, *tail, fixture.STOP], (mode, events)
    for r in fixture.payloads(records):
        i = r.data[10]
        assert r.data[:4] == b"LWV1" and r.data[10:] == bytes([i]) * 48
        assert r.pts == pts(i) // Gst.USECOND and r.duration == (pts(i + 1) - pts(i)) // Gst.USECOND
        assert r.running == (0 if i == 96 else r.pts)
        assert (r.segment != records[0].segment) == (i == 96)


def native():
    global Gst, GstCheck
    for key in list(os.environ):
        if key.startswith("GST_") or key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"):
            del os.environ[key]
    os.environ.update(HOME=os.getcwd(), XDG_CACHE_HOME=os.getcwd(), G_DEBUG="fatal-warnings",
                      GST_PLUGIN_SYSTEM_PATH_1_0="", GST_PLUGIN_PATH_1_0="", GST_REGISTRY_FORK="no",
                      GST_REGISTRY=str(Path.cwd() / "local.bin"))
    for name in ("lumomedia.c", "clock.h", "pixels.h"):
        Path(name).write_bytes((HERE / name).read_bytes())
    wire = (HERE / "wire.h").read_text()
    ids = "UI_UID = 26183, WEB_UID = 26184"
    uid = os.getuid()
    assert wire.count(ids) == 1 and wire.count('"/wire/') == 2
    Path("wire.h").write_text(wire.replace('"/wire/', '"./').replace(
        ids, f"UI_UID = {uid}, WEB_UID = {uid}"))
    plugin = Path.cwd() / "libgstlumomedia.so"
    flags = fixture.command("pkg-config", "--cflags", "--libs", "gstreamer-video-1.0",
                            "gstreamer-audio-1.0", "gstreamer-base-1.0", "gstreamer-1.0").split()
    fixture.command("clang", "-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror",
                    "-DLUMO_MEDIA_CLOCK", f"-DLUMO_VIDEO_LEAD_MS={LEAD_MS}", "-fPIC", "-shared",
                    "-Wl,--no-undefined", "lumomedia.c", "-o", plugin, *flags)
    import gi
    gi.require_version("Gst", "1.0")
    gi.require_version("GstCheck", "1.0")
    from gi.repository import Gst, GstCheck
    Gst.init(None)
    fixture.Gst = Gst
    lib = Path(fixture.command("pkg-config", "--variable=pluginsdir", "gstreamer-1.0").strip())
    assert Gst.Plugin.load_file(str(lib / "libgstapp.so"))
    assert Gst.Plugin.load_file(str(plugin))
    signal.alarm(12)  # Bound even a native deadlock during state change.
    pause, play = fixture.PAUSED, fixture.PLAYING
    interrupt("advance", [51, pause])
    interrupt("resume", [pause, play, 51, pause])
    interrupt("seek", [fixture.FLUSH, fixture.SEGMENT, play, 96, pause])
    interrupt("paused-seek", [pause, fixture.FLUSH, fixture.SEGMENT, pause, 96])
    interrupt("stop", [pause])
    signal.alarm(0)
    print("Checked the video resume wait, repeated pause, both flushing seeks and stop.")


if __name__ == "__main__":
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
