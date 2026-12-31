#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Make the file for `lumo-start parts` from the owner's own saved copy of the TV.

SAVED has the folders `system` and `data` of that copy. OUT is new and gets the files that
`start/src/parts.rs` lists, each checked against its size and SHA-256 sum. OUT has the maker's
files in it: keep it private, and never put it into Git or a release. So OUT may not be inside
a Git repository.

usage: streaming_parts.py SAVED OUT [--without-films]

The browser's image has a signed program of the maker in it, for Apple's protection, and the
list has two more, for Widevine and PlayReady. So OUT is for the TV that it came from and never
for a guest. --without-films leaves out the two and the libraries for protected films, but not
the image.
"""
import hashlib
import re
import sys
from pathlib import Path


def listed():
    text = (Path(__file__).resolve().parent.parent / "start/src/parts.rs").read_text()
    entry = r'path: "([^"]+)",\s*size: (\d+),\s*sha256: "([0-9a-f]{64})"'
    return re.findall(entry, text)


def main():
    films = sys.argv[3:] != ["--without-films"]
    if len(sys.argv) != (3 if films else 4):
        sys.exit(__doc__)
    saved, out = Path(sys.argv[1]), Path(sys.argv[2]).resolve()
    if any((folder / ".git").exists() for folder in out.parents):
        sys.exit("The file has the maker's files in it, so it does not go into a repository.")
    parts = []
    for path, size, sha256 in listed():
        if not films and re.search(r"xtask|oemcrypto|playready|armor|gbus|llad|rmchannel|CPUComm|libUtility", path):
            continue
        data = (saved / path).read_bytes()
        if len(data) != int(size) or hashlib.sha256(data).hexdigest() != sha256:
            sys.exit(f"{path} is not the file of firmware 11.0.120.1-1.")
        parts.append((path, data))
    with open(out, "xb") as file:
        file.write(b"lumo-parts 1\n")
        for path, data in parts:
            file.write(f"{path} {len(data)}\n".encode() + data)
    print(f"{len(parts)} files, {out.stat().st_size} bytes: {out}")


if __name__ == "__main__":
    main()
