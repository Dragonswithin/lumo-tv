# SPDX-License-Identifier: GPL-2.0-or-later
"""Build five synthetic 256-byte display profiles for the M60-D1 lab."""

import sys
from pathlib import Path

# Four C52 receiver banks in switch order, then the separate converter.
PORTS = (2, 3, 1, 4, 5)
TABLE = 0x200


def block(data):
    data[127] = -sum(data[:127]) & 255
    return bytes(data)


def profile(port):
    """1080p native, 8-bit color, stereo PCM metadata and up to 300 MHz."""
    base = bytearray(128)
    base[:8] = b"\0" + b"\xff" * 6 + b"\0"
    base[8:12] = bytes.fromhex("32 ad 01 00")  # lab ID LUM, product 1, no serial
    base[16:25] = bytes((0, 36, 1, 3, 0x80, 133, 75, 120, 0x0e))  # RGB, sRGB, preferred timing
    base[25:35] = bytes.fromhex("ee 91 a3 54 4c 99 26 0f 50 54")  # sRGB
    base[35] = 0x20
    base[38:54] = bytes([1] * 16)
    # 148.50 MHz, 1920x1080, totals 2200x1125, positive sync.
    base[54:72] = bytes.fromhex("02 3a 80 18 71 38 2d 40 58 2c 45 00 30 ec 52 00 00 1e")
    base[72:90] = b"\0\0\0\xfc\0Lumo Virtual\n"
    base[90:108] = bytes.fromhex("00 00 00 fd 00 17 3d 1a 46 1e 00 0a") + b" " * 6
    base[108:126] = b"\0\0\0\x10" + bytes(14)
    base[126] = 1

    ext = bytearray(128)
    modes = [16, 4, 5, 19, 31, 32, 33, 34, 93, 94, 95, 1]
    entries = bytes([
        0x40 | len(modes), *modes,
        0x23, 9, 7, 7,                          # 2 ch, 32/44.1/48 kHz, 16/20/24 bit
        0x83, 1, 0, 0,                          # front left and right
        0x67, 3, 12, 0, port << 4, 0, 0, 60,    # HDMI, port.0.0.0
        0xe2, 0, 0xca,                          # selectable quantization
    ])
    ext[:4] = bytes([2, 3, 4 + len(entries), 0xf1])
    ext[4:4 + len(entries)] = entries
    if len(base) != 128 or len(ext) != 128:
        raise ValueError("Bad EDID length")
    return block(base) + block(ext)


def append(path):
    code = path.read_bytes()
    if not 0 < len(code) <= TABLE:
        raise ValueError("Controller code overlaps the EDID table")
    path.write_bytes(code.ljust(TABLE, b"\0") + b"".join(profile(port) for port in PORTS))


if __name__ == "__main__":
    append(Path(sys.argv[1]))
