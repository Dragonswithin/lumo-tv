#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare and verify the same first installation for SSH and a mounted drive.

The signing machine handles the private key separately. Never take the
trusted public key or the release number from the package being checked.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release

MAGIC = b"LUMO-TV/M60-D1/11.0.120.1-1/first\0\x01"
HEADER = len(MAGIC) + 8
PROOF = 64
MESSAGE = HEADER + release.MAX_RELEASE
# RFC 8410 SubjectPublicKeyInfo prefix for the raw Ed25519 public key.
ED25519 = bytes.fromhex("302a300506032b6570032100")


def header(number):
    release.require(re.fullmatch("[1-9][0-9]{0,19}", number) and int(number) < 2**64,
                    "invalid release number")
    return MAGIC + int(number).to_bytes(8, "big")


def inspect(message, number):
    release.require(message.startswith(header(number)), "wrong product, layout or release number")
    return release.contents(message[HEADER:], reversible=True)


def verify_signature(message, proof, key):
    release.require(re.fullmatch("[a-fA-F0-9]{64}", key) and int(key, 16),
                    "expected the trusted 32-byte Ed25519 public key in hex")
    release.require(len(proof) == PROOF, "missing Ed25519 signature")
    # OpenSSL needs seekable files for a single Ed25519 verification.
    # Pass only our snapshots, even if a removable file changes meanwhile.
    handles = []
    try:
        names = []
        for data in (ED25519 + bytes.fromhex(key), proof, message):
            fd = os.memfd_create("lumo-delivery")
            handles.append(fd)
            release.require(os.write(fd, data) == len(data), "short verification input")
            names.append(f"/proc/self/fd/{fd}")
        result = subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-pubin", "-inkey", names[0],
             "-keyform", "DER", "-rawin", "-sigfile", names[1], "-in", names[2]],
            pass_fds=handles, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=False,
        )
        release.require(result.returncode == 0, "signature verification failed")
    finally:
        for fd in handles:
            os.close(fd)


def verify(message, proof, key, number):
    verify_signature(message, proof, key)
    return inspect(message, number)


def save(output, data, mode=0o600):
    """Never overwrite an earlier request, verified package or trusted starter."""
    with output.open("xb") as dest:
        try:
            os.fchmod(dest.fileno(), mode)
            dest.write(data)
            dest.flush()
            os.fsync(dest.fileno())
        except BaseException:
            output.unlink()
            raise


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    commands = arg.add_subparsers(dest="command", required=True)
    request = commands.add_parser("request", help="check a public archive and prepare bytes for signing")
    request.add_argument("archive", type=Path)
    request.add_argument("output", type=Path)
    finish = commands.add_parser("finish", help="check the detached signature and seal the package")
    finish.add_argument("message", type=Path)
    finish.add_argument("signature", type=Path)
    finish.add_argument("output", type=Path)
    check = commands.add_parser("verify", help="authenticate a delivery and optionally extract the starter")
    check.add_argument("package", type=Path)
    check.add_argument("--starter", type=Path)
    check.add_argument("--version-only", action="store_true")
    for command in (request, finish, check):
        command.add_argument("--number", required=True, help="expected release sequence number")
    for command in (finish, check):
        command.add_argument("--key", required=True, help="independently authenticated public key in hex")
    args = arg.parse_args()
    os.umask(0o077)
    if args.command == "request":
        message = header(args.number) + release.read(args.archive, release.MAX_RELEASE)
        info, _ = inspect(message, args.number)
        save(args.output, message)
    elif args.command == "finish":
        message = release.read(args.message, MESSAGE)
        proof = release.read(args.signature, PROOF)
        info, _ = verify(message, proof, args.key, args.number)
        save(args.output, message + proof)
    else:
        data = release.read(args.package, MESSAGE + PROOF)
        info, files = verify(data[:-PROOF], data[-PROOF:], args.key, args.number)
        if args.starter:
            save(args.starter, files["bin/lumo-start"], 0o700)
        if args.version_only:
            print(info["version"])
            return
    print(json.dumps(dict(info, number=int(args.number)), indent=2, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, tarfile.TarError) as error:
        sys.exit(f"lumo distribution: {error}")
