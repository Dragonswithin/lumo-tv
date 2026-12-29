#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare an offline Immich Lite timeline for a disposable guest."""
import argparse
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2]))
from pack import digest, package, publish
from trials import TRIALS, tv_layout, web_files


IPK = "24ae6c6864be94c95dcf75442422bcb4ebd05d8352ad8617ad2863f7f65e5b5e"
ORIGINAL = "6f5226ccf42a3b104e8926d2344201b657e7d9391932462c804f669e8765b439"
APP = "immich-lite"
COUNT = 40
HEAD = b"""<head><meta http-equiv="Content-Security-Policy"
content="default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline';
img-src 'self' data:; connect-src 'none'; base-uri 'none'; form-action 'none'">
<script src="offline.js" data-count="%d"></script>"""


def build(archive, site, *, tv=False):
    trial = TRIALS[APP]
    if (trial.version, trial.source, trial.result) != ("0.3.2", IPK, ORIGINAL):
        raise ValueError("the lab requires the reviewed Immich Lite 0.3.2 trial")
    if not archive.is_file() or archive.stat().st_size > 8 << 20:
        raise ValueError("expected a local Immich Lite 0.3.2 IPK")
    raw = archive.read_bytes()
    if digest(raw) != IPK:
        raise ValueError("unexpected Immich Lite publisher archive")
    data = subprocess.run(["bsdtar", "-xOf", "-", "data.tar.gz"],
                          input=raw, stdout=subprocess.PIPE, check=True).stdout
    web_files(data, site, trial.root)
    if digest(package(site, APP, trial.title, online=True)) != ORIGINAL:
        raise ValueError("the original Immich Lite package changed")

    index = site / "index.html"
    page = index.read_bytes()
    if page.count(b"<head>") != 1:
        raise ValueError("unexpected Immich Lite entry page")
    page = page.replace(b"<head>", HEAD % COUNT)
    index.write_bytes(tv_layout(page, APP) if tv else page)
    with (site / "offline.js").open("xb") as out:
        out.write((HERE / "offline.js").read_bytes())
    # Immich asks for thumbnail and preview sizes at the same path.
    # Use a numbered synthetic landscape so focus is visible after Back.
    for n in range(1, COUNT + 1):
        folder = site / "offline" / "api" / "assets" / f"{n:02}"
        folder.mkdir(parents=True)
        picture = f"""<svg xmlns="http://www.w3.org/2000/svg" width="640" height="480">
<rect width="640" height="480" fill="hsl({n * 41 % 360},49%,38%)"/>
<circle cx="{80 + n * 139 % 480}" cy="{80 + n * 17 % 148}" r="62" fill="#ffe6a0"/>
<path d="M0 300 L210 135 L640 366 V480 H0Z" fill="#344561"/>
<path d="M0 378 L455 195 L640 350 V480 H0Z" fill="#132539"/>
<text x="44" y="430" font-size="96" font-family="sans-serif" fill="#fff">{n:02}</text>
</svg>"""
        (folder / "thumbnail").write_bytes(picture.encode("ascii"))
    return package(site, APP, "Immich Motion Lab", online=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tv", action="store_true", help="apply the reviewed TV layout and cover cache")
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        scratch = Path(os.environ.get("TMPDIR", "")).resolve(strict=True)
        if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
                or stat.S_IMODE(scratch.stat().st_mode) != 0o700
                or not args.output.resolve().is_relative_to(scratch)):
            raise ValueError("write the fixture inside private project_step scratch")
        with TemporaryDirectory(dir=scratch, prefix="immich.") as temp:
            data = build(args.archive, Path(temp), tv=args.tv)
        publish(args.output, data)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.error(str(exc))
    print(digest(data))


if __name__ == "__main__":
    main()
