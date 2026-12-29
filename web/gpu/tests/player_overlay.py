#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check the offscreen LGP1 player strips with generated pixels.

Use check(exchange) and check_rows(exchange) like patterns.check, with a
fresh samples renderer. For malformed streams, reject(exchange_failure)
and reject_rows(exchange_failure) need a fresh process for each call and
its (exit_code, stdout). Both callbacks accept input bytes.
Run directly under project_step.py with python3 -BI for the software-only
host check. Nothing here launches a guest, a window or a TV visit.
"""
import os
from pathlib import Path
import stat
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory

GPU = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GPU))
from patterns import BLACK, PAGE, POINTS, packet, solid

EMPTY = (0, 0, 0, 0)
WHITE = (255, 255, 255)
ROW = PAGE[2] * 4
UPLOAD, FADE, I420_709, CONTROL, REPEAT_VIDEO, PLAYER_CONTROLS, PLAYER_ROWS = 1, 3, 7, 10, 11, 12, 13


def check(exchange):
    commands = bytearray()
    replies = []

    def send(command, picture=None):
        commands.extend(command)
        replies.append(picture)

    def movie(width, height, y):
        n = width * height
        return packet(I420_709, PAGE, width, height, bytes([y]) * n + b"\x80" * (n // 2))

    # Top rows 0..151, then bottom rows 752..1079. Mark both outer
    # corners, the inside edges and a pair of adjacent transparent/black
    # pixels. BGRA here is premultiplied. The references below are RGB.
    strips = bytearray(ROW * (152 + 328))
    strips[:4] = bytes((32, 64, 128, 255))
    strips[64 * ROW + 96 * 4 + 3] = 255
    strips[151 * ROW + 239 * 4 + 3] = 128
    strips[152 * ROW + 200 * 4:152 * ROW + 201 * 4] = bytes((24, 56, 120, 128))
    strips[-4:] = bytes((128, 64, 32, 255))
    app = {
        (0, 0): (128, 64, 32), (96, 64): BLACK, (239, 151): (127, 127, 127),
        (200, 752): (247, 183, 151), (1919, 1079): (32, 64, 128),
    }

    def notice(pixels):
        # Straight alpha for the trusted TV notice, above the app.
        return {(x, y): tuple(round((128 * a + 127 * b) / 255)
                              for a, b in zip((192, 48, 96), pixels.get((x, y), WHITE)))
                if x < 256 and y < 152 else pixels.get((x, y), WHITE) for x, y in POINTS}

    repeat = packet(REPEAT_VIDEO, EMPTY)
    clear = packet(PLAYER_CONTROLS, EMPTY)
    send(packet(PLAYER_CONTROLS, EMPTY, 152, 328, strips))
    send(movie(320, 180, 235), (WHITE, app))
    send(packet(CONTROL, (0, 0, 256, 152), 0, 0, bytes((96, 48, 192, 128)) * (256 * 152)))
    send(repeat, (WHITE, notice(app)))
    send(clear)
    send(repeat, (WHITE, notice({})))
    send(packet(CONTROL, EMPTY))
    send(repeat, (WHITE, {}))

    # A new single-pass movie must start clean. Replace a bottom-only
    # strip with the largest legal top-only strip while paused.
    send(movie(1280, 720, 16), (BLACK, {}))
    send(packet(PLAYER_CONTROLS, EMPTY, 0, 1, bytes((8, 48, 112, 128)) * PAGE[2]))
    send(repeat, (BLACK, {(1919, 1079): (112, 48, 8)}))
    send(packet(PLAYER_CONTROLS, EMPTY, 540, 0, bytes((16, 80, 32, 128)) * (PAGE[2] * 540)))
    send(repeat, (BLACK, {xy: (32, 80, 16) for xy in POINTS if xy[1] < 540}))
    send(clear)
    send(repeat, (BLACK, {}))

    return _verify(exchange(bytes(commands)), replies)


def check_rows(exchange):
    """Draw each new pair of strips compressed first, then as a raw reference."""
    commands = bytearray()
    replies = []
    n = 320 * 180
    movie = packet(I420_709, PAGE, 320, 180, b"\xeb" * n + b"\x80" * (n // 2))
    repeat = packet(REPEAT_VIDEO, EMPTY)

    def pair(top, rows, changes):
        table, literals, raw = bytearray(), bytearray(), bytearray()
        for left, color, span in rows:
            count = len(span) // 4
            table.extend(struct.pack("<HH4s", left, count, color))
            literals.extend(span)
            raw.extend(color * left + span + color * (PAGE[2] - left - count))
        for op, payload in [(PLAYER_ROWS, table + literals), (PLAYER_CONTROLS, raw)]:
            commands.extend(packet(op, EMPTY, top, len(rows) - top, payload))
            commands.extend(repeat if replies else movie)
            replies.extend([None, (WHITE, changes)])

    # All 540 descriptors precede the literal spans. Check both strips,
    # a transparent row next to a solid one, and a mid-row span.
    clear = bytes(4)
    black = bytes((0, 0, 0, 255))
    shade = bytes((0, 0, 0, 128))
    rows = [(0, clear, b"")] * 540
    rows[0] = (1920, bytes((32, 64, 128, 255)), b"")
    rows[64] = (96, black, bytes((24, 56, 120, 128)))
    rows[151] = (0, shade, b"")
    rows[212] = (200, shade, bytes((7, 3, 2, 255)))
    rows[-1] = (1919, clear, bytes((128, 64, 32, 255)))
    pair(212, rows, {(0, 0): (128, 64, 32), (95, 64): BLACK, (96, 64): (247, 183, 151),
                     (239, 151): (127, 127, 127), (200, 752): (2, 3, 7),
                     (1919, 1079): (32, 64, 128)})

    # Only four bytes smaller than raw. The first span overlaps its
    # source and the second span is already at its final offset.
    pair(1, [(0, shade, bytes((18, 74, 29, 255)) + black * 1915),
             (1, black, clear * 1918 + bytes((15, 35, 77, 128)))],
         {(0, 0): (29, 74, 18), (1919, 1079): (204, 162, 142)})
    # Reuse the texture with no literal data, then remove the top strip.
    pair(1, [(900, shade, b""), (0, bytes((60, 88, 112, 255)), b"")],
         {(0, 0): (127, 127, 127), (1919, 1079): (112, 88, 60)})
    pair(0, [(0, shade, black * 1917)], {(1919, 1079): (127, 127, 127)})
    return _verify(exchange(bytes(commands)), replies, pairs=True)


def _verify(output, replies, pairs=False):
    frames = sum(reply is not None for reply in replies)
    if output[:1] != b"R" or len(output) != 1 + len(replies) + frames * len(POINTS) * 4:
        raise ValueError("missing reply or an unexpected presentation")
    cursor, worst = 1, 0
    previous = None
    for i, picture in enumerate(replies, 1):
        if picture is not None:
            if pairs:
                samples = output[cursor:cursor + len(POINTS) * 4]
                if previous is not None and samples != previous:
                    raise ValueError(f"command {i} differs from its packed equivalent")
                previous = samples if previous is None else None
            background, changes = picture
            for xy in POINTS:
                expected = (*changes.get(xy, background), 255)
                actual = tuple(output[cursor:cursor + 4])
                error = max(abs(a - b) for a, b in zip(actual, expected))
                if error > 3 or actual[3] != 255:
                    raise ValueError(f"command {i} at {xy} expected {expected}, got {actual}")
                worst = max(worst, error)
                cursor += 4
        if output[cursor] != ord("K"):
            raise ValueError(f"command {i} completion missing")
        cursor += 1
    return frames, frames * len(POINTS), worst


def reject(exchange_failure):
    count = 0

    def bad(name, data, expected=b"R"):
        nonlocal count
        code, output = exchange_failure(data)
        if code != 22 or output != expected:
            raise ValueError(f"{name} returned status {code} with {len(output)} reply bytes")
        count += 1

    # A negative strip still leaves one complete row if only the sum
    # is checked. A missing per-strip guard must fail this test.
    for a, b in [(-1, 2), (2, -1)]:
        bad(f"rows {a}, {b}", packet(PLAYER_CONTROLS, EMPTY, a, b, bytes(ROW)))
    for a, b in [(2**31 - 1, 1), (1, 2**31 - 1)]:
        bad(f"rows {a}, {b}", packet(PLAYER_CONTROLS, EMPTY, a, b))
    # Supply the entire oversized body so EOF alone cannot cause rejection.
    bad("541 rows", packet(PLAYER_CONTROLS, EMPTY, 270, 271, bytes(ROW * 541)))
    bad("nonempty area", packet(PLAYER_CONTROLS, (0, 0, 1, 1)))
    bad("short top", packet(PLAYER_CONTROLS, EMPTY, 1, 0, bytes(ROW - 1)))
    bad("short bottom", packet(PLAYER_CONTROLS, EMPTY, 1, 1, bytes(2 * ROW - 1)))
    page = packet(UPLOAD, PAGE, 0, 0, solid(BLACK, PAGE))
    fade = packet(FADE, (0, 0, 1, 1), 0, 0, bytes(4))
    bad("motion", page + fade + packet(PLAYER_CONTROLS, EMPTY), b"RKK")
    return count


def reject_rows(exchange_failure):
    def row(left, count, color=bytes(4)):
        return struct.pack("<HH4s", left, count, color)

    solid_row = row(0, 0)
    cases = {
        "empty": packet(PLAYER_ROWS, EMPTY),
        "negative": packet(PLAYER_ROWS, EMPTY, -1, 2, solid_row),
        "overflow": packet(PLAYER_ROWS, EMPTY, 1, 2**31 - 1),
        "541 rows": packet(PLAYER_ROWS, EMPTY, 270, 271, solid_row * 541),
        "nonempty area": packet(PLAYER_ROWS, (1, 0, 0, 0), 1, 0, solid_row),
        "left past edge": packet(PLAYER_ROWS, EMPTY, 1, 0, row(1921, 0)),
        "span past edge": packet(PLAYER_ROWS, EMPTY, 1, 1, solid_row + row(1919, 2) + bytes(8)),
        "invalid fill": packet(PLAYER_ROWS, EMPTY, 1, 0, row(0, 0, bytes((0, 0, 1, 0)))),
        "equal size": packet(PLAYER_ROWS, EMPTY, 1, 0, row(0, 1918) + bytes(1918 * 4)),
        "larger": packet(PLAYER_ROWS, EMPTY, 1, 0, row(0, 1920) + bytes(ROW)),
        "short table": packet(PLAYER_ROWS, EMPTY, 1, 1, solid_row + solid_row[:-1]),
        "short span": packet(PLAYER_ROWS, EMPTY, 1, 1, row(0, 1) + row(1, 1) + bytes(7)),
    }
    for name, data in cases.items():
        code, output = exchange_failure(data)
        if code != 22 or output != b"R":
            raise ValueError(f"{name} returned status {code} with {len(output)} reply bytes")
    return len(cases)


def host():
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    st = scratch.stat()
    if scratch.parent != Path("/var/tmp") or st.st_uid != os.getuid() or stat.S_IMODE(st.st_mode) != 0o700:
        raise SystemExit("use private foreground scratch")
    vendor = Path("/usr/share/glvnd/egl_vendor.d/50_mesa.json").resolve(strict=True)
    with TemporaryDirectory(dir=scratch) as work:
        env = dict(PATH=os.environ["PATH"], TMPDIR=work, HOME=work, EGL_PLATFORM="surfaceless",
                   __EGL_VENDOR_LIBRARY_FILENAMES=str(vendor), LIBGL_ALWAYS_SOFTWARE="1",
                   GALLIUM_DRIVER="llvmpipe", LP_NUM_THREADS="1", MESA_SHADER_CACHE_DISABLE="true")
        subprocess.run([
            "clang", "-Wall", "-Wextra", "-Werror", "-DLUMO_OFFSCREEN", "-DLUMO_PIXELS",
            "-fsanitize=signed-integer-overflow", "-fsanitize-trap=signed-integer-overflow",
            GPU / "surface.c", GPU / "compositor.c", GPU / "offscreen.c", "-x", "c", "-",
            "-lEGL", "-lGLESv2", "-o", "samples",
        ], cwd=work, env=env, check=True, timeout=30,
            input=b"_Noreturn void lumo_graphics(void);\nint main(void){lumo_graphics();}\n")

        def run(data, success=False):
            p = subprocess.run(["./samples"], cwd=work, env=env, input=data,
                               stdout=subprocess.PIPE, check=success, timeout=15)
            return p.returncode, p.stdout

        frames, points, worst = check(lambda data: run(data, True)[1])
        print(f"Software renderer verified {frames} frames, {points} pixels, max channel error {worst}")
        print(f"Rejected {reject(run)} malformed player streams")
        frames, points, worst = check_rows(lambda data: run(data, True)[1])
        print(f"Packed and raw matched over {frames} frames, {points} pixels, max channel error {worst}")
        print(f"Rejected {reject_rows(run)} malformed packed streams")


if __name__ == "__main__":
    host()
