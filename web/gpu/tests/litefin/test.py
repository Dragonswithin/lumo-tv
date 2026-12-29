#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare the offline packages and exercise Litefin's direct-play URL builder."""
import argparse
from itertools import product
import json
import os
from pathlib import Path
from shutil import copytree
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build import CLIP, HERE, build, digest, package


def check_loopback(control, data):
    # Use this run's matching direct build, including any TV layout changes.
    # Repack it with only the three permitted differences and compare every byte.
    url = b"https://127.0.0.1:18443/clip.mp4"
    with TemporaryDirectory(dir=control.parent) as temp:
        expected = copytree(control, Path(temp) / "reference")
        clip = expected / "clip.mp4"
        assert digest(clip.read_bytes()) == CLIP
        clip.unlink()
        for name, old, new in (
            ("offline.js", b"lumo-app://app-litefin/clip.mp4", url),
            ("index.html", b"media-src 'self';", b"media-src " + url + b";"),
        ):
            path = expected / name
            before = path.read_bytes()
            assert before.count(old) == 1
            path.write_bytes(before.replace(old, new))
        assert data == package(expected, "litefin", "Litefin Playback Lab", online=False)


def check(archive, folder):
    for tv, play, direct, cold, loopback in product((False, True), repeat=5):
        if tv and play and direct and not cold and not loopback:
            continue
        try:
            build(archive, folder, tv=tv, play=play, direct=direct, cold=cold,
                  loopback=loopback, two_titles=True)
        except ValueError as e:
            assert str(e) == "--two-titles requires only --tv --play --direct"
        else:
            raise AssertionError("accepted --two-titles outside the local direct fixture")
    for tv, play, direct in product((False, True), repeat=3):
        if tv and play and direct:
            continue
        try:
            build(archive, folder, tv=tv, play=play, direct=direct, loopback=True)
        except ValueError as e:
            assert str(e) == "--loopback requires --tv --play --direct"
        else:
            raise AssertionError("accepted --loopback outside the direct TV playback fixture")
    for tv, play in ((False, False), (True, False), (False, True)):
        try:
            build(archive, folder, tv=tv, play=play, direct=True)
        except ValueError as e:
            assert str(e) == "--direct requires --tv --play"
        else:
            raise AssertionError("accepted --direct outside the TV playback fixture")

    versions = {
        "motion": "2b3df8922f18e939882ca5c0af3c6443aa46d8ee3b202335554d033510442a4a",
        "tv": "8ad628eec1fc49ad06cd1fe6df9a6adadbc8c98e747f50583b223eb486ee04d5",
        "play": "3a739380b108e1a231af269373d5dbfc55abb5db92bd6e15a83ea70c2f2eda21",
        "cold": "1271da2f6276c779b4e82920b575d97cfbe1e17818a1604ffe737898a9fe7e1c",
        "direct": "21d3573bed6206afd7ee618ea5d41bc6359d4e2eb0e5d0bb3af17adf03599727",
        "direct-two-titles": "26c67b9a76b53165d047b19b049a29478373812b15e569d68e5efab1a5fa8c63",
        "direct-cold": "e9a14cfebb7e4b7f1db04337611a163d7034b0788db8891c340db815befd1dd1",
    }
    tv = folder / "tv"
    for name in (*versions, "loopback", "loopback-cold"):
        site = folder / name
        site.mkdir()
        play = name not in ("motion", "tv")
        two_titles = name == "direct-two-titles"
        loopback = name.startswith("loopback")
        direct, cold = loopback or name.startswith("direct"), name.endswith("cold")
        data = build(archive, site, tv=name != "motion", play=play, cold=cold,
                     direct=direct, loopback=loopback, two_titles=two_titles)
        if name in versions:
            assert digest(data) == versions[name], name
        header = json.loads(data.partition(b"\n")[0])
        assert header["id"] == "litefin" and not header["online"] and "remember" not in header
        assert len(header["files"]) == (175 if play and not loopback else 174)
        if not play:
            continue
        if loopback:
            assert not (site / "clip.mp4").exists()
            assert all(path != "clip.mp4" and sha != CLIP for path, _, _, sha in header["files"])
        else:
            assert digest((site / "clip.mp4").read_bytes()) == CLIP
        for old in tv.rglob("*"):
            if not old.is_file() or old == tv / "offline.js":
                continue
            new = (site / old.relative_to(tv)).read_bytes()
            if old == tv / "index.html":
                policy = b" media-src 'self';" if direct else b" media-src blob:;"
                if loopback:
                    policy = b" media-src https://127.0.0.1:18443/clip.mp4;"
                assert new.count(b"connect-src 'self';") == new.count(b"connect-src") == 1
                assert new.count(policy) == new.count(b"media-src") == 1
                new = new.replace(policy, b"")
            assert new == old.read_bytes(), old.name
        mock = (site / "offline.js").read_bytes()
        flags = []
        if loopback:
            check_loopback(folder / name.replace("loopback", "direct"), data)
            flags.extend(["--direct", "--loopback"])
        elif direct:
            assert mock.count(b"lumo-app://app-litefin/clip.mp4") == 1
            assert all(term not in mock for term in (b"window.fetch.bind", b"createObjectURL",
                                                     b"new Blob", b"http:", b"https:", b"wss:"))
            flags.append("--direct")
        if two_titles:
            with TemporaryDirectory(dir=folder) as temp:
                expected = copytree(folder / "direct", Path(temp) / "reference")
                (expected / "offline.js").write_bytes(mock)
                assert data == package(expected, "litefin", "Litefin Playback Lab", online=False)
            flags.append("--two-titles")
        if cold:
            wait = b"\n        await new Promise(r => setTimeout(r, 2500));"
            warm = folder / (name.removesuffix("-cold") if direct else "play")
            assert mock.count(wait) == 1
            assert mock.replace(wait, b"") == (warm / "offline.js").read_bytes()
            flags.append("--cold")
        subprocess.run(["node", HERE / "test.mjs", *flags], cwd=site, check=True, timeout=15,
                       env={"PATH": os.environ["PATH"], "HOME": str(folder), "TMPDIR": str(folder)})
    print("Verified nine offline variants, exact mock and loopback changes and unchanged TV client modules.", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    scratch = Path(os.environ.get("TMPDIR", "")).resolve(strict=True)
    if (not __debug__ or scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
            or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        parser.error("use the foreground scratch wrapper with Python assertions enabled")
    os.umask(0o077)
    with TemporaryDirectory(dir=scratch) as temp:
        check(args.archive, Path(temp))
