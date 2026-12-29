#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Audit these historical pins against local Debian archive metadata, offline."""
import argparse
import hashlib
import lzma
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent


def archive(path, sha):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != sha:
            raise ValueError("different snapshot " + path.name)


def paragraphs(path):
    with lzma.open(path, "rt", encoding="utf-8") as stream:
        lines = []
        for line in stream:
            if line == "\n":
                yield "".join(lines)
                lines.clear()
            else:
                lines.append(line)
        if lines:
            yield "".join(lines)


def verify(folder, keyring):
    lock = (HERE / "inputs.lock").read_text()
    pins = dict(re.findall(r"^# (\S+) ([0-9a-f]{64})$", lock, re.M))
    signers = set(re.findall(r"^# ([0-9A-F]{40})$", lock, re.M))
    release = folder / "InRelease"
    archive(release, pins.pop("InRelease"))
    status = subprocess.check_output(["gpgv", "--keyring", keyring.resolve(strict=True),
                                     "--status-fd", "1", release], text=True)
    valid = {line.split()[-1] for line in status.splitlines() if line.startswith("[GNUPG:] VALIDSIG ")}
    if not signers or valid != signers:
        raise ValueError("different archive signers")
    for name, sha in pins.items():
        if not re.search(rf"^ +{sha} +[0-9]+ +{re.escape(name)}$", release.read_text(), re.M):
            raise ValueError("missing signed index " + name)
        archive(folder / Path(name).name, sha)

    sdk = (HERE.parents[2] / "dependencies.lock").read_text()
    lines = lock.splitlines() + [row for row in sdk.splitlines() if "/libgstreamer" in row]
    remaining = {path: sha for sha, path in
                 (row.split() for row in lines if row and not row.startswith("#"))}
    for entry in paragraphs(folder / "Packages.xz"):
        path = re.search(r"^Filename: (\S+)$", entry, re.M).group(1)
        if path in remaining:
            if f"\nSHA256: {remaining[path]}\n" not in entry or "\nArchitecture: armhf\n" not in entry:
                raise ValueError("wrong binary pin " + path)
            del remaining[path]
    for entry in paragraphs(folder / "Sources.xz"):
        if not entry.startswith("Package: ffmpeg\n"):
            continue
        directory = re.search(r"^Directory: (\S+)$", entry, re.M).group(1)
        for sha, file in re.findall(r"^ ([a-f0-9]{64}) \d+ (\S+)$", entry, re.M):
            path = directory + "/" + file
            if remaining.get(path) == sha:
                del remaining[path]
    if remaining:
        raise ValueError("missing signed pins " + repr(remaining.keys()))
    print("Verified archive signatures, both index hashes and all media inputs.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("metadata", type=Path, help="directory with InRelease, Packages.xz, Sources.xz")
    parser.add_argument("keyring", type=Path, help="trusted Debian archive keyring")
    options = parser.parse_args()
    verify(options.metadata, options.keyring)
