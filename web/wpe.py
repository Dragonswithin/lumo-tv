#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check the optional Cortex-A9 browser without executing any ARM program."""
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess

LOCK = Path(__file__).resolve().parent / "gpu/tests/wpe-build/platform.sha256"
LIB = Path("foreground/usr/lib/arm-linux-gnueabihf")
HELPERS = LIB / "wpe-webkit-2.0"
# What GStreamer needs to take a film apart and to decode its sound, by plugin, and our two sinks.
# The film itself goes to the TV's decoder, so none of these decodes pictures.
PLUGINS = LIB / "gstreamer-1.0"
FILMS = ("app", "audioconvert", "audioparsers", "audioresample", "coreelements", "isomp4",
         "libav", "lumomovie", "matroska", "playback", "typefindfunctions", "videoparsersbad")
# What stands in for Mesa in the page's process of an app with WebGL (web/gpu/webgl/build.sh).
WEBGL = tuple(LIB / "webgl" / n for n in ("libEGL.so.1", "librt.so.1", "libpthread.so.0"))
SONAME = "libWPEWebKit-2.0.so.1"
CHILDREN = ("WPENetworkProcess", "WPEWebProcess")
FILES = (LIB / SONAME, *(Path("child-bin") / n for n in CHILDREN),
         HELPERS / "injected-bundle/libWPEInjectedBundle.so")
LOADER = LIB.parent / "ld-linux-armhf.so.3"


def regular(path, mode):
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or stat.S_IMODE(info.st_mode) != mode
            or info.st_uid != os.getuid() or info.st_nlink != 1 or not 0 < info.st_size <= 96 << 20):
        raise ValueError("unexpected private WPE file " + path.name)


def check_files(folder, *, flat):
    # The source's own manifest is insufficient. A scalar, hooked or
    # mixed build can have a valid self-generated manifest too.
    for dest, line in zip(FILES, LOCK.read_text().splitlines(), strict=True):
        path = folder / (dest.name if flat else dest)
        regular(path, 0o755 if dest.name in CHILDREN else 0o644)
        if not flat and dest.name in CHILDREN:
            continue  # runtime/worker.c, which calls the same two functions of the library
        data = path.read_bytes()
        if line != hashlib.sha256(data).hexdigest() + "  " + dest.name:
            raise ValueError("unreviewed NEON WebKit file " + dest.name)
        if (any(s in data for s in (b"LUMO_WPE_EXTERNAL", b"lumoframes", b"lumo-sample"))
                or (dest.name == SONAME and
                    (b"WEBKIT_GST_HOLE_PUNCH_QUIRK" not in data or b"bcmnexus" not in data))):
            raise ValueError("unexpected WebKit media implementation")


def source():
    folder = Path(os.environ["LUMO_WPE_PLATFORM"])
    if (os.environ.get("LUMO_WEB_GPU") != "window" or not folder.is_absolute()
            or folder.resolve(strict=True) != folder or folder.parent.parent != Path("/var/tmp")
            or any(p.stat().st_uid != os.getuid() or stat.S_IMODE(p.stat().st_mode) != 0o700
                   for p in (folder, folder.parent))
            or {p.name for p in folder.iterdir()} != {"SHA256SUMS", *(f.name for f in FILES)}):
        raise ValueError("use the private --platform stage with viewer 3 only")
    manifest = folder / "SHA256SUMS"
    regular(manifest, 0o600)
    expected = LOCK.read_bytes()
    if manifest.stat().st_size != len(expected) or manifest.read_bytes() != expected:
        raise ValueError("unreviewed NEON WebKit manifest")
    check_files(folder, flat=True)
    return folder


def elf(path, name):
    text = subprocess.check_output(["readelf", "-hldW", "--dyn-syms", path], text=True,
                                   env={**os.environ, "LC_ALL": "C"})
    # Debian Abseil uses the same read-only directory for its siblings.
    if name.parent == LIB and name.name.startswith("libabsl_"):
        text = re.sub(r"\(RUNPATH\)\s+Library runpath: \[\$ORIGIN\]$", "", text, flags=re.M)
    library = name.parent in (LIB, PLUGINS) or name in (*WEBGL, LOADER, LIB / "gbm/dri_gbm.so")
    if (not all(s in text for s in ("ELF32", "little endian", "hard-float ABI"))
            or not re.search(r"Machine:\s+ARM\b", text) or not re.search(r"Type:\s+DYN\b", text)
            or re.search(r"\((?:RPATH|RUNPATH|TEXTREL)\)|GNU_STACK.*RWE", text)
            or re.findall(r"\(SONAME\).*\[(.*?)\]", text) != ([name.name] if library else [])):
        raise ValueError("unexpected ARM browser object " + name.name)
    if name in FILES and ("GNU_RELRO" not in text or "BIND_NOW" not in text):
        raise ValueError("missing WebKit hardening")
    if name.name in CHILDREN and "interpreter: /lib/ld-linux-armhf.so.3" not in text:
        raise ValueError("unexpected WebKit interpreter")
    needed = re.findall(r"\(NEEDED\).*\[(.*?)\]", text)
    required, provided = set(), set()
    for row in text.splitlines():
        fields = row.split()
        if len(fields) < 8 or fields[4] not in ("WEAK", "GLOBAL", "UNIQUE"):
            continue
        symbol = fields[7]
        if fields[6] == "UND":
            if fields[4] != "WEAK":
                required.add(symbol)
        elif fields[5] in ("DEFAULT", "PROTECTED"):
            provided.add(symbol.replace("@@", "@"))
            if "@@" in symbol:
                provided.add(symbol.partition("@")[0])
    return needed, required, provided


def verify(root):
    """Check the browser subtree before adding data, the app or private graphics."""
    actual = set()
    for file in root.rglob("*"):
        if file.is_symlink() or not (file.is_dir() or file.is_file()):
            raise ValueError("unexpected browser link or special file")
        if file.is_file():
            actual.add(file.relative_to(root))
    check_files(root, flat=False)
    if (b"/wire" in (root / "launch").read_bytes()
            or b"/wire/video" in (root / "foreground/view").read_bytes()):
        raise ValueError("media experiment in the ordinary viewer")
    # Include the explicit dlopen targets. Resolve each dependency tree
    # independently so an unrelated module cannot supply a missing symbol.
    roots = (*FILES, Path("foreground/view"), Path("foreground/usr/bin/bwrap"), LOADER,
             *(HELPERS / n for n in CHILDREN), LIB / "libEGL.so.1", LIB / "libGLESv2.so.2",
             LIB / "libgbm.so.1", LIB / "gbm/dri_gbm.so", LIB / "gio/modules/libgiognutls.so", *WEBGL,
             *(PLUGINS / f"libgst{plugin}.so" for plugin in FILMS))
    objects = {}
    for entry in roots:
        pending, seen, required, provided = [entry], set(), set(), set()
        while pending:
            name = pending.pop()
            if name in seen:
                continue
            seen.add(name)
            if name not in objects:
                objects[name] = elf(root / name, name)
            deps, imports, exports = objects[name]
            required.update(imports)
            provided.update(exports)
            for dep in deps:
                if not re.fullmatch(r"[a-zA-Z0-9_.+-]+", dep) or dep in (".", ".."):
                    raise ValueError("invalid browser dependency")
                pending.append(LOADER if dep == LOADER.name else LIB / dep)
        if required - provided:
            raise ValueError("unresolved ARM browser imports in " + entry.name)
    if actual != set(objects) | {Path("launch")}:
        raise ValueError("unexpected or unused browser files")


if __name__ == "__main__":
    source()
