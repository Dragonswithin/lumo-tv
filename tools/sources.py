# SPDX-License-Identifier: GPL-2.0-or-later
"""Fetch only pinned public dependencies. Ordinary builds run offline."""

import argparse
import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
import tomllib
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
MANIFEST = TOOLS.parent / "m60/Cargo.toml"


def check(path, length, expected):
    attrs = path.lstat()
    if stat.S_ISREG(attrs.st_mode) and attrs.st_size == length:
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() == expected:
                return
    raise ValueError(f"Unexpected size or checksum for {path.name}")


def archives(dest, fetch, scratch, manifest="sources.lock"):
    for line in (TOOLS / manifest).read_text().splitlines():
        sha, size, url = line.split()
        name = url.rsplit("/", 1)[-1]
        cached = dest / name
        if not cached.exists() and fetch:
            print(f"Fetching {name}", flush=True)
            stage = scratch / name
            urls = [url]
            if name.endswith(".pkg.tar.zst"):
                pkg = name.split("-")[0]
                urls.append(f"https://archive.archlinux.org/packages/{pkg[0]}/{pkg}/{name}")
            for source in urls:
                reply = subprocess.run([
                    "curl", "--proto", "=https", "--proto-redir", "=https", "--fail",
                    "--location", "--silent", "--show-error", "--retry", "2",
                    "--connect-timeout", "15", "--max-time", "600",
                    "--output", stage, source,
                ], check=False)
                if reply.returncode == 0:
                    break
            else:
                raise OSError(f"Download failed for {name}")
            check(stage, int(size), sha)
            with stage.open("rb") as stream, cached.open("xb") as output:
                shutil.copyfileobj(stream, output)
        check(cached, int(size), sha)


def rust(dest, fetch, scratch):
    vendor = dest / "vendor"
    with MANIFEST.with_name("Cargo.lock").open("rb") as stream:
        packages = tomllib.load(stream)["package"]
    locked = {f"{p['name']}-{p['version']}": p["checksum"] for p in packages if "source" in p}
    if vendor.is_symlink():
        raise ValueError("Use a regular vendor directory")
    missing = [name for name in locked if not (vendor / name).exists()]
    if missing and not fetch:
        raise ValueError("Missing locked Rust packages. Run make fetch.")
    if missing:
        source = scratch / "vendor"
        subprocess.run([
            "cargo", "vendor", "--locked", "--versioned-dirs", "--quiet",
            "--manifest-path", MANIFEST, source,
        ], check=True, stdout=subprocess.DEVNULL, env={**os.environ, "CARGO_HOME": str(scratch / "cargo")})
        vendor.mkdir(mode=0o700, exist_ok=True)
        for name in missing:
            shutil.move(source / name, vendor / name)
    for name, digest in locked.items():
        checksum = json.loads((vendor / name / ".cargo-checksum.json").read_text())
        if checksum["package"] != digest:
            raise ValueError(f"Cargo.lock changed for {name}")


def wheels(dest, scratch, fetch, name, task):
    # Python packages for one lab, in a directory of their own. Nothing is
    # installed in the caller's Python. The virtual phone gets no real host
    # Bluetooth adapter or USB access.
    requirements = TOOLS / f"{task}-requirements.txt"
    target = dest / name
    digest = hashlib.sha256(requirements.read_bytes()).hexdigest()
    if target.is_symlink():
        raise ValueError(f"Use a regular {name} directory")
    if not target.exists():
        if not fetch:
            raise ValueError(f"Missing {name} dependencies. Run make fetch-home-{task}.")
        stage = scratch / name
        subprocess.run([
            "uv", "pip", "install", "--no-config", "--no-cache", "--only-binary", ":all:",
            "--python", "/usr/bin/python3", "--require-hashes", "--target", stage,
            "--no-progress", "--requirements", requirements,
        ], check=True)
        (stage / ".requirements").write_text(digest)
        shutil.move(stage, target)
    if (target / ".requirements").read_text() != digest:
        raise ValueError(f"The lab's {name} requirements have changed. Use a fresh sources directory.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--radio", action="store_true")
    parser.add_argument("--assistant", action="store_true")
    parser.add_argument("--fallback", action="store_true")
    parser.add_argument("--jellyfin", action="store_true")
    parser.add_argument("--sender", action="store_true")
    args = parser.parse_args()
    if args.directory.is_symlink():
        raise ValueError("Use a regular cache directory")
    if args.fetch:
        args.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    dest = args.directory.resolve()
    with tempfile.TemporaryDirectory(dir=args.scratch) as temp:
        scratch = Path(temp)
        if args.radio:
            wheels(dest, scratch, args.fetch, "phone", "radio")
            print("Verified the virtual phone requirements marker.")
            return
        if args.assistant:
            wheels(dest, scratch, args.fetch, "assistant", "assistant")
            print("Verified the Home Assistant library requirements marker.")
            return
        if args.fallback:
            archives(dest, args.fetch, scratch, "fallback.lock")
            print("Verified the backup login sources.")
            return
        if args.jellyfin or args.sender:
            if args.sender:
                archives(dest, args.fetch, scratch, "sender.lock")
                print("Verified the Jellyfin Android sender release.")
            archives(dest, args.fetch, scratch, "jellyfin.lock")
            print("Verified the optional Jellyfin and FFmpeg archives.")
            return
        archives(dest, args.fetch, scratch)
        rust(dest, args.fetch, scratch)
        if args.fetch:
            wheels(dest, scratch, True, "phone", "radio")
    print("Verified public archives and locked Cargo source versions.")


if __name__ == "__main__":
    main()
