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
BASE = tuple(TOOLS.parent / name / "Cargo.toml" for name in ("start", "first", "base", "net", "phone", "cast"))


def check(path, length, expected):
    attrs = path.lstat()
    if stat.S_ISREG(attrs.st_mode) and attrs.st_size == length:
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() == expected:
                return
    raise ValueError(f"Unexpected size or checksum for {path.name}")


def archives(dest, fetch, scratch, manifest="sources.lock", *, player=False):
    for line in (TOOLS / manifest).read_text().splitlines():
        sha, size, url = line.split()
        name = url.rsplit("/", 1)[-1]
        # Player shares the musl headers. Other builds do not need Opus.
        if player:
            if not name.startswith(("opus-", "musl-")):
                continue
        elif name.startswith("opus-"):
            continue
        cached = dest / name
        if not cached.exists() and fetch:
            print(f"Fetching {name}", flush=True)
            stage = scratch / name
            urls = [url]
            if name.endswith(".pkg.tar.zst"):
                pkg = name.rsplit("-", 3)[0]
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


def locked_packages(manifests):
    locked = {}
    for manifest in manifests:
        with manifest.with_name("Cargo.lock").open("rb") as stream:
            packages = tomllib.load(stream)["package"]
        for p in packages:
            if "source" not in p:
                continue
            name = f"{p['name']}-{p['version']}"
            if p["source"] != "registry+https://github.com/rust-lang/crates.io-index":
                raise ValueError(f"Unexpected Rust source for {name}")
            if locked.setdefault(name, p["checksum"]) != p["checksum"]:
                raise ValueError(f"Conflicting Cargo locks for {name}")
    return locked


def rust(dest, fetch, scratch, manifests=(MANIFEST,)):
    vendor = dest / "vendor"
    locked = locked_packages(manifests)
    if vendor.is_symlink():
        raise ValueError("Use a regular vendor directory")
    missing = [name for name in locked if not (vendor / name).exists()]
    if missing and not fetch:
        raise ValueError("Missing locked Rust packages. Run make fetch.")
    if missing:
        source = scratch / "vendor"
        subprocess.run([
            "cargo", "vendor", "--locked", "--versioned-dirs", "--quiet",
            "--manifest-path", manifests[0],
            *(arg for manifest in manifests[1:] for arg in ("--sync", manifest)), source,
        ], check=True, stdout=subprocess.DEVNULL, env={**os.environ, "CARGO_HOME": str(scratch / "cargo")})
        vendor.mkdir(mode=0o700, exist_ok=True)
        for name in missing:
            shutil.move(source / name, vendor / name)
    for name, digest in locked.items():
        info = vendor / name / ".cargo-checksum.json"
        if info.parent.is_symlink() or not stat.S_ISREG(info.lstat().st_mode):
            raise ValueError(f"Invalid Rust package {name}")
        checksum = json.loads(info.read_text())
        if checksum["package"] != digest:
            raise ValueError(f"Cargo.lock changed for {name}")


def base_vendor(vendor):
    """Check the files Cargo will see, including build scripts and notice texts.

    The checksum of a downloaded crate in Cargo.lock does not cover
    subsequent changes to both a local file and its unpacked inventory.
    Pin that inventory once, from a clean cargo vendor using these locks.
    """
    packages = locked_packages(BASE)
    index = {}
    for name, digest in packages.items():
        root = vendor / name
        check_file = root / ".cargo-checksum.json"
        if root.is_symlink() or not stat.S_ISREG(check_file.lstat().st_mode):
            raise ValueError(f"Unexpected package path for {name}")
        info = json.loads(check_file.read_bytes())
        if info["package"] != digest:
            raise ValueError(f"Unexpected crate checksum for {name}")
        index[name] = info
    data = json.dumps(index, sort_keys=True, separators=(",", ":")).encode()
    fingerprint = hashlib.sha256(data).hexdigest()
    if (TOOLS / "base-vendor.sha256").read_text().strip() != fingerprint:
        raise ValueError(f"Unrecognized crate inventory {fingerprint}")
    for name, info in index.items():
        root = vendor / name
        expected = info["files"].copy()
        for folder, dirs, files in os.walk(root, onerror=fail):
            parent = Path(folder)
            if any((parent / item).is_symlink() for item in dirs):
                raise ValueError(f"Linked folder in {name}")
            for item in files:
                path = parent / item
                key = path.relative_to(root).as_posix()
                if key == ".cargo-checksum.json":
                    continue
                if not stat.S_ISREG(path.lstat().st_mode) or key not in expected:
                    raise ValueError(f"Unexpected file in {name}")
                with path.open("rb") as stream:
                    if hashlib.file_digest(stream, "sha256").hexdigest() != expected.pop(key):
                        raise ValueError(f"Modified file in {name}")
        if expected:
            raise ValueError(f"Incomplete package {name}")


def fail(error):
    raise error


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
    parser.add_argument("--bluetooth", action="store_true")
    parser.add_argument("--assistant", action="store_true")
    parser.add_argument("--fallback", action="store_true")
    parser.add_argument("--base", action="store_true")
    parser.add_argument("--player", action="store_true")
    parser.add_argument("--cast-media", action="store_true")
    parser.add_argument("--jellyfin", action="store_true")
    parser.add_argument("--sender", action="store_true")
    parser.add_argument("--navidrome", action="store_true")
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
        if args.bluetooth:
            rust(dest, args.fetch, scratch, (TOOLS.parent / "bluetooth" / "Cargo.toml",))
            print("Verified the locked Bluetooth source versions.")
            return
        if args.assistant:
            wheels(dest, scratch, args.fetch, "assistant", "assistant")
            print("Verified the Home Assistant library requirements marker.")
            return
        if args.cast_media:
            archives(dest, args.fetch, scratch, "cast-media.lock")
            print("Verified the GNU ARMv7 Rust library for the Cast receiver.")
            return
        if args.player:
            archives(dest, args.fetch, scratch, player=True)
            rust(dest, args.fetch, scratch, (TOOLS.parent / "player" / "Cargo.toml",))
            print("Verified the locked Player crates, Opus and musl.")
            return
        if args.base:
            archives(dest, args.fetch, scratch, "fallback.lock")
            archives(dest, args.fetch, scratch, "base-fonts.lock")
            rust(dest, args.fetch, scratch, BASE)
            base_vendor(dest / "vendor")
            print("Verified the base archives and locked Cargo source versions.")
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
        if args.navidrome:
            archives(dest, args.fetch, scratch, "navidrome.lock")
            print("Verified the optional Navidrome archive.")
            return
        archives(dest, args.fetch, scratch)
        rust(dest, args.fetch, scratch)
        if args.fetch:
            wheels(dest, scratch, True, "phone", "radio")
    print("Verified public archives and locked Cargo source versions.")


if __name__ == "__main__":
    main()
