#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Verify and consume exactly the private four-file WPE build for the local clip."""
import hashlib
import os
from pathlib import Path
import shutil
import stat
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build import LIB, elf

scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
if sys.argv[1:] not in ([], ["--platform"]):
    raise SystemExit("Use engine.py [--platform].")
variant = "platform" if sys.argv[1:] else "external"
source = scratch / f"wpe-{variant}"
root = Path.cwd() / "test/payload"
if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
        or stat.S_IMODE(scratch.stat().st_mode) != 0o700 or source.is_symlink()
        or not root.resolve(strict=True).is_relative_to(scratch)
        or not Path.cwd().name.startswith("movie.")):
    raise SystemExit("Use the private trial builder.")

libs = root / "foreground" / LIB
webkit = "libWPEWebKit-2.0.so.1"
files = {
    webkit: libs,
    "libWPEInjectedBundle.so": libs / "wpe-webkit-2.0/injected-bundle",
    "WPEWebProcess": root / "child-bin",
    "WPENetworkProcess": root / "child-bin",
}
manifest = source / "SHA256SUMS"
if manifest.is_symlink() or not manifest.is_file() or manifest.stat().st_size > 512:
    raise SystemExit("Invalid private WPE manifest.")
checks = manifest.read_text().splitlines()
if (len(checks) != len(files) or {p.name for p in source.iterdir()} != files.keys() | {"SHA256SUMS"}):
    raise SystemExit("Unexpected contents in the WPE stage.")
for name, directory in files.items():
    src, dest = source / name, directory / name
    if (src.is_symlink() or not src.is_file() or not 0 < src.stat().st_size <= 96 * 1024 * 1024
            or not dest.is_file() or dest.is_symlink() or not dest.resolve().is_relative_to(root)):
        raise SystemExit("Unexpected private WPE input " + name)
    data = src.read_bytes()
    if name.startswith("lib"):  # runtime/worker.c stays in the place of the two programs
        shutil.copyfile(src, dest)
        dest.chmod(0o644)
    if hashlib.sha256(data).hexdigest() + "  " + name not in checks:
        raise SystemExit("Changed WPE input " + name)
    # A stale or mixed stage must fail even if its manifest was regenerated.
    # Only the hooked WebKit library carries these private identifiers.
    markers = (b"LUMO_WPE_EXTERNAL", b"lumo-sample", b"lumoframes")
    expected = name == webkit and variant == "external"
    if (any((marker in data) != expected for marker in markers)
            or (name == webkit and (b"WEBKIT_GST_HOLE_PUNCH_QUIRK" not in data
                                    or b"bcmnexus" not in data))):
        raise SystemExit("Wrong WPE media variant.")
    del data

# Resolve each root separately against the exact guest files, including
# versioned symbols. An export from an unrelated plugin cannot help.
cache = {}
for entry in [d / n for n, d in files.items()] + [root / "foreground/view"]:
    required, provided, seen = set(), set(), set()
    pending = [entry]
    while pending:
        path = pending.pop()
        if path in seen:
            continue
        seen.add(path)
        if path not in cache:
            if path.is_symlink() or not path.is_file() or not path.resolve().is_relative_to(root):
                raise SystemExit("Missing private runtime dependency " + path.name)
            cache[path] = elf(path, library=path.parent in (libs, libs.parent),
                              allow_origin=path.parent == libs and path.name not in files)
        needs, imports, exports = cache[path]
        required.update(imports)
        provided.update(exports)
        for name in needs:
            if Path(name).name != name:
                raise SystemExit("Unexpected library path")
            pending.append((libs.parent if name == "ld-linux-armhf.so.3" else libs) / name)
    if required - provided:
        raise SystemExit(f"Unresolved imports in {entry.name} {sorted(required - provided)[:5]}")
print(f"Verified {variant} WPE and viewer against {len(cache)} ARM objects.")
