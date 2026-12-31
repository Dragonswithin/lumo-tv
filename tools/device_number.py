#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Put the number that a TV's first system made for itself back on that TV, for the four services that need it.

FILE is the settings file `data/tv/save/sc-data` of the owner's own saved copy of this TV. Only the text
of DEVICE_INSTANCE_ID is taken out of it, and only if it is a random UUID. The file is read as a list of
steps and never carried out. The number goes to TV over the standard input of SSH and becomes
/data/lumo-extras/identity/device/number, which root alone can read, see line/src/streaming/device.rs.
It is read back and compared.

This prints "put" or "refused: " and why, never the number or anything else of the file. SSH can have more
options, such as SSH="ssh -i KEY".

usage: device_number.py FILE root@TV
"""
import os
import pickletools
import re
import shlex
import subprocess
import sys

KEY = "DEVICE_INSTANCE_ID"
LONGEST = 1 << 20
TEXTS = {"STRING", "BINSTRING", "SHORT_BINSTRING", "UNICODE", "BINUNICODE", "SHORT_BINUNICODE"}
PUTS = {"PUT", "BINPUT", "LONG_BINPUT", "MEMOIZE"}
GETS = {"GET", "BINGET", "LONG_BINGET"}
UUID = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-4[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}")
IDENTITY = "/data/lumo-extras/identity"
FOLDER = f"{IDENTITY}/device"
PLACE = f"{FOLDER}/number"
# The TV's shell has no `test`, so `cd` finds out whether a folder is there. The draft is new each time, so
# it never has the rights of an older file.
PUT = f"""set -e; umask 077
(cd {IDENTITY}) 2>/dev/null || {{ toolbox mkdir {IDENTITY}; toolbox chmod 755 {IDENTITY}; }}
(cd {FOLDER}) 2>/dev/null || toolbox mkdir {FOLDER}
toolbox chmod 700 {FOLDER}
toolbox rm {PLACE}.new 2>/dev/null || :
cat >{PLACE}.new
toolbox chmod 400 {PLACE}.new; toolbox sync
toolbox mv {PLACE}.new {PLACE}; toolbox sync"""


class Refused(Exception):
    """Why nothing was put there, in words that have nothing of the file in them."""


def texts(data):
    """Each value of the file in its order: a text, or None for anything else. A text that the file has once and
    points to later counts each time."""
    values, known, last = [], {}, None
    for step, value, _ in pickletools.genops(data):
        if step.name in PUTS:
            known[len(known) if value is None else int(value)] = last
            continue
        last = value if step.name in TEXTS else known.get(int(value)) if step.name in GETS else None
        values.append(last if isinstance(last, str) else None)
    return values


def number(path):
    try:
        with open(path, "rb") as file:
            data = file.read(LONGEST + 1)
    except OSError:
        raise Refused("the file cannot be read") from None
    try:
        values = texts(data[:LONGEST])
    except Exception:  # Whatever is wrong with the file, its content may be in the words for it.
        raise Refused("the file is not in the form of the first system's settings") from None
    found = [after for value, after in zip(values, values[1:]) if value == KEY]
    if len(found) != 1:
        raise Refused("the file has no number of the TV" if not found else "the file has more than one number")
    if not found[0] or not UUID.fullmatch(found[0]):
        raise Refused("what the file has is not a random UUID")
    return found[0]


def on_tv(tv, command, text=b""):
    ssh = shlex.split(os.environ.get("SSH", "ssh"))
    try:
        end = subprocess.run([*ssh, "-o", "ConnectTimeout=5", tv, f"PATH=/sbin; {command}"], input=text, capture_output=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired):
        raise Refused("the TV does not answer") from None
    if end.returncode:
        raise Refused("the TV did not take it")
    return end.stdout


def main(args):
    if len(args) != 2 or args[1].startswith("-"):
        sys.exit(__doc__)
    try:
        text = number(args[0]).encode()
        on_tv(args[1], PUT, text)
        if on_tv(args[1], f"cat {PLACE}") != text:
            raise Refused("the TV has something else now")
    except Refused as why:
        sys.exit(f"refused: {why}")
    print("put")


if __name__ == "__main__":
    main(sys.argv[1:])
