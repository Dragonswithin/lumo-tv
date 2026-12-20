"""Rebuild only the two tested M60-D1 managers from your own files."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import resource
import shutil
import subprocess
import tempfile


SOURCE = Path(__file__).resolve().parent
PINS = json.loads((SOURCE / "input-sha256.json").read_text())
FROZEN = {
    "workers": (2319376, 17432),
    "websocket": (4709924, 17326),
}
BUILDS = {
    "workers": ("cloud", "48637792e4b7369cd9789c30466830d8e34de1bc238d84c67619d78a4f9c9daa"),
    "websocket": ("both", "8b31c5f1d09b1b5f319081a22ff9d1f76437593c572b99408cae14c5abf764e9"),
}


def checked(name, data, expected):
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"Different {name}. Only the verified release is supported.")
    return data


def inputs():
    yield "system/bin/scpl/bin/manage", PINS["manager"]
    for name, digest in PINS["runtime"].items():
        yield "lib/" + name, digest
    for name, digest in PINS["system"].items():
        yield "system/lib/" + name, digest


def prepare(stock, work):
    lib, lab = work / "lib", work / "lab"
    lib.mkdir()
    lab.mkdir()
    (work / "out").mkdir()
    for path, digest in inputs():
        source = stock / path
        if not source.is_file() or source.is_symlink():
            raise ValueError(f"Expected a local regular file at {path}")
        data = checked(path, source.read_bytes(), digest)
        if path == "system/bin/scpl/bin/manage":
            manager = data
        else:
            folder = lib if path.startswith("lib/") else lab
            (folder / source.name).write_bytes(data)
    for alias, name in PINS["aliases"].items():
        (lib / alias).symlink_to(name)
    (lab / "libz.so.1").symlink_to("libz.so.1.2.8")
    for name, (offset, length) in FROZEN.items():
        (lab / (name + ".pycdata")).write_bytes(manager[offset:offset + length])
    return manager


def compile_runner(work, compiler):
    subprocess.run([
        compiler, "-std=gnu99", "-Wall", "-Wextra", "-Werror", "-fPIE", "-pie",
        "-O2", "-march=armv7-a", "-mfloat-abi=softfp", "-mfpu=vfpv3-d16",
        "-Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3", "-Wl,-z,relro,-z,now",
        "-o", work / "lab/entry", SOURCE / "entry.c", "-ldl",
    ], check=True)


def run(work, program):
    shutil.copyfile(program, work / "lab/bench.py")
    subprocess.run([
        "bwrap", "--unshare-all", "--clearenv", "--new-session", "--die-with-parent",
        "--cap-drop", "ALL", "--proc", "/proc", "--dev", "/dev",
        "--ro-bind", "/usr/bin/qemu-arm-static", "/qemu",
        "--ro-bind", work / "lib", "/lib", "--ro-bind", work / "lab", "/lab",
        "--ro-bind", SOURCE, "/src", "--bind", work / "out", "/out",
        "--dir", "/etc", "--tmpfs", "/tmp", "--chdir", "/lab",
        "--setenv", "HOME", "/tmp", "/qemu", "-E", "LD_LIBRARY_PATH=/lab:/lib",
        "/lab/entry",
    ], timeout=90, check=True)


def package(manager, out):
    result = {}
    current = bytearray(checked("manager", manager, PINS["manager"]))
    for module, (name, digest) in BUILDS.items():
        offset, size = FROZEN[module]
        data = (out / (module + ".pycdata")).read_bytes()
        if len(data) != size:
            raise ValueError(f"Wrong size for {module}")
        current[offset:offset + size] = data
        result[name] = checked(name, bytes(current), digest)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="Print the required paths relative to /")
    parser.add_argument("--stock", type=Path, default=Path("stock"))
    parser.add_argument("--output", type=Path, default=Path("managers"))
    parser.add_argument("--compiler", help="Path or name of a compatible ARMv7 GCC")
    args = parser.parse_args()
    if args.list:
        for name, _ in inputs():
            print(name)
        return
    if not args.compiler:
        parser.error("Supply --compiler with the ARM cross compiler")
    if args.output.exists() or args.output.is_symlink():
        parser.error("Choose a new output directory")
    os.umask(0o077)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    with tempfile.TemporaryDirectory(dir="/var/tmp", prefix="smartcast-") as tmp:
        work = Path(tmp)
        manager = prepare(args.stock, work)
        compile_runner(work, args.compiler)
        run(work, SOURCE / "rebuild.py")
        run(work, SOURCE / "verify.py")
        images = package(manager, work / "out")
        args.output.mkdir(mode=0o700)
        for name, data in images.items():
            path = args.output / ("manager-" + name)
            path.write_bytes(data)
            print(hashlib.sha256(data).hexdigest(), path)


if __name__ == "__main__":
    main()
