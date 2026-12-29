#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Rebuild the f410 source in private scratch and instrument its CPU menu."""
import argparse
from hashlib import sha256
import os
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from main_pins import MAIN as CLI

ROOT = Path(__file__).resolve().parents[4]
ARCHIVE = Path.home() / ".local/share/lumo-tv/releases/cast-software-f410fb5604b2"
REVISION = "be79f5e52bd4f2e58c8d916a7d78f38c7a05d2ce"
PATCH = "c0d6c1cfa95786f186f48cb4cab70561f6518fb1e690aee87095cb07e5f734a3"
TIMING = "20f892ffe643f88836a323d924997a77262fd664b806d38677df3f8f9e5e37ce"
CPU_PATCH = "6f1d930357b399bbbfcb37465e73b177b6a0b92e29ef6dd88127810efe20393f"
BASELINE = "d5ac2b100a7353f5a305853610e6c7974dc625a1b7abc76485d04a1a6e261b94"
CONTROL = "9b56ab7ddd4150394c0e647bfd0f8641d51718033bf2dfb61b16560ffcda9be4"
ORIGINAL = {
    "main.rs": "ce9ebbc099b53dacc2b30843340f4162d058d1923ceddfff600e024575a14c5a",
    "screen.rs": "23f796158cbedee49e2a95c094c53d234715a7e15654b16ab11d58a3e552569c",
    "tv.rs": "4ea9bc5a6148e80ee923c2902ead7cde503a2b96ccdde880cfff9aa6db3dca45",
    "tv/talk.rs": "c948d4501afb950f5d5dd7b1e53622ffbf7fb106571a40dd4222fbfb31a4293d",
}


def checked(path, digest, maximum=128 * 1024):
    info = path.lstat()
    if (path.resolve(strict=True) != path or not stat.S_ISREG(info.st_mode)
            or info.st_nlink != 1 or info.st_uid != os.getuid() or info.st_size > maximum):
        raise SystemExit(f"Unexpected source path for {path.name}")
    data = path.read_bytes()
    pins = digest if isinstance(digest, tuple) else (digest,)
    if sha256(data).hexdigest() not in pins:
        raise SystemExit(f"Unexpected source content for {path.name}")
    return data


def check_tree(folder, expected):
    """Pin every source name, executable bit and byte, including the receiver."""
    digest = sha256()
    for path in sorted(folder.rglob("*")):
        info = path.lstat()
        if stat.S_ISDIR(info.st_mode):
            continue
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise SystemExit("Unexpected source entry")
        digest.update(path.relative_to(folder).as_posix().encode() + b"\0")
        digest.update(bytes([bool(info.st_mode & 0o111)]))
        digest.update(sha256(path.read_bytes()).digest())
    if digest.hexdigest() != expected:
        raise SystemExit("Unexpected source tree")


def restore(folder):
    checked(ARCHIVE / "revision", sha256((REVISION + "\n").encode()).hexdigest(), 41)
    patch = checked(ARCHIVE / "source.patch", PATCH, 1024 * 1024)
    # No ambient index, alternate work tree, replacement objects or user
    # configuration. Apply the verified patch in a fresh unversioned tree.
    env = dict(PATH=os.environ["PATH"], TMPDIR=str(folder.parent),
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL="/dev/null",
               GIT_NO_REPLACE_OBJECTS="1", GIT_CEILING_DIRECTORIES=str(folder.parent))
    source = folder.parent / "original.tar"
    subprocess.run(["git", "archive", "--format=tar", "-o", source, REVISION],
                   cwd=ROOT, env=env, check=True)
    folder.mkdir(mode=0o700)
    with tarfile.open(source) as tar:
        if not all(item.isdir() or item.isfile() for item in tar):
            raise SystemExit("Unexpected archive entry")
        tar.extractall(folder, filter="data")
    subprocess.run(["git", "apply", "--whitespace=nowarn", "-"],
                   input=patch, cwd=folder, env=env, check=True)
    check_tree(folder, BASELINE)


def original_timing(scratch):
    # The later handoff counters must stay out of the CPU comparison.
    # Recover only the new file from the original instrumented release.
    name = "base/src/screen/timing.rs"
    source = ARCHIVE.parent / "menu-cpu-817ba47a89c3/source.patch"
    if not os.path.lexists(source):
        return checked(ROOT / name, TIMING)
    patch = checked(source, CPU_PATCH, 1024 * 1024)
    env = dict(PATH=os.environ["PATH"], GIT_CONFIG_NOSYSTEM="1",
               GIT_CONFIG_GLOBAL="/dev/null", GIT_CEILING_DIRECTORIES=str(scratch))
    with TemporaryDirectory(dir=scratch) as tmp:
        subprocess.run(["git", "apply", "--include=" + name, "-"],
                       cwd=tmp, check=True, input=patch, env=env)
        return checked(Path(tmp) / name, TIMING)


def overlay(folder):
    src = folder / "base/src"
    files = {name: checked(src / name, pin).decode() for name, pin in ORIGINAL.items()}
    if os.path.lexists(src / "screen") or os.path.lexists(src / "graphics.rs"):
        raise SystemExit("Expected a fresh CPU-only base")
    timing = original_timing(folder.parent)
    cli = checked(ROOT / "base/src/main.rs", CLI).decode()

    def change(name, before, after):
        if files[name].count(before) != 1:
            raise SystemExit(f"Unexpected anchor in {name}")
        files[name] = files[name].replace(before, after)

    # Keep f410's supervisor intact. Only borrow the help line and the
    # early read-only command that returns before supervisor startup.
    usage = 'const HELP: &str = "usage: lumo-base [settings=FOLDER]\n'
    start = '    if arguments == ["graphics"] {\n'
    settings = '    let Ok(settings) = settings(&arguments) else {\n'
    change("main.rs", usage, usage + cli.split(usage)[1].splitlines(keepends=True)[0])
    change("main.rs", settings, cli[cli.index(start):cli.index(settings)] + settings)
    change("screen.rs", "use crate::canvas::Canvas;", """// Shared counters also describe GPU motion in the comparison build.
#[allow(dead_code)]
mod timing;

use crate::canvas::Canvas;""")
    change("screen.rs", "use std::time::{Duration, Instant};",
           "use std::time::{Duration, Instant};\npub(crate) use timing::Timing;")
    change("screen.rs", "    scene: Scene,", "    scene: Scene,\n    scene_cost: timing::Cost,")
    change("screen.rs", "            scene: Scene::default(),",
           "            scene: Scene::default(),\n            scene_cost: timing::Cost::default(),")
    change("screen.rs", "        self.welcome &=", "        let start = Instant::now();\n        self.welcome &=")
    change("screen.rs", "        self.keyboard = tv.keyboard().cloned();",
           "        self.keyboard = tv.keyboard().cloned();\n        self.scene_cost.add(start.elapsed());")
    change("screen.rs", """        let next = self.view.draw_with(canvas, &self.scene, keyboard, now);
        match self.layer.update(&mut self.canvas) {""", """        tv.timing.scene = self.scene_cost;
        let start = Instant::now();
        let next = self.view.draw_with(canvas, &self.scene, keyboard, now);
        let draw = start.elapsed();
        let start = Instant::now();
        let shown = self.layer.update(&mut self.canvas);
        let result = tv
            .timing
            .exchange(timing::Path::Canvas, draw, start, Instant::now(), shown);
        tv.timing.follow(now, next, None);
        match result {""")
    change("tv.rs", "pub struct Tv {", "pub struct Tv {\n    pub(crate) timing: crate::screen::Timing,")
    change("tv.rs", "            asleep: false,", "            timing: Default::default(),\n            asleep: false,")
    change("tv.rs", "        *self = Self {\n            asleep,", """        self.timing.follow(now, None, None);
        *self = Self {
            timing: self.timing,
            asleep,""")
    change("tv/talk.rs", "//!   cannot see it, see `report`.", """//!   cannot see it, see `report`.
//! - `{"order":"graphics"}` reads the base's cumulative local display counters.""")
    change("tv/talk.rs", '            "input" => Some((',
           '            "graphics" => Some(("graphics", self.timing.report())),\n            "input" => Some((')
    change("tv/talk.rs", '"input" | "web" => Ok(None),', '"input" | "web" | "graphics" => Ok(None),')

    (src / "screen").mkdir()
    (src / "screen/timing.rs").write_bytes(timing)
    for name, text in files.items():
        (src / name).write_text(text)


def prepare(destination):
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or not scratch.name.startswith("project-step.")
            or scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700
            or destination.absolute() != scratch / "menu-control" or os.path.lexists(destination)):
        raise SystemExit("Use a new $TMPDIR/menu-control inside project_step.py")
    with TemporaryDirectory(dir=scratch) as stage:
        folder = Path(stage) / "copy"
        restore(folder)
        overlay(folder)
        check_tree(folder, CONTROL)
        folder.rename(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    os.umask(0o077)
    prepare(parser.parse_args().destination)
