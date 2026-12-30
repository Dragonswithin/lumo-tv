#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Makes home/empty.bin, the empty file system that src/home.rs writes into a new Home.

Usage: python3 -BI home/make.py OUT [--check]

Nothing on the TV can create ext4. So mke2fs runs here once, on a sparse file in a
temporary folder, and only the parts that aren't zero are kept: "LUMOHOM1", then for
each part its place and its length as little-endian u32 and its bytes. --check compares
OUT with a new one instead of writing it. The identifiers and times are fixed, so the same
version of mke2fs gives the same file.

The features are ones that Linux 3.10 can write. mke2fs marks the inode tables as clean,
since a preallocated file already reads as zeros. 4% stays reserved. `place` gives that
part to the desktop's user, so a page in the browser can't fill the space for documents.
"""
import os
import pathlib
import struct
import subprocess
import sys
import tempfile

SIZE = 512 << 20
BLOCK = 4096
GAP = 32  # Shorter runs of zeros stay inside a part. A new part costs eight bytes.
FEATURES = ("none,has_journal,ext_attr,dir_index,filetype,extent,flex_bg,sparse_super,"
            "large_file,dir_nlink,extra_isize")
NAME = "4c756d6f-2044-4573-6b74-6f7020486f6d"


def parts(block, base):
    at = 0
    while at < len(block):
        while at < len(block) and not block[at]:
            at += 1
        if at == len(block):
            return
        end = at
        zeros = 0
        for i in range(at, len(block)):
            zeros = 0 if block[i] else zeros + 1
            if not zeros:
                end = i + 1
            elif zeros > GAP:
                break
        yield base + at, block[at:end]
        at = end


def make():
    with tempfile.TemporaryDirectory() as folder:
        disk = pathlib.Path(folder, "home.ext4")
        with open(disk, "wb") as out:
            out.truncate(SIZE)
        # No choice of this computer's own mke2fs.conf may get in.
        config = pathlib.Path(folder, "mke2fs.conf")
        config.write_text("[defaults]\n[fs_types]\n\text4 = {\n\t\tblocksize = 4096\n\t}\n")
        subprocess.run(
            ["mke2fs", "-q", "-F", "-t", "ext4", "-O", FEATURES, "-b", str(BLOCK), "-I", "256",
             "-i", "16384", "-J", "size=16", "-m", "4", "-U", NAME, "-L", "Home",
             "-E", f"root_owner=0:0,hash_seed={NAME},lazy_itable_init=0,lazy_journal_init=0,nodiscard",
             str(disk)],
            check=True, env={"PATH": os.environ["PATH"], "SOURCE_DATE_EPOCH": "1767225600",
                             "MKE2FS_CONFIG": str(config)})
        found = bytearray(b"LUMOHOM1")
        with open(disk, "rb") as data:
            for base in range(0, SIZE, BLOCK):
                block = data.read(BLOCK)
                if any(block):
                    for at, run in parts(block, base):
                        found += struct.pack("<II", at, len(run)) + run
        return bytes(found)


def main():
    out = pathlib.Path(sys.argv[1])
    made = make()
    if sys.argv[2:] == ["--check"]:
        if out.read_bytes() != made:
            sys.exit(f"{out} differs from what this mke2fs makes.")
    else:
        out.write_bytes(made)
    print(f"{len(made)} bytes")


if __name__ == "__main__":
    main()
