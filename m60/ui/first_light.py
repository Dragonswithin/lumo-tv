# SPDX-License-Identifier: GPL-2.0-or-later
"""Build an original, seekable eight-second AVI for the isolated guest."""
from functools import cache
from math import pi, sin
from pathlib import Path
import re
import struct
import sys

from PIL import Image, ImageDraw

WIDTH, HEIGHT = 640, 360
FPS, RATE = 24, 48000
FRAMES, SAMPLES = FPS * 8, RATE // FPS
CUES = (12, 96, 180)
BEACON = (501, 114)
RUNS = re.compile(rb"(.)\1{0,254}", re.DOTALL)


def ramp(colors, count):
    for i in range(count):
        j, d = divmod(i * (len(colors) - 1), count - 1)
        a, b = colors[j], colors[min(j + 1, len(colors) - 1)]
        yield tuple((x * (count - 1 - d) + y * d) // (count - 1) for x, y in zip(a, b, strict=True))


# The gradients leave a small part of the palette for scenery and the boat.
PALETTE = [
    *ramp([(35, 55, 100), (118, 101, 155), (239, 137, 125), (255, 212, 130)], 108),
    *ramp([(228, 137, 114), (103, 105, 151), (41, 76, 111), (7, 24, 43)], 112),
    *ramp([(85, 78, 138), (236, 132, 119)], 16),
    (255, 238, 159), (255, 249, 209), (245, 162, 103), (68, 72, 122),
    (42, 61, 98), (27, 46, 75), (17, 35, 57), (7, 23, 40),
    (255, 248, 217), (246, 187, 120), (205, 86, 60), (255, 255, 255),
    (124, 114, 163), (250, 187, 144), (240, 137, 97), (14, 38, 58),
]


def pine(p, x, y, h, color):
    p.line((x, y, x, y - h), fill=color, width=2)
    for j in range(3):
        r = h * (j + 2) // 19
        top = y - h + j * h // 5
        p.polygon([(x, top), (x - r, top + h // 2), (x + r, top + h // 2)], color)


def background():
    im = Image.new("P", (WIDTH, HEIGHT))
    p = ImageDraw.Draw(im)
    for y in range(HEIGHT):
        p.line((0, y, WIDTH, y), y * 108 // 195 if y < 195 else 108 + (y - 195) * 112 // 165)
    p.ellipse((320, 97, 434, 211), 236)
    p.ellipse((326, 103, 428, 205), 237)
    p.polygon([(0, 122), (112, 70), (151, 111), (192, 96), (273, 147),
               (307, 131), (366, 168), (407, 145), (423, 151), (530, 87),
               (562, 131), (639, 95), (639, 194), (0, 194)], 231)
    p.polygon([(112, 70), (151, 111), (137, 105), (118, 93), (117, 106), (99, 113)], 234)
    p.polygon([(0, 82), (95, 133), (157, 124), (175, 145), (226, 158),
               (236, 172), (346, 194), (0, 194)], 239)
    p.polygon([(372, 194), (447, 168), (478, 171), (640, 99), (640, 194)], 240)
    p.polygon([(0, 128), (112, 165), (130, 177), (226, 194), (0, 194)], 241)
    for i in range(48):
        pine(p, 4 * i, 185 + i // 5, 7 + (i * 17 % 11) + max(0, 43 - i), 241)
    p.polygon([(400, 206), (460, 179), (534, 165), (640, 150), (640, 214)], 242)
    for i in range(24):
        pine(p, 551 + i * 4, 183 - i, 12 + i * 13 % 21 + i, 242)
    # The lighthouse lantern is a real pixel in the encoded video. It
    # flashes with three short high notes on the soundtrack.
    p.polygon([(492, 125), (510, 125), (516, 175), (487, 178)], 244)
    p.polygon([(492, 125), (500, 125), (498, 177), (487, 178)], 245)
    p.polygon([(491, 138), (511, 138), (513, 151), (490, 151)], 246)
    p.rectangle((491, 109, 511, 123), 242)
    p.rectangle((488, 122, 514, 126), 243)
    p.polygon([(487, 109), (501, 99), (515, 109)], 246)
    p.line((501, 95, 501, 100), 242, width=2)
    p.rectangle((497, 160, 504, 175), 241)
    return im


def picture(bg, frame):
    im = bg.copy()
    p = ImageDraw.Draw(im)
    for x, y, w in [(88, 40, 61), (153, 47, 21), (409, 78, 52), (419, 83, 67), (603, 54, 47)]:
        x += frame // 5
        p.ellipse((x - w, y - 1, x + w, y + 1), 249)
    for i in range(67):
        y = 195 + i
        if i % 3 != 1:
            x = int(377 + 12 * sin(i * 5 + frame / 7))
            dx = int((70 - i) * (0.35 + 0.25 * sin(i * 7 + frame / 4))) + 2
            p.line((x - dx, y, x + dx, y), 236 if i < 31 else 249)
    for i in range(105):
        y = 198 + i * 29 % 110
        x = int((i * 103 + frame * (1 + i % 3) / 5) % 640)
        p.line((x, y, x + 5 + i * 7 % 23, y), min(219, im.getpixel((x, y)) + 5))
    for i in range(5):
        x = 96 + frame * 5 // 3 + i * 19
        y = int(70 + 9 * sin(i + frame / 21)) - 3 * i
        wing = round(4 * sin(frame * 0.31 + 1.7 * i))
        p.line([(x - 8, y + wing), (x - 3, y - 1), (x, y + 2),
                (x + 4, y - 1), (x + 7, y + wing)], 241, width=2)
    if frame in CUES:
        p.ellipse((486, 99, 516, 129), 236)
        p.ellipse((493, 106, 509, 122), 247)
    # A little sloop with a moving wake, reflected mast and a pennant.
    x, y = 128 + frame * 7 // 4, round(249 + 1.8 * sin(frame / 5))
    for i in range(1, 14):
        a = x + round(5 * sin(i + frame / 3))
        p.line((a - 19 + i, y + 3 * i, a + 22 - i, y + 3 * i), 248 if i > 4 else 240)
    p.line((x - 105, y, x + 30, y), 249)
    p.line((x - 75, y + 3, x - 12, y + 3), 249)
    p.line((x, y - 90, x, y - 6), 242, width=2)
    p.polygon([(x, y - 90), (x - 19, y - 86), (x, y - 82)], 246)
    p.polygon([(x - 3, y - 80), (x - 36, y - 16), (x - 3, y - 16)], 244)
    p.polygon([(x + 3, y - 67), (x + 4, y - 16), (x + 34, y - 18)], 245)
    p.polygon([(x - 43, y - 12), (x + 44, y - 12), (x + 29, y), (x - 28, y)], 242)
    p.line((x - 40, y - 11, x + 42, y - 11), 246, width=3)
    for i in range(8):
        pine(p, i * 14, 368, 151 - i * 17 + i * 13 % 25, 243)
    for i in range(11):
        pine(p, 640 - i * 13, 370, 138 - i * 11 + i * 17 % 27, 243)
    return im


def rle(im):
    # Full, independently decodable Microsoft RLE8 frames, bottom row first.
    raw = im.tobytes()
    out = bytearray()
    for y in reversed(range(HEIGHT)):
        for run in RUNS.finditer(raw, y * WIDTH, (y + 1) * WIDTH):
            out.append(run.end() - run.start())
            out.append(raw[run.start()])
        out.extend(b"\0\0")
    out.extend(b"\0\1")
    return bytes(out)


@cache
def chord(left, right):
    note = bytearray()
    for i in range(RATE // 2):
        gain = min(i / 540, (1 - i / (RATE // 2)) ** 2)
        t = i * (2 * pi / RATE)
        note.extend(struct.pack("<hh", round(2100 * gain * sin(t * left)),
                                round(1800 * gain * sin(t * right))))
    return bytes(note)


def music(evening=False):
    notes = [(330, 495), (392, 494), (440, 659), (392, 587),
             (294, 440), (330, 494), (392, 587), (262, 392)]
    if evening:
        notes = [(196, 294), (247, 370), (294, 440), (247, 370),
                 (220, 330), (247, 370), (196, 294), (165, 247)]
    track = bytearray(b"".join(chord(*pair) for pair in notes + notes[::-1]))
    for frame in CUES:
        for i in range(960):
            pulse = round(4000 * sin(pi * i / 960) * sin(2 * pi * i / 40))
            struct.pack_into("<hh", track, 4 * (frame * SAMPLES + i), pulse, pulse)
    return track


def chunk(tag, data):
    return tag + struct.pack("<I", len(data)) + data + bytes(len(data) & 1)


def stream(kind, handler, rate, count, size, fmt):
    header = struct.pack("<4s4sIHH8I4h", kind, handler, 0, 0, 0, 0, 1, rate, 0,
                         count, 0, 0xffffffff, size, 0, 0, *([WIDTH, HEIGHT] if not size else [0, 0]))
    return chunk(b"LIST", b"strl" + chunk(b"strh", header) + chunk(b"strf", fmt))


def avi(evening=False):
    bg, pcm = background(), music(evening)
    palette = PALETTE
    if evening:
        # A second title for the private Jellyfin library. Both its video
        # and its audio differ from the only file in the guest image.
        palette = [
            *ramp([(9, 15, 47), (37, 52, 118), (94, 121, 184), (161, 200, 227)], 108),
            *ramp([(111, 166, 211), (53, 94, 138), (14, 53, 103), (6, 17, 38)], 112),
            *ramp([(54, 74, 128), (141, 164, 219)], 16),
            (195, 221, 240), (231, 245, 253), (157, 191, 233), *PALETTE[239:],
        ]
        stars = ImageDraw.Draw(bg)
        for i in range(75):
            stars.point(((i * 239) % WIDTH, i * i * 7 % 85), fill=237 if i % 3 else 236)
    movie = bytearray(b"movi")
    index = bytearray()
    for n in range(FRAMES):
        pixels = rle(picture(bg, n))
        audio = pcm[n * SAMPLES * 4:(n + 1) * SAMPLES * 4]
        for tag, data in ((b"00dc", pixels), (b"01wb", audio)):
            index.extend(struct.pack("<4s3I", tag, 0x10, len(movie), len(data)))
            movie.extend(chunk(tag, data))
    main = struct.pack("<14I", round(1_000_000 / FPS), 0, 0, 0x110, FRAMES, 0, 2, 0,
                       WIDTH, HEIGHT, 0, 0, 0, 0)
    bmp = struct.pack("<IiiHH6I", 40, WIDTH, HEIGHT, 1, 8, 1, WIDTH * HEIGHT, 0, 0, 256, 0)
    bmp += b"".join(bytes((b, g, r, 0)) for r, g, b in palette).ljust(256 * 4, b"\0")
    wave = struct.pack("<HHIIHH", 1, 2, RATE, 4 * RATE, 4, 16)
    header = (b"hdrl" + chunk(b"avih", main)
              + stream(b"vids", b"mrle", FPS, FRAMES, 0, bmp)
              + stream(b"auds", bytes(4), RATE, FRAMES * SAMPLES, 4, wave))
    return chunk(b"RIFF", b"AVI " + chunk(b"LIST", header) + chunk(b"LIST", movie)
                 + chunk(b"idx1", index))


if __name__ == "__main__":
    Path(sys.argv[1]).write_bytes(avi())
