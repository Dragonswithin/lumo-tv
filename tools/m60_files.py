#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Build or check one M60-D1 userspace file on a Linux PC, entirely offline."""
import argparse
from dataclasses import dataclass
from hashlib import sha256
import os
from pathlib import Path
import stat


@dataclass(frozen=True)
class Change:
    filename: str
    size: int
    original: str
    changed: str
    edits: tuple[tuple[int, bytes], ...]
    differences: int


# These are digests of files shared by the release. No device data is needed.
CHANGES = {
    "settings": Change(
        "AHomeBackgroundH.bin", 608,
        "9268910f92da0b0f5aa3688d159bbdc723ffa2eeee98e412f2a94ff86505f3ca",
        "e583d3d41f189949a7ee07137db25199eb26b6d53005ff8e50eddcc7aec9b038",
        tuple((offset, b"\x01") for offset in (32, 44, 148, 292)), 4,
    ),
    "storage": Change(
        "storaged-launcher.sh", 515,
        "dcfe4439c35d861c93b7b9c8d5686875070772456f1aae2bf1a1803a00c41b25",
        "795f3afe3c3cf99a699b07a55bb23238c8146a5e85111a57177c82847c9511dd",
        ((362, b'      p=$!; sleep 5; wait "$p"\n'
               b'      while test -d /proc/$p;do sleep 5; done\n'),), 55,
    ),
}


def read_file(path: Path, size: int) -> bytes:
    """Bound reads and reject a symlink, FIFO, special file or wrong size."""
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size != size:
        raise ValueError(f"Expected a regular {size}-byte file")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        if not os.path.samestat(info, os.fstat(fd)):
            raise ValueError("File changed during open")
        data = stream.read(size + 1)
    if len(data) != size:
        raise ValueError("File changed during read")
    return data


def verify(data: bytes, change: Change, version: str) -> None:
    expected = {"original": change.original, "changed": change.changed}[version]
    if len(data) != change.size or sha256(data).hexdigest() != expected:
        raise ValueError(f"Expected the exact {version} {change.filename} for 11.0.120.1-1")


def transform(data: bytes, change: Change) -> bytes:
    verify(data, change, "original")
    result = bytearray(data)
    for start, replacement in change.edits:
        result[start:start + len(replacement)] = replacement
    result = bytes(result)
    verify(result, change, "changed")
    if sum(x != y for x, y in zip(data, result)) != change.differences:
        raise ValueError("Unexpected number of changed bytes")
    return result


def prepare(source: Path, destination: Path, change: Change) -> None:
    data = transform(read_file(source, change.size), change)
    # O_EXCL refuses existing files, links and in-place replacement.
    fd = os.open(destination, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    identity = os.fstat(fd)
    try:
        with os.fdopen(fd, "wb") as file:
            file.write(data)
            file.flush()
            os.fsync(file.fileno())
        if read_file(destination, change.size) != data:
            raise ValueError("Readback differs from the prepared bytes")
    except BaseException:
        try:
            if os.path.samestat(identity, destination.lstat()):
                destination.unlink()
        except FileNotFoundError:
            pass
        raise


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    edit = actions.add_parser("prepare", help="write a new local copy, leaving the input intact")
    check = actions.add_parser("check", help="verify a local original or independently saved readback")
    for cmd in (edit, check):
        cmd.add_argument("change", choices=tuple(CHANGES))
    edit.add_argument("source", type=Path)
    edit.add_argument("destination", type=Path)
    check.add_argument("version", choices=("original", "changed"))
    check.add_argument("source", type=Path)
    args = parser.parse_args()
    change = CHANGES[args.change]
    try:
        if args.action == "prepare":
            prepare(args.source, args.destination, change)
            print(f"Created a private local copy. {change.differences} byte positions changed.")
            version = "changed"
        else:
            version = args.version
            verify(read_file(args.source, change.size), change, version)
    except (OSError, ValueError) as exc:
        parser.exit(1, f"Stopped. {exc}\n")
    digest = change.original if version == "original" else change.changed
    print(f"Verified {version} {change.filename} ({change.size} bytes)\nSHA-256 {digest}")


if __name__ == "__main__":
    main()
