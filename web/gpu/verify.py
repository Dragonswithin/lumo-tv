#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check linked ARM artifacts without loading a driver or executing target code."""
from pathlib import Path
import os
import re
import subprocess
import sys

LOCKED = {"ld-linux-armhf.so.3", "libc.so.6", "libgcc_s.so.1", "libpthread.so.0",
          "libdl.so.2", "librt.so.1", "libm.so.6"}
DIRECT = {"libdirectfb-1.4.so.0", "libdirect-1.4.so.0", "libfusion-1.4.so.0"}
GRAPHICS = {"libEGL.so.1", "libGLESv2.so.2"}
ADAPTER = {"DirectFBCreate", "DirectFBInit", "DirectFBErrorFatal", "__open_2", "ioctl"}
DISPLAY = {"eglCreateWindowSurface", "eglSwapBuffers"}
PBUFFER = {"eglCreatePbufferSurface"}


def read(path, option):
    return subprocess.check_output(["readelf", "-W", option, path], text=True,
                                   env={**os.environ, "LC_ALL": "C"})


def elf(path, allowed):
    head = read(path, "-h")
    if ("ELF32" not in head or "little endian" not in head or "hard-float ABI" not in head
            or not re.search(r"Machine:\s+ARM\b", head)):
        raise ValueError("expected little-endian ARM hard float")
    dynamic = read(path, "-d")
    needed = set(re.findall(r"\(NEEDED\).*?\[(.*?)\]", dynamic))
    if not needed <= allowed or re.search(r"\((?:RPATH|RUNPATH|TEXTREL)\)", dynamic):
        raise ValueError("unexpected dependency or dynamic path in " + path.name)
    if not allowed and ("INTERP" in read(path, "-l") or "There is no dynamic" not in dynamic):
        raise ValueError("expected a static executable")
    imports, exports = set(), set()
    for line in read(path, "--dyn-syms").splitlines():
        fields = line.split()
        if len(fields) < 8 or fields[4] not in ("GLOBAL", "WEAK"):
            continue
        name = fields[7]
        if fields[6] == "UND":
            if fields[4] != "WEAK":
                imports.add(name)
        else:
            exports.add(name.replace("@@", "@"))
            if "@@" in name:
                exports.add(name.split("@")[0])
    return imports, exports


def check(mode, folder, lib):
    if mode not in ("window", "cast", "offscreen"):
        raise ValueError("unknown graphics build")
    window = mode in ("window", "cast")
    renderers = {"renderer"} if window else {"samples", "timing"}
    static = {"boot"} if window else {"boot", "measure"}
    names = renderers | static | {"libMali.so", "liblumo_window.so"}
    if (folder.is_symlink() or {f.name for f in folder.iterdir()} != names
            or any(not f.is_file() or f.is_symlink() for f in folder.iterdir())):
        raise ValueError("unexpected graphics files")
    for name in static:
        elf(folder / name, set())
    if not re.search(r"\[\s*0\]\s+" + mode + r"\s*$",
                     read(folder / "boot", "--string-dump=.lumo_gpu")):
        raise ValueError("wrong graphics launcher")
    available = set()
    for name in sorted(LOCKED):
        _, exported = elf(lib / name, LOCKED)
        available.update(exported)
    imports, adapter = elf(folder / "liblumo_window.so", LOCKED)
    if not ADAPTER <= adapter or not imports <= available:
        raise ValueError("adapter is incompatible with the locked runtime")
    imports, driver = elf(folder / "libMali.so", LOCKED | DIRECT)
    if not (DISPLAY | PBUFFER) <= driver or not imports <= (adapter | available):
        raise ValueError("ARM driver is incompatible with the adapter or locked runtime")
    for name in renderers:
        imports, _ = elf(folder / name, LOCKED | GRAPHICS)
        expected = DISPLAY if window else PBUFFER
        if name == "samples":
            expected = expected | {"glReadPixels"}
        if (imports & (DISPLAY | PBUFFER | {"glReadPixels"}) != expected
                or not imports <= (driver | available)):
            raise ValueError("wrong drawing interface in " + name)
    print("Verified ARM", mode, "dependencies and surface type.")


if __name__ == "__main__":
    check(sys.argv[1], Path(sys.argv[2]), Path(os.environ["LUMO_GPU_LIB"]))
