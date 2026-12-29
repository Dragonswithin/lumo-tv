# SPDX-License-Identifier: GPL-2.0-or-later
"""Adapt the private renderer tests to the dedicated 16:9 movie window."""
from hashlib import sha256
import os
from pathlib import Path
import stat


TESTS = "base/src/graphics/renderer/tests.rs"
PIN = "f7d37ab25842534a036cc3fcf945ef3cfbb7704716a18cbd0d48d0db7f5d5c24"


def adjust(root: Path, height: int) -> dict[str, str]:
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or not scratch.name.startswith("project-step.")
            or scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700
            or root != scratch / "audioguest" or root.resolve(strict=True) != root
            or type(height) is not int or height not in (720, 1080)):
        raise SystemExit("Expected a private 720p or 1080p movie guest")
    path = root / TESTS
    info = path.lstat()
    if (path.resolve(strict=True) != path or not stat.S_ISREG(info.st_mode)
            or info.st_uid != os.getuid() or info.st_nlink != 1 or info.st_size > 128 * 1024):
        raise SystemExit("Expected a private regular copy of renderer tests")
    data = path.read_bytes()
    if sha256(data).hexdigest() != PIN:
        raise SystemExit("Unexpected guest source for renderer tests")
    text = data.decode()

    def change(old, new, count=1):
        nonlocal text
        if text.count(old) != count:
            raise SystemExit("Unexpected renderer test anchor")
        text = text.replace(old, new)

    # Keep the expected probe addresses independent of the renderer constants.
    if height == 720:
        change("[480, 1440, 480, 1440]", "[320, 960, 320, 960]")
        change("[270, 270, 810, 810]", "[180, 180, 540, 540]")
        change("column + 1920 * row", "column + 1280 * row")
    target = "(0, 0, 1280, 720)" if height == 720 else "(0, 0, 1920, 1080)"
    change("(0, 60, 1920, 960), (4, 2)", f"{target}, (32, 18)")
    change("(420, 0, 1080, 1080), (2, 2)", f"{target}, (32, 18)", 2)

    # Tile each original plane separately to preserve the exact I420 ordering.
    change("""// All eight luma samples precede two Cb and then two Cr samples.
    let planes = [16, 40, 80, 100, 120, 160, 200, 235, 17, 128, 96, 240];""",
           """let mut planes = [16, 40, 80, 100, 120, 160, 200, 235].repeat(72);
    planes.extend([17, 128].repeat(72));
    planes.extend([96, 240].repeat(72));""")
    change(r"LWV1\x04\0\x02\0", r"LWV1\x20\0\x12\0")
    change("bytes.extend(planes);", "bytes.extend_from_slice(&planes);")
    change("let mut pixels = [0; 12];", "let mut pixels = vec![0; 864];")
    anchor = "#[test]\nfn advance_waits_for_the_draw_reply_and_only_the_new_job_reports_done"
    change(anchor, r"""fn grey_movie(luma: [u8; 4]) -> Vec<u8> {
    let mut bytes = b"LWV1\x20\0\x12\0\0\0".to_vec();
    bytes.extend(luma.repeat(144));
    bytes.extend([128; 288]);
    bytes
}

""" + anchor)
    change(r'b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80"',
           "&grey_movie([16, 32, 48, 64])", 2)
    change(r'b"LWV1\x02\0\x02\0\0\0\x50\x60\x70\x80\x80\x80"',
           "&grey_movie([80, 96, 112, 128])")
    change("let mut planes = [0; 6];", "let mut planes = [0; 864];", 2)
    return {TESTS: text}
