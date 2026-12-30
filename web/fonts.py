# SPDX-License-Identifier: GPL-2.0-or-later
"""Seed the browser's read-only cache using its own ARM Fontconfig."""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
TARGET = "arm-linux-gnueabihf"
LIB = Path("usr/lib") / TARGET
FONTS = Path("usr/share/fonts/truetype/dejavu")
BASIC = {"DejaVuSans.ttf", "DejaVuSans-Bold.ttf"}
FACES = BASIC | {"DejaVuSansMono.ttf"}
# Fontconfig checks the installed directory time down to the nanosecond.
MTIME_NS = 1_700_000_000_000_000_000
CACHE = Path("usr/share/fontconfig-cache/d589a48862398ed80a3d6066f4f56f4c-le32d8.cache-9")
# Recheck when changing a face, the directory timestamp, or the ARM libraries.
CACHE_SHA256 = "127f497f825611ae53cea048c4036f43101b767c168ecca45c6faa4750969c74"


def build_probe(sdk, probe):
    sdk = sdk.resolve()
    lib = sdk / LIB
    subprocess.run([
        "clang", "--target=" + TARGET, "-mcpu=cortex-a9", "-mfpu=neon", "-mfloat-abi=hard",
        f"--sysroot={sdk}", f"--gcc-toolchain={sdk}/usr", "-fuse-ld=lld", "-Wall", "-Wextra",
        "-Werror", f"-Wl,-rpath-link,{lib}", f"-L{lib}", HERE / "fontcheck.c",
        "-l:libfontconfig.so.1", "-o", probe,
    ], check=True)


def initialize(ui, probe):
    # Use a fresh process and only the browser's loader, libraries and configuration.
    # In particular, a builder's SOURCE_DATE_EPOCH could mask an invalid mtime.
    ui = ui.resolve()
    result = subprocess.run([
        "qemu-arm-static", "-cpu", "cortex-a9", "-strace", ui / "usr/lib/ld-linux-armhf.so.3",
        "--inhibit-cache", "--library-path", ui / LIB, probe,
    ], env={"LC_ALL": "C", "FONTCONFIG_SYSROOT": str(ui), "FONTCONFIG_FILE": "/fonts.conf"},
        stderr=subprocess.PIPE, text=True, check=True)
    paths = re.findall(r'\bopen(?:at)?\([^"\n]*"([^"]+)"[^\n]*\) = [0-9]+', result.stderr)
    return [Path(name) for name in paths]


def verify(ui, probe):
    if (ui / FONTS).stat().st_mtime_ns != MTIME_NS:
        raise ValueError("wrong browser font directory timestamp")
    cache = ui / CACHE
    if (not cache.is_file() or cache.stat().st_size != 8208
            or hashlib.sha256(cache.read_bytes()).hexdigest() != CACHE_SHA256):
        raise ValueError("wrong ARM Fontconfig cache")
    opened = initialize(ui, probe)
    if cache.absolute() not in opened or any(f.suffix == ".ttf" for f in opened):
        raise ValueError("browser initialization did not use the packaged font cache")


def stage(sdk, ui, *, window):
    # Viewer 2 keeps its original two faces and private session cache.
    folder = ui / FONTS
    folder.mkdir(parents=True)
    for name in sorted(FACES if window else BASIC):
        shutil.copyfile(sdk / FONTS / name, folder / name)
        (folder / name).chmod(0o644)
    config = "fonts.conf" if window else "fonts-basic.conf"
    shutil.copyfile(HERE / "runtime" / config, ui / "fonts.conf")
    (ui / "fonts.conf").chmod(0o644)
    if not window:
        return
    (ui / CACHE.parent).mkdir()
    os.utime(folder, ns=(MTIME_NS, MTIME_NS))
    with tempfile.TemporaryDirectory() as work:
        probe = Path(work) / "fontcheck"
        build_probe(sdk, probe)
        cold = initialize(ui, probe)
        if {p.name for p in cold if p.suffix == ".ttf"} != FACES:
            raise ValueError("expected a scan of all three staged faces")
        verify(ui, probe)
    print("ARM Fontconfig: 3 faces, 14 matches, 0 font opens with the packaged cache")
