#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Build an offline ARM media fixture in private scratch. Never run ARM code."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2]))
import fetch

LIB = Path("usr/lib/arm-linux-gnueabihf")
MODULES = LIB / "gstreamer-1.0"
PLUGINS = """
    coreelements typefindfunctions playback app isomp4 audioparsers videoparsersbad libav
    audioconvert audioresample volume autodetect autoconvert videoconvertscale videofilter videorate
""".split()
FFMPEG = ["libavcodec.so.63", "libavfilter.so.12", "libavformat.so.63", "libavutil.so.61"]
SUPPORT = ["libgstcodecparsers-1.0.so.0", "libgstriff-1.0.so.0", "libgstrtp-1.0.so.0"]


def locked(name):
    rows = (HERE / name).read_text().splitlines()
    return {file: sha for sha, file in (r.split() for r in rows if r and not r.startswith("#"))}


def inputs(archives, download):
    Path("downloads").mkdir()

    def acquire(pair):
        name, sha = pair
        local = archives / Path(name).name
        if local.exists():
            if not local.is_file() or fetch.digest(local) != sha:
                raise ValueError("changed package " + local.name)
            return local
        if not download:
            raise ValueError("offline input missing " + local.name)
        return fetch.fetch(sha + "  " + name)

    with concurrent.futures.ThreadPoolExecutor(5) as pool:
        for source in pool.map(acquire, locked("inputs.lock").items()):
            if source.suffix == ".deb":
                fetch.unpack(source)
            else:
                Path("av").mkdir()
                subprocess.run(["bsdtar", "-xf", source, "--strip-components=1", "-C", "av",
                                "--no-same-owner", "--no-same-permissions"], check=True)


def copy(source, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    with source.open("rb") as f, dest.open("xb") as g:
        shutil.copyfileobj(f, g)
    dest.chmod(0o644)


def headers(sdk, dest):
    # Keep the development tree entirely separate from the runtime delta.
    subprocess.run(["cp", "-a", "--reflink=auto", sdk / "sysroot", dest], check=True)
    include = Path("usr/include/gstreamer-1.0")
    shutil.copytree(Path("sysroot") / include, dest / include)
    for part in ("gstreamer", "gstbase", "gstapp", "gstaudio", "gstvideo", "gsttag"):
        name = f"lib{part}-1.0.so"
        if not (dest / LIB / (name + ".0")).is_file():
            raise ValueError("missing link target " + name)
        (dest / LIB / name).symlink_to(name + ".0")


def stage(sdk, delta):
    for plugin in PLUGINS:
        path = MODULES / f"libgst{plugin}.so"
        base = sdk / "sysroot" if plugin == "coreelements" else Path("sysroot")
        copy(base / path, delta / path)
    for name in SUPPORT:
        base = Path("sysroot") if name.startswith("libgstcodec") else sdk / "sysroot"
        copy(base / LIB / name, delta / LIB / name)
    for name in FFMPEG:
        copy(Path("av") / name.split(".")[0] / name, delta / LIB / name)
    # The parent build tree stays private. An unprivileged offline
    # process still has to traverse these directories in its own root.
    for directory in (delta.parent, delta, *delta.rglob("*")):
        if directory.is_dir():
            directory.chmod(0o755)


def elf(path, *, library=True, allow_origin=False):
    info = subprocess.check_output(["readelf", "-hdW", "--dyn-syms", path], text=True)
    if allow_origin:
        # Existing Debian Abseil libraries resolve siblings in the same
        # read-only multiarch directory. No extra search locations.
        info = re.sub(r"\(RUNPATH\)\s+Library runpath: \[\$ORIGIN\]$", "", info, flags=re.M)
    if (not all(value in info for value in ("ELF32", "little endian", "hard-float ABI"))
            or not re.search(r"Machine:\s+ARM\b", info)
            or not re.search(r"Type:\s+DYN\b", info)
            or re.search(r"\((?:RPATH|RUNPATH|TEXTREL)\)", info)
            or re.findall(r"\(SONAME\).*\[(.*?)\]", info) != ([path.name] if library else [])):
        raise ValueError("unexpected ARM shared object " + path.name)
    needed = sorted(re.findall(r"\(NEEDED\).*\[(.*?)\]", info))
    imports, exports = set(), set()
    for row in info.splitlines():
        words = row.split()
        if len(words) < 8 or words[4] not in ("WEAK", "GLOBAL", "UNIQUE"):
            continue
        symbol = words[7]
        if words[6] == "UND":
            if words[4] != "WEAK":
                imports.add(symbol)
        elif words[5] in ("DEFAULT", "PROTECTED"):
            exports.add(symbol.replace("@@", "@"))
            if "@@" in symbol:
                exports.add(symbol.partition("@")[0])
    return needed, imports, exports


def manifest(sdk, delta):
    expected = {MODULES / f"libgst{p}.so" for p in PLUGINS}
    expected.update(LIB / name for name in SUPPORT + FFMPEG)
    actual = {p.relative_to(delta) for p in delta.rglob("*") if p.is_symlink() or not p.is_dir()}
    if actual != expected:
        raise ValueError("wrong media files " + repr(actual ^ expected))
    files = {p.name: delta / p for p in expected}
    pinned = locked("sdk.lock")
    for name in pinned.keys() - files.keys():
        location = LIB.parent if name == "ld-linux-armhf.so.3" else LIB
        files[name] = sdk / "payload/foreground" / location / name
    records, imports, exports = {}, {}, {}
    for name, path in sorted(files.items()):
        if path.is_symlink() or not path.is_file():
            raise ValueError("expected a regular ARM library " + name)
        sha = fetch.digest(path)
        if name in pinned and sha != pinned[name]:
            raise ValueError("changed SDK library " + name)
        if path.is_relative_to(delta) and stat.S_IMODE(path.stat().st_mode) != 0o644:
            raise ValueError("unexpected mode " + name)
        needed, imports[name], exports[name] = elf(path)
        if set(needed) - files.keys():
            raise ValueError(f"{name} needs unknown libraries {needed}")
        records[name] = dict(sha256=sha, bytes=path.stat().st_size, needed=needed,
                             delta=path.is_relative_to(delta))

    # Resolve each plugin against only its own dependency graph. One
    # unrelated loaded plugin cannot mask a missing or wrong symbol.
    reached = set()
    for plugin in PLUGINS:
        module = f"libgst{plugin}.so"
        if f"gst_plugin_{plugin}_get_desc" not in exports[module]:
            raise ValueError("missing plugin entry point " + module)
        pending, seen = [module], set()
        while pending:
            name = pending.pop()
            if name not in seen:
                seen.add(name)
                pending.extend(records[name]["needed"])
        missing = set().union(*(imports[n] for n in seen)) - set().union(*(exports[n] for n in seen))
        if missing:
            raise ValueError(f"{plugin} unresolved symbols {sorted(missing)}")
        reached.update(seen)
    if reached != files.keys():
        raise ValueError("unused media dependencies " + repr(files.keys() - reached))
    return json.dumps(dict(format=1, gstreamer="1.28.10", ffmpeg="9.1", decoders=["aac", "h264"],
                           protocols=[], inputs=locked("inputs.lock"), files=records),
                      indent=2, sort_keys=True) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--fetch", action="store_true", help="allow HTTPS for missing pinned inputs")
    mode.add_argument("--check", action="store_true", help="recheck an existing private delta")
    args = parser.parse_args()
    os.umask(0o077)
    os.environ["LC_ALL"] = "C"
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
            or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("Use a private foreground build step in /var/tmp.")
    sdk = Path(os.environ["LUMO_WEB_SDK"]).resolve(strict=True)
    if not (sdk / "sysroot" / LIB).is_dir() or not (sdk / "payload/foreground" / LIB).is_dir():
        raise SystemExit("Set LUMO_WEB_SDK to the private SDK with its staged browser payload.")
    dest = scratch / "gst"
    if args.check:
        if manifest(sdk, dest / "payload/foreground") != (dest / "manifest.json").read_text():
            raise ValueError("media manifest differs")
        print("Verified private ARM media delta and Web Engine dependencies.")
        return
    if dest.exists() or dest.is_symlink():
        raise SystemExit("Use fresh scratch for a new build.")
    archives = Path(os.environ.get("LUMO_GST_ARCHIVES", sdk / "downloads")).resolve()
    with tempfile.TemporaryDirectory(prefix="gst-build.", dir=scratch) as work:
        os.chdir(work)
        inputs(archives, args.fetch)
        out = Path(work) / "result"
        out.mkdir()
        headers(sdk, out / "sysroot")
        subprocess.run(["bash", HERE / "libav.sh"], cwd="av", check=True,
                       env={**os.environ, "SYSROOT": str(out / "sysroot")})
        delta = out / "payload/foreground"
        stage(sdk, delta)
        (out / "manifest.json").write_text(manifest(sdk, delta))
        size = sum(p.stat().st_size for p in delta.rglob("*") if p.is_file())
        out.rename(dest)
        os.chdir(scratch)
    print(f"Verified {len(PLUGINS)} ARM plugins, {size} bytes including extra libraries in TMPDIR/gst.")


if __name__ == "__main__":
    main()
