# SPDX-License-Identifier: GPL-2.0-or-later
"""Compile the original SVG and small DejaVu alphabets for the ARM framebuffer."""
import io
import struct
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageFont

HERE = Path(__file__).parent
# Match screen::Font. Store only printable ASCII in the Latin prototype.
FACES = ((24, False), (23, True), (32, False), (34, True), (50, True),
         (76, True), (90, True))
HEADER = struct.Struct("<IBBbbB")


def glyphs(fonts):
    meta = bytearray()
    pixels = bytearray()
    for size, bold in FACES:
        font = ImageFont.truetype(fonts / ("DejaVuSans-Bold.ttf" if bold else "DejaVuSans.ttf"), size,
                                  layout_engine=ImageFont.Layout.BASIC)
        for code in range(32, 127):
            letter = chr(code)
            mask, (x, y) = font.getmask2(letter, mode="L", anchor="ls")
            advance = round(font.getlength(letter))
            meta += HEADER.pack(len(pixels), *mask.size, x, y, advance)
            pixels += bytes(mask)
    return meta + pixels


def scene():
    png = subprocess.check_output(["rsvg-convert", str(HERE / "dawn.svg")])
    with Image.open(io.BytesIO(png)) as raster:
        if raster.size != (1920, 1080):
            raise ValueError("Expected the 1080p scene")
        return raster.convert("RGBA").tobytes("raw", "BGRA")


if __name__ == "__main__":
    fonts, dest = map(Path, sys.argv[1:])
    (dest / "glyphs").write_bytes(glyphs(fonts))
    (dest / "sky").write_bytes(scene())
