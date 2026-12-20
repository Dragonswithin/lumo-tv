"""Run one explicit check or change over an existing SSH connection. No reboots."""

import argparse
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys

from acr import change as acr
from smartcast import build

ROOT = Path(__file__).resolve().parent
STOCK = Path("stock")
MANAGER = "system/bin/scpl/bin/manage"
LOGGER = "system/bin/StartS3LoggingClient.sh"
ORIGINAL = "fefb1a2ad2b50015d2aa3459ed2d0583ce9fc6d2f291cb04436e489e2c5b7454"
REPLACEMENT = "9a94e23b4f9ca091cdc4860fd0d4dcc91783e8d193fbad0670fcd9400a12458f"
STEPS = {
    "cloud": ("stock", "cloud"),
    "websocket": ("cloud", "both"),
    "undo-websocket": ("both", "cloud"),
    "undo-cloud": ("cloud", "stock"),
}


def ssh(host, command, payload=b"", capture=False):
    return subprocess.run(
        ["ssh", "-T", "-o", "StrictHostKeyChecking=yes", "-o", "ClearAllForwardings=yes",
         host, command], input=payload, stdout=subprocess.PIPE if capture else None, check=True
    ).stdout


def run(host, program, *args, payload=b""):
    # Keep stdin available for a binary transfer. Don't use a terminal.
    cmd = shlex.join(["/bin/sh", "-c", program, "m60", *args])
    ssh(host, cmd, payload)


def fetch(host, name, digest):
    data = ssh(host, "cat " + shlex.quote("/" + name), capture=True)
    return build.checked(name, data, digest)


def local(path, digest):
    if not path.is_file() or path.is_symlink():
        raise ValueError(f"Missing regular file {path}")
    return build.checked(str(path), path.read_bytes(), digest)


def backup(host, group):
    items = {
        "smartcast": dict(build.inputs()),
        "acr": {"system/" + name: meta["sha256"] for name, meta in acr.OLD.items()},
        "logging": {LOGGER: ORIGINAL},
    }[group]
    STOCK.mkdir(mode=0o700, exist_ok=True)
    if STOCK.is_symlink() or STOCK.stat().st_mode & 0o077:
        raise ValueError("Use a private stock directory with mode 0700")
    for name, digest in items.items():
        path = STOCK / name
        if any(parent.is_symlink() for parent in path.parents):
            raise ValueError("Choose a fresh directory without symlinks")
        data = fetch(host, name, digest)
        if path.exists() or path.is_symlink():
            local(path, digest)
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as dest:
                dest.write(data)
            local(path, digest)
    print(f"Verified {len(items)} local originals against the TV and SHA-256 pins.")


def manager_file(version):
    if version == "stock":
        return local(STOCK / MANAGER, build.PINS["manager"])
    pins = dict(build.BUILDS.values())
    return local(Path("managers") / ("manager-" + version), pins[version])


def manager(host, step, action):
    old, new = STEPS[step]
    local(STOCK / MANAGER, build.PINS["manager"])
    prior = manager_file(old)
    next_file = manager_file(new)
    shell = (ROOT / "smartcast/manager.sh").read_text()
    if action in ("check", "install"):
        if ssh(host, "cat /" + MANAGER, capture=True) != prior:
            raise ValueError("Live manager differs from the expected starting version")
    if action == "finish":
        run(host, shell, step, "loaded")
        if ssh(host, "cat /" + MANAGER, capture=True) != next_file:
            raise ValueError("Manager readback failed. Prior copy retained.")
    run(host, shell, step, action, payload=next_file if action == "install" else b"")
    if action == "install":
        run(host, shell, step, "pending")
    if action == "finish":
        run(host, shell, step, "verified")
    expected = prior if action in ("check", "cancel") else next_file
    if ssh(host, "cat /" + MANAGER, capture=True) != expected:
        raise ValueError("Manager readback failed. Stop here.")
    print("Manager readback matched.")


def recognition(host, action):
    original = {n: local(STOCK / "system" / n, m["sha256"]) for n, m in acr.OLD.items()}
    shell, payload = acr.command(action, original)
    run(host, shell, payload=payload)
    if action in ("install", "restore"):
        follow = "verify" if action == "install" else "check"
        run(host, acr.command(follow, original)[0])
        for name, meta in (acr.NEW if action == "install" else acr.OLD).items():
            fetch(host, "system/" + name, meta["sha256"])
        print("ACR files read back and verified.")


def logging(host, action):
    original = local(STOCK / LOGGER, ORIGINAL)
    replacement = local(ROOT / "reporting/launcher.sh", REPLACEMENT)
    shell = (ROOT / "reporting/logger.sh").read_text()
    payload = {"install": replacement, "restore": original}.get(action, b"")
    run(host, shell, action, payload=payload)
    if action in ("install", "restore"):
        run(host, shell, "verify" if action == "install" else "check")
    fetch(host, LOGGER, REPLACEMENT if action in ("install", "verify") else ORIGINAL)
    print("Logging launcher readback matched.")


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", help="An existing SSH alias for your TV")
    commands = parser.add_subparsers(dest="operation", required=True)
    commands.add_parser("measure")
    commands.add_parser("backup").add_argument("group", choices=["smartcast", "acr", "logging"])
    commands.add_parser("acr").add_argument("action", choices=[
        "before", "stop", "check", "install", "verify", "restore", "restored"])
    commands.add_parser("logging").add_argument("action", choices=["check", "install", "verify", "restore"])
    commands.add_parser("cast").add_argument("action", choices=["show", "off", "verify", "restore-on"])
    manage = commands.add_parser("manager")
    manage.add_argument("step", choices=STEPS)
    manage.add_argument("action", choices=["check", "install", "pending", "cancel", "loaded", "finish", "verified"])
    args = parser.parse_args()
    host = args.host
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", host):
        parser.error("Use an existing SSH alias")
    if args.operation == "backup":
        backup(host, args.group)
    elif args.operation == "manager":
        manager(host, args.step, args.action)
    elif args.operation == "acr":
        recognition(host, args.action)
    elif args.operation == "logging":
        logging(host, args.action)
    elif args.operation == "cast":
        run(host, (ROOT / "reporting/cast.sh").read_text(), args.action)
    elif args.operation == "measure":
        run(host, (ROOT / "smartcast/measure.sh").read_text())


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        detail = f"SSH or remote command exited with {error.returncode}" if isinstance(
            error, subprocess.CalledProcessError) else str(error)
        sys.exit(f"STOP. {detail}. Check the live state before proceeding.")
