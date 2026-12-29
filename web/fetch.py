#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Extract pinned public ARM packages in a private build tree. Never install a package."""
import concurrent.futures
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
LOCKS = ("dependencies.lock", "movie/inputs.lock")
BASE = "https://deb.debian.org/debian/"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fetch(lock):
    sha256, name = lock.split()
    if not re.fullmatch(r"[a-f0-9]{64}", sha256) or not re.fullmatch(
        r"pool/main/[A-Za-z0-9+./~_-]+", name
    ) or ".." in name:
        raise ValueError("bad dependency receipt")
    target = Path("downloads", Path(name).name)
    if not target.is_file() or digest(target) != sha256:
        pending = target.with_suffix(".partial")
        subprocess.run([
            "curl", "-qfsSL", "--proto", "=https", "--max-time", "150",
            "--retry", "2", BASE + name, "-o", pending,
        ], check=True)
        if digest(pending) != sha256:
            raise ValueError("wrong SHA-256 for " + target.name)
        pending.replace(target)
    return target


def unpack(path):
    if path.suffix == ".deb":
        dest = Path("sysroot")
        dest.mkdir(exist_ok=True)
        with subprocess.Popen(["bsdtar", "-xOf", path, "data.tar.*"], stdout=subprocess.PIPE) as part:
            subprocess.run([
                "bsdtar", "-xf", "-", "-C", dest, "--no-same-owner", "--no-same-permissions",
                "--exclude=./usr/share/man",
            ], stdin=part.stdout, check=True)
            if part.wait():
                raise RuntimeError("could not read " + path.name)
    else:
        dest = Path(path.name.split("_", 1)[0])
        if dest.name not in ("mesa", "bubblewrap", "ffmpeg"):
            raise ValueError("unexpected source")
        dest.mkdir(exist_ok=True)
        subprocess.run(["bsdtar", "-xf", path, "-C", dest,
                        "--strip-components", "1", "--no-same-owner", "--no-same-permissions"], check=True)


if __name__ == "__main__":
    scratch = Path(os.environ["TMPDIR"]).resolve()
    if scratch.parent != Path("/var/tmp") or not Path.cwd().is_relative_to(scratch):
        sys.exit("Use a private /var/tmp build directory.")
    os.umask(0o022)
    Path("downloads").mkdir(exist_ok=True)
    lines = [line for lock in LOCKS for line in (HERE / lock).read_text().splitlines()
             if line and not line.startswith("#")]
    if len({Path(line.split()[1]).name for line in lines}) != len(lines):
        sys.exit("Duplicate file name in the lists of packages")
    with concurrent.futures.ThreadPoolExecutor(5) as pool:
        for path in pool.map(fetch, lines):
            unpack(path)
    print(f"Verified and unpacked {len(lines)} pinned inputs.")
