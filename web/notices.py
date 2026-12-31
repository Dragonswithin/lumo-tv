#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Collect third-party notices beside the private kit on the builder's PC."""
from pathlib import Path
import os
import shutil
import sys


def local_webkit(target):
    pins = Path(__file__).resolve().parent / "gpu/tests/wpe-build/sources.lock"
    archives = []
    for row in pins.read_text().splitlines():
        if row and not row.startswith("#"):
            sha, path = row.split()
            archives.append(f"{sha}  https://deb.debian.org/debian/{path}")
    (target / "WPE-PLATFORM.txt").write_text(
        "WPE WebKit 2.54.6 for ARM hard float, Cortex-A9 Thumb-2 with NEON.\n"
        "The browser library, injected bundle and two child programs were built locally.\n"
        "The reviewed build used Clang and LLD 23.1.7 with CMake 4.5.2 on amd64 Linux.\n"
        "The Debian SDK supplied headers and copyright notices. See libwpewebkit-2.0-1.txt\n"
        "for Debian's file-by-file license information and the archives below for upstream notices.\n"
        "The referenced common license texts are in common-licenses/.\n\n"
        "Run bash web/gpu/tests/wpe-build/build.sh --platform --fetch in private scratch.\n"
        "Eleven patches are applied: Debian's debian/patches/find-gstreamer.patch for CMake detection,\n"
        "web/movie/webkit.patch, which hands films over compressed, web/movie/webkit-vision.patch,\n"
        "which limits what the browser promises for Dolby Vision profile 5,\n"
        "web/gpu/tests/wpe-build/webkit-network.patch, which keeps the network process from locking up,\n"
        "and beside it webkit-loopback.patch, which lets a page with https load its helper script from\n"
        "the TV itself, webkit-timers.patch, which keeps a page's timers going while it draws, webkit-layers.patch,\n"
        "which keeps pages with elements behind each other from ending, webkit-supply.patch, which keeps a film\n"
        "going while a script takes long, webkit-filters.patch, which paints SVG filters that only\n"
        "change alpha without converting colors, webkit-gradients.patch, which keeps the picture of a large\n"
        "gradient, and webkit-webgl.patch, which makes WebGL work on the graphics chip of the TV.\n"
        "Build inputs and output hashes are in the adjacent kit's wpe-* records.\n"
        "The two source archives and their SHA-256 hashes follow.\n" + "\n".join(archives) + "\n",
        encoding="ascii",
    )
    # Debian refers to common texts by filename. The development host
    # may provide the same license versions under their SPDX names.
    licenses = target / "common-licenses"
    licenses.mkdir()
    for name, spdx in (("Apache-2.0", "Apache-2.0"), ("GPL-2", "GPL-2.0-only"),
                       ("GPL-3", "GPL-3.0-only"), ("LGPL-2", "LGPL-2.0-only"),
                       ("LGPL-2.1", "LGPL-2.1-only"), ("MPL-1.1", "MPL-1.1"), ("MPL-2.0", "MPL-2.0")):
        src = Path("/usr/share/common-licenses") / name
        if not src.is_file():
            src = Path("/usr/share/licenses/spdx") / (spdx + ".txt")
        shutil.copyfile(src, licenses / name)


def films(target):
    """What web/movie/build.sh adds. The notices of Debian's packages are collected with the others."""
    pins = (Path(__file__).resolve().parent / "movie/inputs.lock").read_text().splitlines()
    sha, path = next(row for row in pins if "/ffmpeg_" in row).split()
    for name in ("LICENSE.md", "COPYING.LGPLv2.1"):
        shutil.copyfile(Path("ffmpeg") / name, target / ("ffmpeg-" + name))
    (target / "FILMS.txt").write_text(
        "The FFmpeg libraries are built from the unchanged source below, under the LGPL 2.1 or later.\n"
        "They have decoders for sound only. web/movie/build.sh has the exact configuration.\n"
        f"{sha}  https://deb.debian.org/debian/{path}\n\n"
        "GStreamer's plugins are Debian's, unchanged. See gstreamer1.0-*.txt.\n",
        encoding="ascii",
    )


def collect(target):
    target.mkdir()
    packages = Path("sysroot/usr/share/doc").resolve()
    for file in sorted(packages.glob("*/copyright")):
        src = file.resolve()
        if src.is_relative_to(packages) and src.is_file():
            shutil.copyfile(src, target / (file.parent.name + ".txt"))
    for name in ("libwpewebkit-2.0-1", "libc6", "fonts-dejavu-core", "fonts-dejavu-mono",
                 "glib-networking", "ca-certificates",
                 "gstreamer1.0-plugins-base", "gstreamer1.0-plugins-good", "gstreamer1.0-plugins-bad",
                 "gstreamer1.0-libav"):
        if not (target / (name + ".txt")).is_file():
            raise ValueError("missing notice for " + name)
    for name in ("COPYING", "COPYING.LIB", "LICENSE"):
        shutil.copyfile(Path("bubblewrap") / name, target / ("bubblewrap-" + name))
    shutil.copyfile("mesa/docs/license.rst", target / "mesa.rst")
    shutil.copytree("mesa/licenses", target / "mesa")
    films(target)
    if "LUMO_WPE_PLATFORM" in os.environ:
        local_webkit(target)
    if os.environ.get("LUMO_WEB_GPU") == "window":
        (target / "PRIVATE-GRAPHICS.txt").write_text(
            "Private development build for this TV only.\n"
            "The owner supplied the ARM Mali driver in gpu/libMali.so. "
            "No redistribution rights are granted. Keep the payload private.\n"
            "The matching loader and system libraries stay on the TV.\n",
            encoding="ascii",
        )
    print(f"Collected {len(list(target.rglob('*')))} third-party notices and folders.")


if __name__ == "__main__":
    collect(Path(sys.argv[1]))
