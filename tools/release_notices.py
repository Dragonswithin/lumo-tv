# SPDX-License-Identifier: GPL-2.0-or-later
"""Collect notices from the locked inputs of the first installation."""
import json
import re
import subprocess
import tomllib

import sources
from release_source import require

TARGET = "armv7-unknown-linux-musleabihf"


def versioned(cache, prefix):
    for line in (sources.TOOLS / "fallback.lock").read_text().splitlines():
        name = line.split()[-1].split("/")[-1]
        if name.startswith(prefix):
            return cache / name
    raise ValueError(f"Missing {prefix} in fallback.lock")


def rust_dependencies(env, cache, work):
    # A lock also names test-only crates and other platforms. Collect
    # dependencies for the actual release target, including build tools.
    home = work / "cargo"
    home.mkdir()
    (home / "config.toml").write_text(
        '[source.crates-io]\nreplace-with = "vendor"\n[source.vendor]\ndirectory = "cache/vendor"\n')
    packages = {}
    for manifest in sources.BASE:
        rows = subprocess.check_output([
            "cargo", "tree", "--manifest-path", manifest, "--locked", "--offline",
            "--target", TARGET, "--edges", "normal,build", "--prefix", "none",
            "--no-dedupe", "--format", "{p}",
        ], env={**env, "CARGO_HOME": str(home)}, text=True)
        for row in rows.splitlines():
            if row.startswith("lumo-") and " (" in row:
                continue
            match = re.fullmatch(r"([a-zA-Z0-9_-]+) v([0-9a-zA-Z.+-]+)", row)
            require(match, "unexpected package in dependency list")
            name = "-".join(match.groups())
            packages.setdefault(name, set()).add(manifest.parent.name)
    locked = sources.locked_packages(sources.BASE)
    require(packages and packages.keys() <= locked.keys(), "unlocked Rust dependency")
    details, texts = {}, {}
    for package, used in sorted(packages.items()):
        folder = cache / "vendor" / package
        cargo = tomllib.loads((folder / "Cargo.toml").read_text())["package"]
        require(package == f"{cargo['name']}-{cargo['version']}", "unexpected Rust metadata")
        notices = []
        for path in sorted(folder.iterdir()):
            if (path.is_file() and
                    path.name.lower().startswith(("license", "licence", "notice", "copying", "copyright", "unlicense"))):
                name = f"rust/{package}/{path.name}"
                texts[name] = path.read_bytes()
                notices.append(name)
        require(notices, f"no notice found for {package}")
        details[package] = {
            "used_by": sorted(used), "crate_sha256": locked[package],
            "license": cargo.get("license") or cargo["license-file"], "files": notices,
        }
    return details, texts


def collect(env, work, build, source):
    cache = work / "cache"
    details, texts = rust_dependencies(env, cache, work)
    texts["rust-packages.json"] = (json.dumps(details, indent=2, sort_keys=True) + "\n").encode()
    for name in ("LICENSE", "NOTICE.md", "tools/fallback.lock", "tools/base-fonts.lock"):
        texts[name] = source[name]
    for name in ("musl-COPYRIGHT", "Dropbear-LICENSE", "DejaVu-LICENSE"):
        texts[name] = (build / name).read_bytes()
    target = versioned(cache, "rust-std-")
    for name in ("COPYRIGHT", "LICENSE-MIT", "LICENSE-APACHE"):
        texts[f"rust-std/{name}"] = subprocess.check_output(["bsdtar", "-xOf", target, "*/" + name])
    # libgcc in the login comes from the pinned Debian cross compiler.
    gcc = versioned(cache, "gcc-arm-none-eabi_")
    data = subprocess.check_output(["bsdtar", "-xOf", gcc, "data.tar.*"])
    texts["gcc-arm-none-eabi-COPYRIGHT"] = subprocess.check_output(
        ["bsdtar", "-xOf", "-", "./usr/share/doc/gcc-arm-none-eabi/copyright"], input=data)
    require(all(texts.values()), "empty notice")
    return texts
