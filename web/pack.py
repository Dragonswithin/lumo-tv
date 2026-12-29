#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Pack one reviewed web app. Supply the directory containing index.html."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat


def digest(data):
    return hashlib.sha256(data).hexdigest()


def files(root):
    count = 0
    size = 0
    if root.is_symlink() or not root.is_dir():
        raise ValueError("expected a directory of web assets")
    for path in sorted(root.rglob("*")):
        name = path.relative_to(root).as_posix()
        mode = path.lstat().st_mode
        if not re.fullmatch(r"[a-zA-Z0-9_@/+.-]{1,220}", name) or ".." in name or name.count("/") >= 32:
            raise ValueError("unsupported asset name")
        if stat.S_ISDIR(mode):
            continue
        if not stat.S_ISREG(mode):
            raise ValueError("only regular files can be packed")
        with path.open("rb") as source:
            content = source.read((8 << 20) + 1)
        if content.startswith(b"\x7fELF"):
            raise ValueError("only web assets belong in an app")
        count += 1
        size += len(content)
        if len(content) > 8 << 20 or size > 12 << 20 or count > 768:
            raise ValueError("app exceeds the TV's limits")
        yield name, content


def package(root, app, title, online=False, *, remember=None):
    if not re.fullmatch("[a-z][a-z0-9-]{0,31}", app) or app == "screen":
        raise ValueError("invalid app ID")
    if not (1 <= len(title) <= 32 and title == title.strip()
            and all(c.isalnum() or c in " ._+-()" for c in title)):
        raise ValueError("invalid title")
    index = []
    payload = bytearray()
    for name, content in files(root):
        index.append([name, len(content), False, digest(content)])
        payload.extend(content)
    if not any(name == "index.html" and length for name, length, *_ in index):
        raise ValueError("the app needs a nonempty index.html")
    fields = dict(format=1, id=app, title=title, online=online, files=index)
    if remember is not None:
        if not online or app not in ("litefin", "immich-lite"):
            raise ValueError("only configured online trials can retain a login")
        fields["remember"] = remember
    header = json.dumps(fields, separators=(",", ":"), ensure_ascii=False).encode()
    if len(header) > 192 << 10:
        raise ValueError("package header too large")
    return header + b"\n" + payload


def publish(path, data):
    """Write a new owner-only package without replacing a previous export."""
    with path.open("xb") as out:
        try:
            os.fchmod(out.fileno(), 0o600)
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        except BaseException:
            path.unlink(missing_ok=True)
            raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--online", action="store_true", help="permit WebKit network requests for this app")
    parser.add_argument("directory", type=Path)
    parser.add_argument("app_id")
    parser.add_argument("title")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.output.resolve().is_relative_to(args.directory.resolve()):
        parser.error("write the package outside the source directory")
    try:
        data = package(args.directory, args.app_id, args.title, args.online)
        publish(args.output, data)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(digest(data))


if __name__ == "__main__":
    main()
