#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check an owner-signed USB package against the saved first reader, offline."""
import argparse
from hashlib import sha256
import os
from pathlib import Path
import sys
import tarfile
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import distribute
import release

# first/src/package.rs counts the whole file, including this header.
MAGIC = b"Lumo restore 1\n\0"
KEY = b"Lumo owner key\n\0"
MAX_FILE = 64 << 20
NAME = "lumo-restore.bin"
# The reproducible ARM executable from be79f5e, before the owner trailer.
# Its ustar reader accepts the constrained regular names and directories
# used by the new inventory. It predates the explicit reader identifier.
ORIGINAL = "790d5e7cc1883cbc3ec42da317b6a828e2de67df638fcb770dbb602c9aac161e"
READER = b"Lumo restore inventory 1\n"


def check(reader, archive, package):
    """A transfer never executes code from the package or the owner's backup."""
    saved = release.read(reader, MAX_FILE)
    code, trailer = saved[:-48], saved[-48:]
    release.require(code.startswith(b"\x7fELF\x01\x01") and code[18:20] == b"\x28\0"
                    and trailer.startswith(KEY), "need the saved ARM restore reader")
    release.require(sha256(code).hexdigest() == ORIGINAL or READER in code,
                    "unknown restore reader, cannot confirm this drive")
    contents = release.read(package, MAX_FILE)
    end = len(MAGIC) + distribute.PROOF
    release.require(contents.startswith(MAGIC) and len(contents) > end, "invalid restore header")
    raw = contents[end:]
    release.require(raw == release.read(archive, MAX_FILE - end), "drive does not match the archive")
    # Verify with the public key appended to the saved reader. Never
    # accept a key supplied by the drive or derive trust from its label.
    distribute.verify_signature(MAGIC + raw, contents[len(MAGIC):end], trailer[len(KEY):].hex())
    info, _ = release.contents(raw)
    return contents, info["version"]


def write(folder, data):
    """Leave the existing drive intact if verification or the copy fails."""
    release.require(folder.is_dir() and not folder.is_symlink(), "need a mounted drive folder")
    dest = folder / NAME
    release.require(not os.path.lexists(dest) or (dest.is_file() and not dest.is_symlink()),
                    "unexpected restore destination")
    fd, temp = tempfile.mkstemp(dir=folder, prefix=".lumo-drive-")
    temp = Path(temp)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        release.require(release.read(temp, MAX_FILE, single=True) == data, "drive readback failed")
        os.replace(temp, dest)
        directory = os.open(folder, os.O_DIRECTORY | os.O_RDONLY | os.O_NOFOLLOW)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)
        release.require(release.read(dest, MAX_FILE, single=True) == data, "drive readback changed")
    finally:
        temp.unlink(missing_ok=True)


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    for name in ("reader", "archive", "package", "folder"):
        arg.add_argument(name, type=Path)
    args = arg.parse_args()
    data, version = check(args.reader, args.archive, args.package)
    write(args.folder, data)
    print(f"Verified release {version} on the drive against the saved restore reader.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, OverflowError, tarfile.TarError) as error:
        raise SystemExit(f"Restore drive refused: {error}") from None
