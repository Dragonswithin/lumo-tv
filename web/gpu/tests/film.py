#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare an isolated ARM view and offline app in the caller's private scratch.

Capture the complete stdout of a successful decoded run as TMPDIR/frames.bin.
With LUMO_WEB_SDK set to the folder holding sysroot, run python3 -BI film.py.
The only new outputs are film-view and film-test.bin. Never stage the fixture
in a release. Only the disposable sandbox may use film-view in place of view.

Use the offline film-test app. The built-in screen remains a separate check.
After the initial LWE1 page, R sends the next LWV1 picture, wrapping at twelve.
L ends visible video with LWX1 and resets the sequence. O plays all twelve at
24 Hz, then holds the last picture. O during playback pauses or resumes.
Keep input open until the final picture. EOF closes the visit.

The view requires the launcher's UI identity, PID namespace and filter. Exit
2 means a wrong app, arguments or sandbox, 3 means the frame file failed
verification, 4 means bad input and 5 means a write failed. It exercises
controlled frame transport without starting WebKit or decoding live media.
"""
import hashlib
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory


def main():
    os.umask(0o077)
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    info = scratch.stat()
    if scratch.parent != Path("/var/tmp") or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o700:
        raise SystemExit("use private foreground scratch")
    view, package = scratch / "film-view", scratch / "film-test.bin"
    if any(os.path.lexists(path) for path in (view, package)):
        raise SystemExit("refusing to replace test output")

    source = scratch / "frames.bin"
    info = source.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size != 1_036_872:
        raise SystemExit("expected twelve complete decoded records")
    frames = source.read_bytes()
    if hashlib.sha256(frames).hexdigest() != "b178cb936c8babd65f106bbd3f7c47769351bdcf7b33aefee19d35ddbeff2bf1":
        raise SystemExit("unexpected decoded frame bytes")

    here = Path(__file__).resolve().parent
    sdk = Path(os.environ.get("LUMO_WEB_SDK", scratch / "sdk")).resolve(strict=True)
    root = sdk / "sysroot"
    target = "arm-linux-gnueabihf"
    lib = root / "usr/lib" / target
    with TemporaryDirectory(dir=scratch) as temp:
        work = Path(temp)
        app = work / "assets"
        app.mkdir()
        (app / "index.html").write_text("<!doctype html><title>Offline film test</title>\n")
        (app / "frames.bin").write_bytes(frames)
        subprocess.run([sys.executable, "-BI", here.parents[1] / "pack.py", app,
                        "film-test", "Film test", work / "app.bin"], cwd=work, check=True)
        subprocess.run([
            "clang", f"--target={target}", "-mcpu=cortex-a9", "-mfpu=neon", "-mfloat-abi=hard",
            f"--sysroot={root}", f"--gcc-toolchain={root}/usr", "-fuse-ld=lld", "-std=gnu11",
            "-Os", "-fPIE", "-pie", "-fstack-protector-strong", "-D_FORTIFY_SOURCE=2",
            "-Wl,-z,relro,-z,now,-z,noexecstack", "-Wall", "-Wextra", "-Werror", "-s",
            f"-I{root}/usr/include/glib-2.0", f"-I{lib}/glib-2.0/include", f"-L{lib}",
            f"-Wl,-rpath-link,{lib}", here / "film.c", "-o", work / "view", "-lglib-2.0",
        ], cwd=work, check=True)
        os.link(work / "view", view)
        try:
            os.link(work / "app.bin", package)
        except BaseException:
            view.unlink()
            raise


if __name__ == "__main__":
    main()
