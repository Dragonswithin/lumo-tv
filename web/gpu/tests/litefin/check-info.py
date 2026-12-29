#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare the ordinary HTTPS guest and the isolated PlaybackInfo variant."""
from itertools import product
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build import HERE, build, digest, package


def check(archive, folder):
    for flags in product((False, True), repeat=6):
        if flags == (True, True, True, True, False, False):
            continue
        tv, play, direct, loopback, cold, two = flags
        try:
            build(archive, folder, tv=tv, play=play, direct=direct, loopback=loopback,
                  cold=cold, two_titles=two, playback_info=True)
        except ValueError as exc:
            assert str(exc).startswith("--playback-info requires")
        else:
            raise AssertionError("Expected only the explicit guest mode")

    for selected in (False, True):
        site = folder / ("candidate" if selected else "control")
        data = build(archive, site, tv=True, play=True, direct=True, loopback=True,
                     playback_info=selected)
        args = ["--direct", "--loopback"]
        if selected:
            args.append("--playback-info")
            # Repacking the control with only policy and mock changed must
            # reproduce every module byte and the same offline permission.
            control = folder / "control"
            entry = control / "index.html"
            original = b"connect-src 'self';"
            endpoint = b"https://127.0.0.1:18443/Items/00000000000000000000000000000101/PlaybackInfo"
            assert entry.read_bytes().count(original) == 1
            entry.write_bytes(entry.read_bytes().replace(original, original[:-1] + b" " + endpoint + b";"))
            (control / "offline.js").write_bytes((site / "offline.js").read_bytes())
            assert data == package(control, "litefin", "Litefin Playback Lab", online=False)
        print(site.name, len(data), digest(data), flush=True)
        subprocess.run(["node", HERE / "test.mjs", *args], cwd=site, check=True, timeout=15,
                       env={"PATH": os.environ["PATH"], "HOME": str(folder), "TMPDIR": str(folder)})


if __name__ == "__main__":
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (not __debug__ or scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
            or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("Use project_step.py with assertions enabled")
    with TemporaryDirectory(dir=scratch) as temp:
        check(scratch / "Litefin-2.12.0-webOS-Modern.ipk", Path(temp))
