#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Bind one disposable gst/trial.sh controller to one reviewed offline package.

After staging the trial, pass the fresh source copy containing web/ and line/,
the trial output directory, its app ID and an independently reviewed package
SHA-256. Compile that copy with LUMO_WEB_RECEIPT pointing to the trial's
engine.json. Use an empty app store in a disconnected guest. Discard the copy
and the controller after the run. Never derive approval from the sum file.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import stat
from tempfile import TemporaryDirectory

PACKAGE = "07cb16f20adfc03363c15868eaa334a41300aa189c0c25f84e4318e6e1ab515c"
HEADER = 192 << 10
APPS = ("film-lab", "litefin")
SINKS = ("/gstreamer-1.0/libgstlumolab.so", "/gstreamer-1.0/libgstlumomedia.so")


def scratch():
    folder = Path(os.environ["TMPDIR"])
    if (folder.parent != Path("/var/tmp") or not folder.name.startswith("project-step.")
            or folder.resolve(strict=True) != folder or folder.stat().st_uid != os.getuid()
            or stat.S_IMODE(folder.stat().st_mode) != 0o700):
        raise SystemExit("Use private project_step scratch")
    return folder


def read(path, limit):
    if not path.is_relative_to(scratch()) or path.resolve(strict=True) != path:
        raise SystemExit("Expected a private copy in scratch")
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or info.st_uid != os.getuid() or not 0 < info.st_size <= limit):
        raise SystemExit("Expected a bounded regular copy")
    return path.read_bytes()


def bind(root, stage, app, approved):
    source = root.absolute() / "web/src/package.rs"
    stage = stage.absolute()
    original = read(source, HEADER)
    anchor = '        let digest = read_small(&dir.join("digest"))?;'
    if sha256(original).hexdigest() != PACKAGE or original.decode().count(anchor) != 1:
        raise SystemExit("Expected a fresh controller source copy")
    body = read(stage / "fixture.lwa", (12 << 20) + HEADER + 1)
    end = body.find(b"\n")
    if (sha256(body).hexdigest() != approved or not 0 < end <= HEADER
            or read(stage / "sum", 65) != (approved + "\n").encode()):
        raise SystemExit("Expected the reviewed package and matching sum")
    header = json.loads(body[:end])
    if (app not in APPS or header.get("id") != app or header.get("format") != 1
            or header.get("online") is not False or "remember" in header):
        raise SystemExit("Expected an offline guest fixture")
    receipt = read(stage / "engine.json", HEADER)
    engine = json.loads(receipt)
    if (engine.get("viewer") != 3
            or sum(row[0].endswith(SINKS) for row in engine["files"]) != 1):
        raise SystemExit("Expected a guest media receipt")

    # Reuse the very digest verified against receipt and assets below this
    # guard. No second read, sandbox input or change to the receipt format.
    guard = f'''
        require(
            id == "{app}" && !app.online && app.remember.is_none()
                && digest.as_slice() == b"{approved}"
                && hash(RELEASE) == "{sha256(receipt).hexdigest()}",
            "unreviewed guest movie fixture",
        )?;'''
    with TemporaryDirectory(dir=source.parent) as tmp:
        result = Path(tmp) / source.name
        result.write_text(original.decode().replace(anchor, anchor + guard))
        result.replace(source)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("controller", type=Path)
    parser.add_argument("stage", type=Path)
    parser.add_argument("app", choices=APPS)
    parser.add_argument("approved_sha256")
    args = parser.parse_args()
    try:
        bind(args.controller, args.stage, args.app, args.approved_sha256)
    except (OSError, ValueError, TypeError, AttributeError, IndexError, KeyError):
        parser.error("Invalid private fixture inputs")
