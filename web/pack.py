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


def named(text):
    """The same rule as valid_title in line/src/web.rs."""
    return (1 <= len(text) <= 32 and text == text.strip()
            and all(c.isalnum() or c in " ._+-()" for c in text))


def service(site):
    """The same rule as service_host in line/src/web.rs."""
    label = "[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?"
    return len(site) <= 200 and re.fullmatch(
        rf"https://({label}\.)+(?=[a-z]){label}/[a-zA-Z0-9._~!$&'()*+,;=:@%/-]*", site) is not None


def package(root, app, title, online=False, *, remember=None, opens=None, publisher=None,
            version=None, experimental=False, license=None, source=None):
    if not re.fullmatch("[a-z][a-z0-9-]{0,31}", app) or app == "screen":
        raise ValueError("invalid app ID")
    if not named(title):
        raise ValueError("invalid title")
    if publisher is not None and not named(publisher):
        raise ValueError("invalid publisher")
    if version is not None and not re.fullmatch(r"[a-zA-Z0-9._+-]{1,24}", version):
        raise ValueError("invalid version")
    if license is not None and not named(license):
        raise ValueError("invalid license")
    if source is not None and not service(source):
        raise ValueError("invalid address of the source")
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
    if opens is not None:
        if not online or remember is not None or not service(opens):
            raise ValueError("a service needs --online and a plain https address")
        fields["opens"] = opens
    # Without them the package stays byte for byte as it was before these fields.
    for name, value in (("publisher", publisher), ("version", version),
                        ("experimental", experimental or None), ("license", license), ("source", source)):
        if value is not None:
            fields[name] = value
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
    parser.add_argument("--opens", metavar="ADDRESS",
                        help="show this website, such as https://tv.example.org/live. The app's own page is "
                             "for a service that can't be reached")
    parser.add_argument("--publisher", help="who made the app, shown on the TV before it is installed")
    parser.add_argument("--version", help="the publisher's version, shown on the TV")
    parser.add_argument("--experimental", action="store_true", help="say on the TV that the app is a trial")
    parser.add_argument("--license", help="the short name of the app's license, such as MPL-2.0")
    parser.add_argument("--source", metavar="ADDRESS", help="where the app's source is, with https")
    parser.add_argument("directory", type=Path)
    parser.add_argument("app_id")
    parser.add_argument("title")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.output.resolve().is_relative_to(args.directory.resolve()):
        parser.error("write the package outside the source directory")
    try:
        data = package(args.directory, args.app_id, args.title, args.online,
                       opens=args.opens, publisher=args.publisher, version=args.version,
                       experimental=args.experimental, license=args.license, source=args.source)
        publish(args.output, data)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(digest(data))


if __name__ == "__main__":
    main()
