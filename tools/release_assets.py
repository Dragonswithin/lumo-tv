#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Stage and check public first-install assets. Never contact the TV or sign anything."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "start")]
import distribute
import release
import release_notices
import release_source as source
import sources
from release_source import require

SOURCE = "lumo-source.tar.gz"
HOST = "lumo-installer.tar.gz"
NOTICES = "lumo-notices.tar.gz"
REQUEST = "lumo-install.request"
PACKAGE = "lumo-install.bin"
RECORD = "release.json"
SUMS = "SHA256SUMS"
PROOF = SUMS + ".sig"
ASSETS = {SOURCE, HOST, NOTICES}
SIZES = {
    SOURCE: source.MAX_SOURCE, HOST: 2 << 20, NOTICES: 16 << 20, RECORD: 1 << 16,
    REQUEST: distribute.MESSAGE, PACKAGE: distribute.MESSAGE + distribute.PROOF,
    SUMS: 1024, PROOF: distribute.PROOF,
}


def folder(root, names):
    require(not root.is_symlink() and {p.name for p in root.iterdir()} == names, "unexpected asset inventory")
    return {name: release.read(root / name, SIZES[name], single=True) for name in names}


def save(root, files):
    root.mkdir(mode=0o700)
    created = []
    try:
        for name, data in sorted(files.items()):
            require(0 < len(data) <= SIZES[name], "invalid asset size")
            distribute.save(root / name, data)
            created.append(root / name)
    except BaseException:
        for path in created:
            path.unlink(missing_ok=True)
        root.rmdir()
        raise


def policy(key, number):
    distribute.header(number)
    require(len(key) == 64 and all(ch in "0123456789abcdefABCDEF" for ch in key)
            and int(key, 16), "expected the trusted Ed25519 public key in hex")


def record(files, info, key, number):
    result = {
        "model": "M60-D1", "firmware": "11.0.120.1-1", "layout": "reversible",
        "number": int(number), "public_key_sha256": source.sha(bytes.fromhex(key)),
        "system": info, "assets": {name: source.sha(files[name]) for name in ASSETS},
    }
    return (json.dumps(result, sort_keys=True, indent=2) + "\n").encode("ascii")


def inputs(cache, work):
    # Exclude every other archive and Cargo package, including earlier
    # versions that could accidentally satisfy a wildcard in a C build.
    output = work / "cache"
    output.mkdir()
    for lock in ("fallback.lock", "base-fonts.lock"):
        for line in (ROOT / "tools" / lock).read_text().splitlines():
            digest, size, url = line.split()
            name = url.split("/")[-1]
            sources.check(cache / name, int(size), digest)
            shutil.copyfile(cache / name, output / name)
    vendor = cache / "vendor"
    require(not vendor.is_symlink(), "linked vendor directory")
    sources.base_vendor(vendor)
    (output / "vendor").mkdir()
    for name in sources.locked_packages(sources.BASE):
        shutil.copytree(vendor / name, output / "vendor" / name, symlinks=True)
    return output


def prepare(cache, work, key, number):
    files = source.extracted(ROOT)
    build = work / "programs"
    home = work / "home"
    home.mkdir()
    # Resolve the selected compiler before giving Cargo an empty home.
    # A rustup proxy would otherwise look for a default in that home.
    compiler = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()) / "bin"
    path = os.pathsep.join((str(compiler), os.environ["PATH"]))
    env = {
        "PATH": path, "HOME": str(home), "TMPDIR": str(work),
        "LC_ALL": "C", "TZ": "UTC", "SOURCE_DATE_EPOCH": "0",
        "PYTHONDONTWRITEBYTECODE": "1", "CARGO_NET_OFFLINE": "true", "CARGO_BUILD_JOBS": "4",
        "LUMO_RELEASE_PUBLIC_KEY": key.lower(), "LUMO_RELEASE_NUMBER": number,
        "LUMO_SOURCES": str(inputs(cache, work)), "OUT": str(build),
    }
    subprocess.run(["bash", "tools/base.sh", "build-base"], env=env, check=True, cwd=ROOT)
    request = distribute.header(number) + release.read(build / "lumo-system.tar", release.MAX_RELEASE)
    info, system = distribute.inspect(request, number)
    require((build / "lumo-start").read_bytes() == system["bin/lumo-start"], "wrong starter")
    host = {name: files["start/" + name] for name in source.INSTALLER}
    host["README.md"] = files["docs/release.md"]
    host["LICENSE"] = files["LICENSE"]
    notices = release_notices.collect(env, work, build, files)
    require(files == source.extracted(ROOT), "source changed during build")
    outputs = {
        REQUEST: request, SOURCE: source.source_archive(files),
        HOST: source.packed("lumo-installer", host), NOTICES: source.packed("lumo-notices", notices),
    }
    outputs[RECORD] = record(outputs, info, key, number)
    return outputs


def finish(stage, detached, key, number):
    assets = folder(stage, ASSETS | {RECORD, REQUEST})
    message = assets.pop(REQUEST)
    proof = release.read(detached, distribute.PROOF, single=True)
    info, _ = distribute.verify(message, proof, key, number)
    require(assets[RECORD] == record(assets, info, key, number), "incorrect build record")
    assets[PACKAGE] = message + proof
    assets[SUMS] = source.checksums(assets)
    return assets


def check(root, key, number):
    assets = folder(root, ASSETS | {RECORD, PACKAGE, SUMS, PROOF})
    sums = assets.pop(SUMS)
    distribute.verify_signature(sums, assets.pop(PROOF), key)
    require(sums == source.checksums(assets), "asset checksum mismatch")
    data = assets[PACKAGE]
    info, _ = distribute.verify(data[:-distribute.PROOF], data[-distribute.PROOF:], key, number)
    require(assets[RECORD] == record(assets, info, key, number), "incorrect release record")
    return info["version"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    steps = parser.add_subparsers(required=True, dest="step")
    export = steps.add_parser("source", help="export the reviewed Git tree from the current repository")
    export.add_argument("tree")
    export.add_argument("archive", type=Path)
    build = steps.add_parser("build", help="run in a fresh source export with a separate dependency cache")
    build.add_argument("--cache", type=Path, required=True)
    build.add_argument("output", type=Path)
    pair = steps.add_parser("finish", help="seal a checked detached signature and prepare the asset list")
    pair.add_argument("stage", type=Path)
    pair.add_argument("signature", type=Path)
    pair.add_argument("output", type=Path)
    verify = steps.add_parser("check", help="check both signatures and the exact asset inventory")
    verify.add_argument("folder", type=Path)
    for command in (build, pair, verify):
        command.add_argument("--key", required=True, help="independently trusted Ed25519 public key in hex")
        command.add_argument("--number", required=True, help="expected positive release number")
    args = parser.parse_args()
    os.umask(0o077)
    if args.step == "source":
        data = source.exported(args.tree)
        distribute.save(args.archive, data)
        print("Source SHA-256", source.sha(data))
        return
    policy(args.key, args.number)
    if args.step == "check":
        print("Verified release", check(args.folder, args.key, args.number))
        return
    require(not os.path.lexists(args.output), "use a new asset folder")
    if args.step == "build":
        scratch = Path(os.environ.get("TMPDIR", "/var/tmp")).resolve()
        if not scratch.is_relative_to("/var/tmp"):
            scratch = Path("/var/tmp")
        with tempfile.TemporaryDirectory(prefix="lumo-release.", dir=scratch) as temp:
            ready = prepare(args.cache, Path(temp), args.key, args.number)
        save(args.output, ready)
        print("Review before offline signing", REQUEST)
    else:
        save(args.output, finish(args.stage, args.signature, args.key, args.number))
        print("Check before requesting a separate signature for", SUMS)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, tarfile.TarError, subprocess.CalledProcessError) as error:
        sys.exit(f"lumo release assets: {error}")
