# SPDX-License-Identifier: GPL-2.0-or-later
"""Generated inputs for the offscreen ARM renderer. No accounts or TV control."""
import struct

PAGE = (0, 0, 1920, 1080)
BOX = (96, 64, 1664, 688)
POINTS = ((0, 0), (1919, 1079), (95, 64), (96, 64), (239, 151), (751, 355),
          (905, 355), (1161, 355), (1759, 751), (1760, 751), (200, 752), (960, 540))
BLACK = (0, 0, 0)
BLUE = (28, 52, 204)
GREEN = (10, 214, 46)
RED = (220, 48, 66)


def packet(op, area=PAGE, a=0, b=0, data=b""):
    return struct.pack("<4sI6i", b"LGP1", op, *area, a, b) + data


def solid(rgb, area=BOX):
    return bytes((*rgb[::-1], 255)) * (area[2] * area[3])


def inside(x, y):
    return 96 <= x < 1760 and 64 <= y < 752


def check(exchange):
    commands = []
    expected = bytearray()

    def send(op, *args, picture=None):
        commands.append(packet(op, *args))
        if picture:
            for x, y in POINTS:
                expected.extend((*picture(x, y), 255))
        expected.extend(b"K")

    def draw(progress, rgb):
        send(4, PAGE, progress, picture=lambda x, y: rgb(x, y) if inside(x, y) else BLUE)

    send(1, PAGE, 0, 0, solid(BLUE, PAGE))
    send(2, BOX, 1664, 0, solid(GREEN))
    draw(0, lambda x, y: BLUE)
    draw(32768, lambda x, y: GREEN if x >= 928 else BLUE)
    draw(65536, lambda x, y: GREEN)
    send(5)
    send(2, BOX, 0, -688, solid(RED))
    draw(32768, lambda x, y: RED if y < 408 else GREEN)
    draw(65536, lambda x, y: RED)
    send(5)
    send(3, BOX, 0, 0, solid(BLUE))
    draw(32768, lambda x, y: tuple((a + b) // 2 for a, b in zip(RED, BLUE)))
    send(5)
    draw(65536, lambda x, y: BLUE)

    # Color bars, studio/full range and two luma matrices. Use a deliberately
    # different chroma value on each side to catch swapped or missing planes.
    for op, yuv1, yuv2 in [(6, (81, 90, 240), (145, 54, 34)),
                           (7, (63, 102, 240), (173, 42, 26)),
                           (8, (76, 85, 255), (150, 44, 21)),
                           (9, (54, 99, 255), (182, 30, 12))]:
        data = b"".join((bytes([a]) * (w // 2) + bytes([b]) * (w // 2)) * h
                        for a, b, (w, h) in zip(yuv1, yuv2, [(320, 180), (160, 90), (160, 90)]))
        send(op, BOX, 320, 180, data,
             picture=lambda x, y: BLACK if not inside(x, y)
             else (255, 0, 0) if x < 928 else (0, 255, 0))

    # Redraw a paused picture without resending any planes. Blend a TV
    # notice over the film, then a volume label over both. Erasing each
    # must expose exactly the underlying film, including the black bars.
    def video(x, y):
        if not inside(x, y):
            return BLACK
        return (255, 0, 0) if x < 928 else (0, 255, 0)

    def notice(x, y):
        r, g, b = video(x, y)
        return (r // 2, g // 2, 128) if x < 752 and y < 360 else (r, g, b)

    empty = (0, 0, 0, 0)
    send(10, (0, 0, 752, 360), 0, 0, bytes((255, 0, 0, 128)) * (752 * 360))
    send(11, empty, picture=notice)
    volume = (230, 140, 160, 42)
    send(10, volume, 1, 0, solid(BLUE, volume))
    send(11, empty, picture=lambda x, y: BLUE if 230 <= x < 390 and 140 <= y < 182
         else notice(x, y))
    send(10, empty, 1)
    send(10, empty)
    send(11, empty, picture=video)

    # Switch between two sizes of the conversion texture, a single
    # pass and the largest conversion texture. A horizontal brightness
    # edge checks vertical orientation and bilinear sampling at y=540.
    for width, height in [(320, 180), (640, 360), (1280, 720), (960, 540)]:
        half = width * height // 2
        data = b"\x10" * half + b"\xeb" * half + b"\x80" * half

        def gradient(x, y):
            level = (y + .5 - 540) * height / 1080 + .5
            return (round(255 * max(0, min(1, level))),) * 3

        send(7, PAGE, width, height, data, picture=gradient)
        send(11, empty, picture=gradient)

    return _verify(exchange, commands, expected)


def check_finish(exchange):
    """Check retained endpoints separately from the original 22 draws."""
    commands = []
    expected = bytearray()
    empty = (0, 0, 0, 0)
    patch = (96, 64, 160, 128)
    corner = (1759, 751, 161, 329)

    def send(op, area=empty, a=0, data=b"", picture=None):
        commands.append(packet(op, area, a, 0, data))
        if picture:
            for x, y in POINTS:
                expected.extend((*picture(x, y), 255))
        expected.extend(b"K")

    def patched(area, color, other):
        x, y, w, h = area
        return lambda i, j: color if x <= i < x + w and y <= j < y + h else other(i, j)

    send(1, PAGE, data=solid(BLUE, PAGE))
    send(3, PAGE, data=solid(GREEN, PAGE))
    send(4, a=65536, picture=lambda x, y: GREEN)
    send(5)
    send(1, patch, data=solid(RED, patch))
    first = patched(patch, RED, lambda x, y: GREEN)
    send(4, picture=first)

    # A new page can interrupt a fade. The next partial update is based
    # on the complete destination even if the final draw never ran.
    send(3, PAGE, data=solid(BLUE, PAGE))
    send(4, a=32768, picture=lambda x, y: tuple((a + b) // 2 for a, b in zip(first(x, y), BLUE)))
    send(5)
    send(1, corner, data=solid(GREEN, corner))
    second = patched(corner, GREEN, lambda x, y: BLUE)
    send(4, picture=second)

    # Resize the spare texture, then cancel a full scroll before any draw.
    # Both FINISH commands must leave the correct source for the next edit.
    send(3, patch, data=solid(RED, patch))
    third = patched(patch, RED, second)
    send(4, a=65536, picture=third)
    send(5)
    send(4, picture=third)
    send(2, PAGE, PAGE[2], data=solid(GREEN, PAGE))
    send(5)
    send(4, picture=lambda x, y: GREEN)
    send(1, patch, data=solid(BLUE, patch))
    send(4, picture=patched(patch, BLUE, lambda x, y: GREEN))
    return _verify(exchange, commands, expected)


def _verify(exchange, commands, expected):
    output = exchange(b"".join(commands))
    if output[:1] != b"R" or len(output) != len(expected) + 1:
        raise ValueError("missing shader or frame reply")
    # Mediump, range expansion and 8-bit rounding can shift a channel a
    # couple of levels. The ready and completion bytes must be exact.
    cursor = 1
    frames = 0
    worst = 0
    for command in commands:
        if command[4] in (4, 6, 7, 8, 9, 11):
            frames += 1
            for point in POINTS:
                for channel in range(4):
                    error = abs(output[cursor] - expected[cursor - 1])
                    if error > (0 if channel == 3 else 3):
                        raise ValueError(f"frame {frames}, {point}, channel {channel}, "
                                         f"expected {expected[cursor - 1]}, got {output[cursor]}")
                    worst = max(worst, error)
                    cursor += 1
        if output[cursor] != ord("K"):
            raise ValueError("invalid completion byte")
        cursor += 1
    return frames, len(POINTS) * frames, worst
