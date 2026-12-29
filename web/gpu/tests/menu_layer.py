#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Straight-alpha menu tests for the offscreen LGP1 samples renderer.

check(exchange) takes a bytes -> bytes callback like patterns.check.
reject(exchange_failure) needs a fresh process per call returning (status, stdout).
Run directly under project_step.py with python3 -BI for the software host test.
"""
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

GPU = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GPU))
from patterns import BLACK, PAGE, POINTS, packet, solid

WIDTH, HEIGHT = PAGE[2:]
EMPTY = (0, 0, 0, 0)
UPLOAD, SCROLL, FADE, MENU_UPLOAD, MENU_MOVE = 1, 2, 3, 14, 15


def check(exchange):
    commands = bytearray()
    expected = [("ready", b"R")]
    frames = 0

    def panel(w, h, seed, moves):
        nonlocal frames
        # Distinguish the four corners, adjacent texels, R/B swaps and
        # premultiplication. Even a zero-alpha texel retains its own RGB.
        def rgba(x, y):
            return ((201 + x + seed) % 256, (77 + y + seed) % 256,
                    (9 + 3 * x + 7 * y) % 256, (0, 128, 255, 1, 239)[(x + y + seed) % 5])

        pixels = bytearray()
        for y in range(h):
            for x in range(w):
                r, g, b, a = rgba(x, y)
                pixels.extend((b, g, r, a))
        commands.extend(packet(MENU_UPLOAD, (0, 0, w, h), data=pixels))
        expected.append((f"upload {w}x{h}", b"K"))
        for dx, dy in moves:
            frames += 1
            commands.extend(packet(MENU_MOVE, EMPTY, dx, dy))
            for px, py in POINTS:
                x, y = px - dx, py - dy
                color = bytes(rgba(x, y)) if 0 <= x < w and 0 <= y < h else bytes(4)
                expected.append((f"move {frames} at ({dx}, {dy}), sample ({px}, {py})", color))
            expected.append((f"move {frames} completion", b"K"))

    # Sample both sides of a one-pixel shift and repeat at rest. Leave a
    # single visible column or row at each edge, then one corner pixel.
    w, h = 145, 89
    panel(w, h, 0, [(95, 64), (96, 64), (96, 64), (95, 63),
                    (1 - w, 0), (WIDTH - 1, HEIGHT - h), (0, 1 - h),
                    (WIDTH - w, HEIGHT - 1), (1 - w, 1 - h), (WIDTH - 1, HEIGHT - 1)])
    # Replace in place, shrink to a single texel, then exercise both size limits.
    panel(w, h, 23, [(95, 64)])
    panel(1, 1, 2, [(96, 64), (960, 540)])
    panel(WIDTH, 1, 1, [(0, 64)])
    panel(1, HEIGHT, 2, [(96, 0)])
    actual = exchange(bytes(commands))
    cursor = 0
    for name, want in expected:
        got = actual[cursor:cursor + len(want)]
        if want != got:
            raise ValueError(f"{name} expected {want.hex()}, got {got.hex()}")
        cursor += len(want)
    if cursor != len(actual):
        raise ValueError("extra menu reply")
    return frames, frames * len(POINTS), 0


def reject(exchange_failure):
    count = 0

    def bad(name, data, expected=b"R"):
        nonlocal count
        code, output = exchange_failure(data)
        if code != 22 or output != expected:
            raise ValueError(f"{name} returned status {code} with {len(output)} reply bytes")
        count += 1

    one = (0, 0, 1, 1)
    for area in [(1, 0, 1, 1), (0, 1, 1, 1), (0, 0, 0, 1), (0, 0, 1, 0),
                 (0, 0, -1, 1), (0, 0, 1, -1), (0, 0, WIDTH + 1, 1), (0, 0, 1, HEIGHT + 1)]:
        bad(f"upload {area}", packet(MENU_UPLOAD, area, data=bytes(max(0, area[2] * area[3] * 4))))
    for a, b in [(1, 0), (0, -1)]:
        bad("upload arguments", packet(MENU_UPLOAD, one, a, b, bytes(4)))
    menu = packet(MENU_UPLOAD, (0, 0, 2, 3), data=bytes(24))
    move = packet(MENU_MOVE, EMPTY)
    bad("short upload", menu[:-1])
    bad("no upload", move)
    for area in [one, (1, 0, 0, 0), (0, 1, 0, 0)]:
        bad("move area", menu + packet(MENU_MOVE, area), b"RK")
    for x, y in [(-2, 0), (0, -3), (WIDTH, 0), (0, HEIGHT),
                 (-2**31, 0), (0, -2**31), (2**31 - 1, 0), (0, 2**31 - 1)]:
        bad(f"offscreen {x}, {y}", menu + packet(MENU_MOVE, EMPTY, x, y), b"RK")

    # Reach actual motion with a valid page and a pre-existing menu.
    page = packet(UPLOAD, PAGE, data=solid(BLACK, PAGE))
    for op, dx in [(SCROLL, 1), (FADE, 0)]:
        start = page + menu + packet(op, one, dx, 0, solid(BLACK, one))
        bad(f"upload during {op}", start + menu, b"RKKK")
        bad(f"move during {op}", start + move, b"RKKK")
    return count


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

        frames, points, _ = check(lambda data: run(data, True)[1])
        print(f"Verified {frames} menu draws and {points} exact RGBA samples")
        print(f"Rejected {reject(run)} malformed menu streams")
        env["MESA_EXTENSION_OVERRIDE"] = "-GL_EXT_texture_format_BGRA8888"
        check(lambda data: run(data, True)[1])
        print("RGBA texture fallback matched")


if __name__ == "__main__":
    host()
