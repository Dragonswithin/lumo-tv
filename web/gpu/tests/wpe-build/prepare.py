#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Unpack the private WPE source build without installing any host packages."""
import argparse
import concurrent.futures
import os
from pathlib import Path
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
WEB = HERE.parents[2]
sys.path.insert(0, str(WEB))
import fetch

# The packages of the Web SDK. A new line there needs a look at what this build takes from it.
SDK = "f4a424abc3daee5d5acd901151f2f2227aaaa1769320e80e0485d416ff19a89e"
# Our changes to WebKit, in the order in which they are applied. Each file says what it does and why.
# The library in platform.sha256 was built with exactly these. Change all pins together.
PATCHES = {
    WEB / "movie/webkit.patch": "4e1aa6cf4f056b7b903b677f28a77b33662042fc1992f8b520fcc6fb5604bd3b",
    WEB / "movie/webkit-vision.patch": "748e89786068eb79f41e61cacf6f320e810c3b9195e9f27ea7d2b506b4ff2497",
    HERE / "webkit-network.patch": "2d8553a32b9160ce7d5b069e614790803ebf2efcb1761d85fc4c40a1a0b119ca",
    HERE / "webkit-loopback.patch": "c7627dac37fce1981d66034d5eaee0cd998a911b72133acbbddc05d36b4ca2ef",
    HERE / "webkit-timers.patch": "1375117363a3f47858af2cf4ef45059cb7341485617a038b67cfc72ce2f13182",
    HERE / "webkit-layers.patch": "cb5d471d7f922234a7b8ccf94c28e1d318ad0b3013e1d6c59be6a4d957399c8d",
    HERE / "webkit-supply.patch": "e8d143c67112a291625801257e08bb3cd543f1617ac0adaa505a18f87238da20",
    HERE / "webkit-filters.patch": "69ba81332e0a7c0848cc0b1a95fb8333480b93e74111b8d3fa6a1a6d4850a047",
    HERE / "webkit-gradients.patch": "d126a82ffd343bc5aa63df8daca195780cd09dc89fd53bae6bffc1ba92093af8",
    HERE / "webkit-webgl.patch": "fe4eb8d64d766fe1f87bf6f21c39fd05640e03b3c0c2a03a1ce64561c3b3d4c4",
}


def rows(path):
    return [line for line in path.read_text().splitlines() if line and not line.startswith("#")]


def prepare(archives, download, platform=False):
    work = Path.cwd()
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
            or stat.S_IMODE(scratch.stat().st_mode) != 0o700 or work.parent != scratch
            or not work.name.startswith("wpe-build.") or any(work.iterdir())):
        raise SystemExit("Use a fresh wpe-build directory in foreground scratch.")
    base = WEB / "dependencies.lock"
    if fetch.digest(base) != SDK:
        raise ValueError("Web SDK pins changed. Recheck the cross-build inputs.")
    for file, sha in PATCHES.items() if platform else ():
        if fetch.digest(file) != sha:
            raise ValueError(f"{file.name} changed. Check a new library before pinning both.")
    # Debian's Linux headers are architecture-independent. Leave the old
    # browser, its headers, data packages and regular graphics build out.
    arm = [r for r in rows(base) if (r.endswith("_armhf.deb") and "/wpewebkit/" not in r)
           or "/linux-libc-dev_" in r]
    arm.extend(rows(HERE / "arm.lock"))
    host = rows(HERE / "native.lock")
    sources = rows(HERE / "sources.lock")
    entries = sources + host + arm
    if len({Path(r.split()[1]).name for r in entries}) != len(entries):
        raise ValueError("ambiguous package name")
    Path("downloads").mkdir()

    def acquire(row):
        sha, name = row.split()
        if archives:
            file = archives / Path(name).name
            if file.exists():
                if not file.is_file() or fetch.digest(file) != sha:
                    raise ValueError("changed package " + file.name)
                return file
        if not download:
            raise ValueError("missing offline input " + Path(name).name)
        return fetch.fetch(row).resolve()

    with concurrent.futures.ThreadPoolExecutor(5) as pool:
        paths = dict(zip(entries, pool.map(acquire, entries), strict=True))
    for row in sources:
        archive = paths[row]
        opts = []
        if ".orig.tar." in archive.name:
            Path("webkit").mkdir()
            opts = ["-C", "webkit", "--strip-components=1"]
        subprocess.run(["bsdtar", "-xf", archive, "--no-same-owner", "--no-same-permissions",
                        *opts], check=True)
    # This Debian packaging fix keeps optional GStreamer modules optional.
    # The other distro patches concern unrelated CPU architectures.
    with Path("debian/patches/find-gstreamer.patch").open("rb") as patch:
        subprocess.run(["patch", "--batch", "-p1", "--fuzz=0"], cwd="webkit", stdin=patch, check=True)
    if platform:
        for file in PATCHES:
            with file.open("rb") as patch:
                subprocess.run(["patch", "--batch", "-p1", "--fuzz=0", "--no-backup-if-mismatch"],
                               cwd="webkit", stdin=patch, check=True)
    else:
        subprocess.run([sys.executable, "-BI", HERE.parent / "gst/external.py", "webkit"], check=True)
    Path("host").mkdir()
    os.chdir("host")
    for entry in host:
        fetch.unpack(paths[entry])
    os.chdir(work)
    for entry in arm:
        fetch.unpack(paths[entry])
    Path("sysroot/lib").symlink_to("usr/lib")
    print(f"Verified {len(sources)} source archives and {len(host) + len(arm)} package inputs.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--fetch", action="store_true", help="allow pinned Debian HTTPS downloads")
    parser.add_argument("--platform", action="store_true", help="build the Web Engine library with our patches")
    options = parser.parse_args()
    archives = os.environ.get("LUMO_WPE_ARCHIVES")
    prepare(Path(archives).resolve(strict=True) if archives else None, options.fetch, options.platform)
