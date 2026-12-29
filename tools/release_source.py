#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Reproducible source for the reversible installation on the M60-D1.

Only export a reviewed Git tree. Do not walk a developer's working
directory to decide what is eligible to ship.
"""
import gzip
import hashlib
import io
from pathlib import Path
import re
import subprocess
import tarfile

CRATES = {"start", "first", "base", "net", "phone", "cast", "line", "manager", "home", "home/wait"}
INSTALLER = {"install.sh", "distribute.py", "release.py", "withdrawn.txt"}
FIXED = {
    "LICENSE", "NOTICE.md", "docs/release.md",
    "tools/base.sh", "tools/armcc.sh", "tools/sources.py", "tools/sources.lock",
    "tools/fallback.lock", "tools/base-fonts.lock", "tools/base-vendor.sha256",
    "tools/release_source.py", "tools/release_notices.py", "tools/release_assets.py",
    "base/fonts.py", "base/build.rs", "cast/build.rs", "cast/codec.c",
    "line/src/cast/h264/limits.json", "line/words/menu.txt", "line/words/places.txt",
    "home/src/settings/m60-d1.txt", "phone/src/settings/m60-d1.txt",
    "home/build.rs", "home/fonts.py", "home/fallback/account.c", "home/fallback/build.sh",
    "home/fallback/localoptions.h", "start/tree.sh", "start/alone.sh", "start/restore.py",
} | {"start/" + name for name in INSTALLER} | {
    crate + "/Cargo.toml" for crate in CRATES
} | {crate + "/Cargo.lock" for crate in CRATES - {"home/wait"}}
INDEX = "SOURCE.sha256"
MAX_FILE = 2 << 20
MAX_SOURCE = 32 << 20


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def checksums(files):
    return "".join(f"{sha(files[name])}  {name}\n" for name in sorted(files)).encode("ascii")


def packed(folder, files):
    """Fix every timestamp, owner, permission and path prefix."""
    result = io.BytesIO()
    with gzip.GzipFile(fileobj=result, mode="wb", compresslevel=6, mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|", format=tarfile.USTAR_FORMAT) as archive:
            for name, data in sorted(files.items()):
                require(safe(name), "unsafe archive member")
                info = tarfile.TarInfo(f"{folder}/{name}")
                info.mode = 0o755 if name.endswith(".sh") else 0o644
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
    return result.getvalue()


def safe(name):
    return all(re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_+.-]*", part) for part in name.split("/"))


def selected(name):
    crate, sep, inner = name.partition("/src/")
    return name in FIXED or (sep and crate in CRATES and inner.endswith(".rs") and safe(name))


def check(files):
    require(FIXED <= files.keys(), "missing build input")
    for crate in CRATES:
        require(any(f.startswith(f"{crate}/src/") for f in files), "missing Rust sources")
    require(sum(map(len, files.values())) <= MAX_SOURCE, "source too large")
    for name, data in files.items():
        require(selected(name) and 0 < len(data) <= MAX_FILE, "unreviewed file or size")
        text = data.decode("utf-8")
        require("\0" not in text and not re.search(r"(?m)^-----BEGIN .*PRIVATE KEY-----", text),
                "unexpected binary or private key in source")


def exported(tree):
    """Read raw Git blobs, ignoring local filters, staged changes and untracked files."""
    def git(*args, data=None):
        return subprocess.check_output(["git", "--no-replace-objects", *args], input=data)

    require(re.fullmatch(r"(?:[0-9a-f]{40}|[0-9a-f]{64})", tree), "supply a full reviewed Git tree ID")
    require(git("cat-file", "-t", tree) == b"tree\n", "a Git tree is required")
    wanted = {}
    size = 0
    for line in git("ls-tree", "-rlz", tree).split(b"\0")[:-1]:
        fields, raw = line.split(b"\t", 1)
        name = raw.decode("utf-8")
        if selected(name):
            mode, kind, oid, length = fields.split()
            require(mode in {b"100644", b"100755"} and kind == b"blob", "linked or non-file source")
            size += int(length)
            require(size <= MAX_SOURCE and name not in wanted, "large or duplicate source")
            wanted[name] = oid
    blobs = io.BytesIO(git("cat-file", "--batch", data=b"".join(oid + b"\n" for oid in wanted.values())))
    files = {}
    for name, oid in wanted.items():
        read_oid, kind, length = blobs.readline().split()
        require(read_oid == oid and kind == b"blob", "wrong Git object")
        files[name] = blobs.read(int(length))
        require(blobs.read(1) == b"\n", "truncated Git object")
    check(files)
    return source_archive(files)


def source_archive(files):
    return packed("lumo-tv", {**files, INDEX: checksums(files)})


def extracted(root):
    """Recheck a fresh source export. No local config, build trees or credentials."""
    files = {}
    size = 0
    for path in root.rglob("*"):
        name = path.relative_to(root).as_posix()
        require(not path.is_symlink(), "linked input")
        if path.is_dir():
            continue
        require(path.is_file() and (name == INDEX or selected(name)), "unexpected file in release source")
        size += path.stat().st_size
        require(size <= MAX_SOURCE + MAX_FILE, "oversized source")
        files[name] = path.read_bytes()
    index = files.pop(INDEX, None)
    check(files)
    require(checksums(files) == index, "source differs from inventory")
    return files
