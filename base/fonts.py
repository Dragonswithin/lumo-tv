# SPDX-License-Identifier: GPL-2.0-or-later
"""Turn the letters that the base shows into masks for src/text.rs.

    LUMO_FONTS=/usr/share/fonts/TTF python3 -Bs fonts.py FOLDER

`build.rs` runs this. It reads three files of the DejaVu fonts and writes letters.rs into FOLDER: one `Font` for each of
FACES, with its masks in a file beside it. The TV gets these masks and no font. Widths and kerning come straight from the
tables of the font file, because Pillow rounds both. Every row of a mask is a chain of bytes, explained at `Font` in
src/text.rs.
"""
import os
import subprocess
import sys
from pathlib import Path
from struct import iter_unpack, unpack_from

from PIL import ImageFont

ENGLISH = "".join(map(chr, range(0x20, 0x7F))) + "–—‘’“”…•·×−"
# The names of devices and what people call them: Latin-1 and Latin Extended-A have the letters of nearly every
# language that is written with Latin ones.
# The first letter is a space that no line breaks at. French has one before some signs.
NAMES = ENGLISH + "\xa0" + "".join(chr(code) for code in range(0xA1, 0x180) if chr(code) not in "\xad·×")
# What the other languages of the screen need beside English.
SCREEN = ENGLISH + "\xa0¡¿ÀÁÂÇÈÉÊËÍÎÏÑÓÔÙÚÛÜàáâçèéêëíîïñóôùúûüŒœ"
# The size of a font in the unit of its file. src/text.rs counts on it.
EM = 2048
REGULAR, BOLD, MONO = "DejaVuSans.ttf", "DejaVuSans-Bold.ttf", "DejaVuSansMono-Bold.ttf"
# Name, size in pixels, file, letters, and how much closer the letters stand than the font asks for, in 1/1000 of the size.
# Everything has to be readable from three meters. The capitals of SMALL are 16 mm high on the M60-D1. From there that is
# 18 minutes of arc, and 16 are about the least for easy reading.
FACES = (
    ("SMALL", 32, REGULAR, NAMES, 0),
    ("BODY", 36, REGULAR, NAMES, 0),
    ("LABEL", 40, BOLD, NAMES, 10),
    ("NAME", 52, BOLD, NAMES, 15),
    ("TITLE", 76, BOLD, SCREEN, 20),
    ("NUMBER", 132, BOLD, "0123456789", 0),
    ("LOGO", 150, BOLD, "Lumo", 30),
    ("CODE", 44, MONO, ENGLISH, 0),
)


class Metrics:
    """The parts of a TrueType file that Pillow does not give exactly."""

    def __init__(self, path):
        data = path.read_bytes()
        table = {data[at:at + 4]: unpack_from(">I", data, at + 8)[0] for at in range(12, 12 + 16 * unpack_from(">H", data, 4)[0], 16)}
        if (em := unpack_from(">H", data, table[b"head"] + 18)[0]) != EM:
            raise SystemExit(f"{path}: {em} units for the size of the font instead of {EM}")
        self.glyph = self.characters(data, table[b"cmap"])
        # Letters beyond the last entry have the width of the last one.
        self.last = unpack_from(">H", data, table[b"hhea"] + 34)[0] - 1
        self.widths = unpack_from(">" + "Hh" * (self.last + 1), data, table[b"hmtx"])[::2]
        self.kerning = {}
        if not (kern := table.get(b"kern")):
            return
        tables, coverage, pairs = unpack_from(">2xH4xHH", data, kern)
        if (tables, coverage) != (1, 1):
            raise SystemExit(f"{path}: another form of kerning than expected")
        self.kerning = {(a, b): value for a, b, value in iter_unpack(">HHh", data[kern + 18:kern + 18 + 6 * pairs])}

    @staticmethod
    def characters(data, cmap):
        """The glyph of each Unicode character below U+FFFF."""
        for at in range(cmap + 4, cmap + 4 + 8 * unpack_from(">H", data, cmap + 2)[0], 8):
            if unpack_from(">HH", data, at) == (3, 1):
                break
        table = cmap + unpack_from(">I", data, at + 4)[0]
        kind, count = unpack_from(">H4xH", data, table)
        if kind != 4:
            raise SystemExit("another table of characters than expected")
        count //= 2
        column = [unpack_from(f">{count}H", data, table + 14 + 2 * count * i + 2 * (i > 0)) for i in range(4)]
        found = {}
        for i, (end, start, delta, offset) in enumerate(zip(*column)):
            for code in range(start, min(end, 0xFFFE) + 1):
                glyph = code
                if offset:
                    glyph = unpack_from(">H", data, table + 16 + 6 * count + 2 * i + offset + 2 * (code - start))[0]
                if glyph:
                    found[code] = (glyph + delta) & 0xFFFF
        return found

    def width(self, letter):
        return self.widths[min(self.glyph[ord(letter)], self.last)]

    def pairs(self, letters):
        letters = sorted(letters)
        for a in letters:
            for b in letters:
                if value := self.kerning.get((self.glyph[ord(a)], self.glyph[ord(b)])):
                    yield a, b, value


def trimmed(rows):
    """A mask without the clear rows and columns around it, and how many there were above and on its left."""
    full = [i for i, row in enumerate(rows) if any(row)]
    if not full:
        return [], 0, 0
    rows, top = rows[full[0]:full[-1] + 1], full[0]
    columns = [i for i, column in enumerate(zip(*rows)) if any(column)]
    return [row[columns[0]:columns[-1] + 1] for row in rows], top, columns[0]


def chain(row):
    """One row of a mask: runs of clear and of full pixels, and single pixels at the edges."""
    out, at = bytearray(), 0
    while at < len(row):
        level = row[at]
        if level in (0, 128):
            end = at + 1
            while end < min(len(row), at + 64) and row[end] == level:
                end += 1
            out.append((0x40 if level else 0) + end - at - 1)
            at = end
        else:
            out.append(0x80 + level)
            at += 1
    return out


def face(folder, name, size, path, metrics, kerning, letters, closer):
    font = ImageFont.truetype(path, size, layout_engine=ImageFont.Layout.BASIC)
    masks, rows, first, end = bytearray(), [], 0, 0
    for letter in sorted(set(letters)):
        mask, (left, top) = font.getmask2(letter, mode="L", anchor="ls")
        width, height = mask.size
        levels = [round(level * 128 / 255) for level in bytes(mask)]
        mask, above, before = trimmed([levels[width * i:width * (i + 1)] for i in range(height)])
        height, width = len(mask), len(mask[0]) if mask else 0
        advance = round(64 * size * (metrics.width(letter) / EM - closer / 1000))
        upper = top + above
        first, end = min(first, upper), max(end, upper + height)
        rows.append(f"Letter::new({ord(letter)}, {len(masks)}, [{width}, {height}], [{left + before}, {upper}], {advance}),")
        for row in mask:
            masks += chain(row)
    folder.joinpath(name.lower()).write_bytes(masks)
    capital = font.getmask("H").size[1]
    return (f"pub static {name}: Font = Font {{ size: {size}, capital: {capital}, rows: {first}..{end}, kerning: &{kerning},\n"
            f"masks: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name.lower()}\")), letters: &[\n" + "\n".join(rows) + "\n]};\n")


def main(folder):
    fonts = os.environ.get("LUMO_FONTS")
    if not fonts:
        fonts = Path(subprocess.check_output(["fc-match", "-f", "%{file}", "DejaVu Sans"], text=True)).parent
    text = ["// Made by fonts.py."]
    for number, file in enumerate((REGULAR, BOLD, MONO)):
        path, kerning = Path(fonts, file), f"KERNING_{number}"
        if not path.is_file():
            raise SystemExit(f"The DejaVu fonts are not complete in {fonts}: {file} is missing. Set LUMO_FONTS.")
        print(f"cargo:rerun-if-changed={path}")
        metrics = Metrics(path)
        pairs = [(ord(a), ord(b), value) for a, b, value in metrics.pairs(set(NAMES))]
        firsts = sum(1 << a for a in {a for a, _, _ in pairs} if a < 128)
        firsts = ", ".join(str(firsts >> shift & 0xFFFFFFFF) for shift in range(0, 128, 32))
        rows = "".join(f"({a << 16 | b}, {value})," for a, b, value in pairs)
        text.append(f"static {kerning}: Kerning = Kerning {{ ascii: [{firsts}], pairs: &[{rows}] }};")
        text += [face(folder, name, size, path, metrics, kerning, letters, closer) for name, size, used, letters, closer in FACES if used == file]
    folder.joinpath("letters.rs").write_text("\n".join(text))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
