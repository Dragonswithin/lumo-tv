#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Install or remove the current user's Linux status viewer. No TV access."""
from __future__ import annotations

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil

HERE = Path(__file__).resolve().parent
NAME = "lumo-tv-status"
FILES = ("lumo-manager", "status_view.py", "status_window.py", "status.svg")
DESKTOP = "io.github.Dragonswithin.LumoTVStatus.desktop"


def paths():
    home = Path.home()
    share = Path(os.environ.get("XDG_DATA_HOME") or home / ".local/share")
    if not share.is_absolute():
        raise SystemExit("Use an absolute XDG_DATA_HOME")
    return share / NAME, home / ".local/bin" / NAME, share / "applications" / DESKTOP


def desktop(root, command):
    icon = root / "status.svg"
    if any(c in str(p) for p in (icon, command) for c in '\r\n"$\x60%\\'):
        raise SystemExit("Unsupported special character in installation path")
    return f"""[Desktop Entry]
Type=Application
Name=Lumo TV Status
Comment=Check the current input and reported signal
Exec="{command}"
Icon={icon}
Terminal=false
StartupNotify=false
Categories=AudioVideo;Video;
Keywords=HDMI;SmartCast;Input;
"""


def checksum(path):
    return sha256(path.read_bytes()).hexdigest()


def installed(root, command, entry):
    names = {*FILES, "installed.json"}
    if (root.is_dir() and not root.is_symlink() and command.is_symlink()
            and command.readlink() == root / "status_view.py"
            and entry.is_file() and not entry.is_symlink() and entry.read_text() == desktop(root, command)
            and {item.name for item in root.iterdir()} == names
            and all((root / name).is_file() and not (root / name).is_symlink() for name in names)):
        try:
            manifest = json.loads((root / "installed.json").read_text())
            return manifest == {name: checksum(root / name) for name in FILES}
        except (ValueError, OSError):
            return False
    return False


def install(binary):
    root, command, entry = paths()
    if any(p.exists() or p.is_symlink() for p in (root, command, entry)):
        if installed(root, command, entry) and all(
            checksum(root / f) == checksum(binary if f == "lumo-manager" else HERE / f) for f in FILES
        ):
            print("Lumo TV Status is already installed.")
            return
        raise SystemExit("Existing files preserved. Remove the previous installation before replacing it.")
    contents = desktop(root, command)
    command.parent.mkdir(parents=True, exist_ok=True)
    entry.parent.mkdir(parents=True, exist_ok=True)
    root.mkdir(mode=0o700)
    created = []
    try:
        for name in FILES:
            src = binary if name == "lumo-manager" else HERE / name
            dest = root / name
            with src.open("rb") as source, dest.open("xb") as out:
                created.append(dest)
                shutil.copyfileobj(source, out)
            dest.chmod(0o700 if name in ("lumo-manager", "status_view.py") else 0o600)
        with (root / "installed.json").open("x") as f:
            created.append(root / "installed.json")
            json.dump({name: checksum(root / name) for name in FILES}, f)
        command.symlink_to(root / "status_view.py")
        created.append(command)
        with entry.open("x") as f:
            created.append(entry)
            f.write(contents)
        if not installed(root, command, entry):
            raise SystemExit("Installation check failed")
    except BaseException:
        for path in reversed(created):
            path.unlink(missing_ok=True)
        root.rmdir()
        raise
    print("Installed Lumo TV Status for this user. Open it from Applications or run lumo-tv-status.")


def remove():
    root, command, entry = paths()
    if not any(p.exists() or p.is_symlink() for p in (root, command, entry)):
        print("Lumo TV Status is absent.")
        return
    if not installed(root, command, entry):
        raise SystemExit("Installation has changed. Kept all files.")
    entry.unlink()
    command.unlink()
    for name in (*FILES, "installed.json"):
        (root / name).unlink()
    root.rmdir()
    print("Removed Lumo TV Status. Lumo CLI and its settings are unchanged.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--install", type=Path, metavar="BINARY")
    group.add_argument("--remove", action="store_true")
    args = parser.parse_args()
    if args.remove:
        remove()
    else:
        install(args.install)
