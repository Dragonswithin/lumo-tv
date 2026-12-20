# SPDX-License-Identifier: GPL-2.0-or-later
"""Keep one small set of named lab components. Never export a card or test image."""

import argparse
import hashlib
import shutil
import tempfile
from pathlib import Path

FILES = {
    "u-boot-spl.bin": 6144, "u-boot.img": 512 * 1024, "board.dtb": 65536,
    "controller.bin": 65536, "receiver.bin": 4096, "m60.itb": 0x3000 * 512, "m60-phone": 256 * 1024,
    "libslirp.so.0": 512 * 1024, "browser": 3 * 1024 * 1024, "QuickJS-LICENSE": 16384,
}
ROOT = Path(__file__).resolve().parent.parent
SUMS = "SHA256SUMS"


def verify(directory):
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError("Run make build in a clean checkout")
    manifest = ""
    for name, limit in FILES.items():
        path = directory / name
        if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
            raise ValueError(f"Invalid lab component {name}")
        manifest += f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {name}\n"
    sums = directory / SUMS
    if sums.is_symlink() or not sums.is_file() or sums.stat().st_size > 2048 or sums.read_text() != manifest:
        raise ValueError("Lab components do not match. Run make build.")
    print("Verified boot components, app runtime and private phone helper.")


def install(source):
    if b"LUMO disposable pairing fixture" in (source / "init").read_bytes():
        raise ValueError("A pairing fixture cannot be installed")
    output = ROOT / "build" / "m60"
    if output.parent.is_symlink() or output.is_symlink():
        raise ValueError("Use a regular build directory")
    output.mkdir(parents=True, exist_ok=True, mode=0o700)
    for name in (*FILES, SUMS):
        target = output / name
        if target.is_symlink() or (target.exists() and not target.is_file()):
            raise ValueError(f"Expected a regular file for {name}")
    # The manifest moves last. An interrupted update cannot silently mix builds.
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        for name in (*FILES, SUMS):
            copy = Path(tmp) / name
            shutil.copyfile(source / name, copy)
            copy.chmod(0o400)
            copy.replace(output / name)
    verify(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--install", action="store_true")
    args = parser.parse_args()
    verify(args.directory)
    if args.install:
        install(args.directory)
