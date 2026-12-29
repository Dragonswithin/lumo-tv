#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Build the immutable payload from ELF dependencies, without executing target code."""
import argparse
import filecmp
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import wpe

LIB = Path("usr/lib/arm-linux-gnueabihf")
WEBKIT = LIB / "wpe-webkit-2.0"
BASE = Path("sysroot")
ROOT = Path("payload")
UI = ROOT / "foreground"


def put(src, dest, executable=False):
    dest.parent.mkdir(mode=0o755, parents=True, exist_ok=True)
    shutil.copyfile(src, dest)
    dest.chmod(0o755 if executable else 0o644)


def elf_closure(browser=None):
    # Never pick up the build machine's versions of these libraries.
    pending = [f for f in ROOT.rglob("*") if f.is_file()]
    seen = set()
    while pending:
        src = pending.pop()
        deps = subprocess.check_output(["readelf", "-d", src], text=True)
        for name in re.findall(r"\(NEEDED\).*\[(.*?)\]", deps):
            if name in seen:
                continue
            if not re.fullmatch(r"[a-zA-Z0-9_.+-]+", name) or name in (".", ".."):
                raise ValueError("bad dependency name")
            seen.add(name)
            sources = [p / LIB / name for p in (Path("mini"), BASE)]
            if browser is not None and name == browser.name:
                sources = [browser]
            src_file = next((p for p in sources if p.is_file()), None)
            if not src_file:
                raise ValueError("missing " + name)
            if name != "ld-linux-armhf.so.3":
                put(src_file, UI / LIB / name)
            pending.append(src_file)
    if any(name.startswith("libLLVM") for name in seen):
        raise ValueError("unwanted graphics dependency")
    return sorted(seen)


def stage_browser():
    os.umask(0o022)
    # Resolve the selected implementation before collecting dependencies.
    # Leaving the SDK browser in this walk also keeps its unused libraries.
    selected = {}
    browser = None
    if "LUMO_WPE_PLATFORM" in os.environ:
        folder = wpe.source()
        selected = {item.name: folder / item.name for item in wpe.FILES}
        browser = selected[wpe.SONAME]
    ROOT.mkdir()
    put("launch", ROOT / "launch", True)
    put("view", UI / "view", True)
    put("bubble-test/bwrap", UI / "usr/bin/bwrap", True)
    put(BASE / "usr/lib/ld-linux-armhf.so.3", UI / "usr/lib/ld-linux-armhf.so.3", True)
    for name in ("WPEWebProcess", "WPENetworkProcess"):
        put(selected.get(name, BASE / WEBKIT / name), ROOT / "child-bin" / name, True)
        put("relay", UI / WEBKIT / name, True)
    bundle = WEBKIT / "injected-bundle/libWPEInjectedBundle.so"
    put(selected.get(bundle.name, BASE / bundle), UI / bundle)
    for name in ("libGLESv2.so.2", "libEGL.so.1", "libgbm.so.1", "gbm/dri_gbm.so"):
        put(Path("mini") / LIB / name, UI / LIB / name)
    tls = LIB / "gio/modules/libgiognutls.so"
    put(BASE / tls, UI / tls)
    for name in wpe.FILMS:
        plugin = f"libgst{name}.so"
        ours = Path("movies") / plugin
        put(ours if ours.is_file() else BASE / LIB / "gstreamer-1.0" / plugin,
            UI / LIB / "gstreamer-1.0" / plugin)
    libs = elf_closure(browser)
    if selected:
        wpe.verify(ROOT)
    return libs


def stage():
    libs = stage_browser()
    # Public trust roots from the pinned CA package. Never import the
    # builder's or the TV's private trust settings.
    roots = sorted((BASE / "usr/share/ca-certificates/mozilla").glob("*.crt"))
    if not roots:
        raise ValueError("missing public trust roots")
    (UI / "ca-bundle.crt").write_bytes(b"".join(f.read_bytes().rstrip() + b"\n" for f in roots))
    (UI / "ca-bundle.crt").chmod(0o644)
    for name in ("DejaVuSans.ttf", "DejaVuSans-Bold.ttf"):
        path = Path("usr/share/fonts/truetype/dejavu") / name
        put(BASE / path, UI / path)
    put(HERE / "runtime/fonts.conf", UI / "fonts.conf")
    mime = Path("usr/share/mime")
    subprocess.run(["update-mime-database", BASE / mime], check=True,
                   env={**os.environ, "XDG_DATA_HOME": str((BASE / "usr/share").resolve())})
    for name in ("mime.cache", "globs2", "types", "aliases", "subclasses"):
        put(BASE / mime / name, UI / mime / name)
    print(len(libs), "linked libraries including software graphics")


def page(folder):
    if not (folder / "index.html").is_file():
        raise ValueError("missing index.html")
    size = count = 0
    for f in sorted(folder.rglob("*")):
        name = f.relative_to(folder).as_posix()
        if f.is_symlink() or ".." in name or not re.fullmatch(r"[a-zA-Z0-9_@/+.-]{1,170}", name):
            raise ValueError("unsafe asset path")
        if f.is_dir():
            continue
        if not f.is_file() or f.stat().st_size > 8 * 1024**2:
            raise ValueError("invalid asset")
        size += f.stat().st_size
        count += 1
        if count > 768 or size > 12 * 1024**2:
            raise ValueError("web bundle too large")
        put(f, UI / "app" / name)


def graphics():
    # The owner's driver and the adapter use the locked system loader.
    # Keep them outside the browser's ELF dependency walk and sandbox.
    mode = os.environ.get("LUMO_WEB_GPU") or "off"
    if mode == "off":
        return 2
    if mode != "window":
        raise ValueError("LUMO_WEB_GPU must be off or window")
    directory = Path("gpu")
    subprocess.run([sys.executable, "-B", HERE / "gpu/verify.py", mode, directory], check=True)
    driver = Path(os.environ["LUMO_GPU_DRIVER"])
    if (not driver.is_absolute() or not driver.is_file()
            or not filecmp.cmp(driver, directory / "libMali.so", shallow=False)):
        raise ValueError("different owner graphics driver")
    for name in ("boot", "renderer", "libMali.so", "liblumo_window.so"):
        target = ROOT / directory / name
        run = name in ("boot", "renderer")
        put(directory / name, target, run)
        if stat.S_IMODE(target.stat().st_mode) != (0o755 if run else 0o644):
            raise ValueError("wrong graphics file mode")
    return 3


def pack(viewer=2):
    records = []
    full = hashlib.sha256()
    with Path("engine.bin").open("xb") as output:
        for file in sorted(f for f in ROOT.rglob("*") if f.is_file()):
            sha = hashlib.sha256()
            with file.open("rb") as stream:
                while chunk := stream.read(65536):
                    output.write(chunk)
                    full.update(chunk)
                    sha.update(chunk)
            records.append([file.relative_to(ROOT).as_posix(), file.stat().st_size,
                            bool(file.stat().st_mode & 0o100), sha.hexdigest()])
    index = dict(format=1, engine="2.54.6", viewer=viewer, sha256=full.hexdigest(), files=records)
    Path("engine.json").write_text(json.dumps(index, separators=(",", ":")) + "\n")
    print(len(records), "files,", Path("engine.bin").stat().st_size, "bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, default=HERE / "page")
    args = parser.parse_args()
    scratch = Path(os.environ["TMPDIR"]).resolve()
    if scratch.parent != Path("/var/tmp") or not Path.cwd().is_relative_to(scratch):
        raise SystemExit("Use the private build tree.")
    stage()
    page(args.bundle)
    pack(graphics())
