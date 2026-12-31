#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare both browser trees from an existing ordinary ARM SDK. No ARM code runs."""
from contextlib import chdir
import filecmp
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[3]))
import notices
import stage
import wpe


def refuses(reason, run):
    try:
        run()
    except ValueError as error:
        if reason in str(error):
            return
        raise
    raise AssertionError("accepted " + reason)


def check(scratch, sdk, original):
    for name in ("sysroot", "mini", "bubble-test", "launch", "view", "relay", "worker"):
        Path(name).symlink_to(sdk / name)
    del os.environ["LUMO_WPE_PLATFORM"]
    old = set(stage.stage_browser())
    stock = stage.ROOT.rename("stock")
    os.environ["LUMO_WPE_PLATFORM"] = str(original)
    os.environ["LUMO_WEB_GPU"] = "off"
    refuses("viewer 3 only", wpe.source)
    os.environ["LUMO_WEB_GPU"] = "window"
    current = set(stage.stage_browser())
    if not current < old:
        raise AssertionError("expected a smaller dependency set without new libraries")
    for path in stage.ROOT.rglob("*"):
        relative = path.relative_to(stage.ROOT)
        if path.is_file() and relative not in wpe.FILES:
            if not filecmp.cmp(path, stock / relative, shallow=False):
                raise AssertionError("changed " + relative.name)
    print(f"Verified ordinary viewer and relays. Removed {len(old - current)} dependencies.")

    plugin = stage.ROOT / wpe.LIB / "gstreamer-1.0/libgstlumolab.so"
    plugin.parent.mkdir()
    plugin.touch()
    refuses("unused browser files", lambda: wpe.verify(stage.ROOT))
    plugin.unlink()
    view = stage.UI / "view"
    data = view.read_bytes()
    view.write_bytes(data.replace(b"GLIBC_2.4", b"GLIBC_0.0"))
    refuses("unresolved ARM browser imports", lambda: wpe.verify(stage.ROOT))
    view.write_bytes(data + b"/wire/video")
    refuses("media experiment", lambda: wpe.verify(stage.ROOT))

    # Corrupt only our own copies of the library's four files.
    with tempfile.TemporaryDirectory(dir=scratch) as folder:
        copy = Path(folder)
        for item in wpe.FILES:
            shutil.copy(original / item.name, copy)
        manifest = copy / "SHA256SUMS"
        shutil.copy(original / manifest.name, manifest)
        os.environ["LUMO_WPE_PLATFORM"] = folder
        wpe.source()
        (copy / "extra").touch()
        refuses("private --platform", wpe.source)
        (copy / "extra").unlink()
        child = copy / wpe.CHILDREN[0]
        child.unlink()
        child.symlink_to(original / child.name)
        refuses("unexpected private WPE file", wpe.source)
        child.unlink()
        shutil.copy(copy / wpe.CHILDREN[1], child)
        refuses("unreviewed NEON WebKit file", wpe.source)
        lines = manifest.read_text().splitlines()
        lines[1] = lines[2].split()[0] + "  " + child.name
        manifest.write_text("\n".join(lines) + "\n")
        refuses("unreviewed NEON WebKit manifest", wpe.source)
    notes = Path("notices")
    notes.mkdir()
    notices.local_webkit(notes)
    if len(list((notes / "common-licenses").iterdir())) != 7:
        raise AssertionError("missing license texts")
    print("Rejected wrong symbol versions, media fixtures, links, extra files and mixed children.")


if __name__ == "__main__":
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
            or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("Use private foreground scratch.")
    sdk = Path.cwd()
    with tempfile.TemporaryDirectory(dir=scratch) as folder, chdir(folder):
        check(scratch, sdk, wpe.source())
