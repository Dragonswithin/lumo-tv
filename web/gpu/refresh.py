#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Stage just the window renderer in an existing private viewer 3 engine."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from gpu import verify
from install import check, support, upgrade_pair, verified_engine


def stage(previous, gpu, output, lib):
    check(not os.path.lexists(output), "choose a new engine folder")
    engine, original = verified_engine(previous)
    files = engine["files"]
    check(engine.get("viewer") == 3 and
          {name: run for name, _, run, _ in files if name.startswith("gpu/")} ==
          {"gpu/boot": True, "gpu/renderer": True, "gpu/libMali.so": False,
           "gpu/liblumo_window.so": False}, "expected a window renderer in viewer 3")
    verify.check("window", gpu, lib)
    renderer = support.read(gpu / "renderer", 96 << 20, single=True)
    driver = sha256(support.read(gpu / "libMali.so", 96 << 20)).hexdigest()
    with TemporaryDirectory(dir=output.parent) as scratch:
        kept, target = Path(scratch) / "gpu", Path(scratch) / "engine"
        kept.mkdir(mode=0o700)
        target.mkdir(mode=0o700)
        whole = sha256()
        with (support.checked_file(previous / "engine.bin", 224 << 20, single=True) as source,
              (target / "engine.bin").open("xb") as out):
            for row in files:
                name, size, _, digest = row
                data = source.read(size)
                check(len(data) == size and sha256(data).hexdigest() == digest, "engine changed")
                if name == "gpu/libMali.so":
                    check(driver == digest, "different graphics driver")
                if name == "gpu/renderer":
                    data = renderer
                    row[1], row[3] = len(data), sha256(data).hexdigest()
                if name.startswith("gpu/"):
                    (kept / Path(name).name).write_bytes(data)
                out.write(data)
                whole.update(data)
        # Test the new object against the actual old launcher, adapter and
        # driver. The build's other three files never enter the new engine.
        verify.check("window", kept, lib)
        engine["sha256"] = whole.hexdigest()
        (target / "engine.json").write_text(json.dumps(engine, separators=(",", ":")) + "\n")
        before, after, raw = upgrade_pair(previous, target)
        changed = [a[0] for a, b in zip(before["files"], after["files"], strict=True) if a != b]
        check(raw == original and changed == ["gpu/renderer"], "unexpected engine difference")
        check(not os.path.lexists(output), "engine destination appeared during staging")
        target.rename(output)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("previous", "gpu", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    stage(args.previous.absolute(), args.gpu.absolute(), args.output.absolute(),
          Path(os.environ["LUMO_GPU_LIB"]))
