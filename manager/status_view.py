#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""One read-only TV snapshot. Never pass user commands or device labels to the observer."""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
QUERIES = b"input\nstatus\ninput\nquit\n"
UNKNOWN = "Unknown"


class Unavailable(Exception):
    """Only messages written here are suitable for display."""


@dataclass(frozen=True)
class Snapshot:
    title: str
    port: int | None
    resolution: str = UNKNOWN
    frequency: str = UNKNOWN
    display_range: str = UNKNOWN

    def text(self):
        return (f"{self.title} | Resolution {self.resolution} | Refresh {self.frequency}"
                f" | Dynamic range {self.display_range}")


def run(command, payload, timeout, message):
    try:
        reply = subprocess.run(command, input=payload, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, timeout=timeout, check=True,
                               env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})
    except (OSError, subprocess.SubprocessError):
        raise Unavailable(message) from None
    if not reply.stdout or len(reply.stdout) > 16384:
        raise Unavailable(message)
    return reply.stdout


def objects(data, count):
    try:
        rows = [json.loads(line) for line in data.splitlines()]
        if len(rows) == count and all(isinstance(r, dict) for r in rows):
            return rows
    except (ValueError, RecursionError):
        pass
    raise Unavailable("Incomplete reply. Refresh to try again.")


def source(value):
    if isinstance(value, str):
        label = value.lower()
        if re.fullmatch(r"hdmi[ -]?[1-5]", label):
            return "hdmi" + label[-1]
        if label in ("cast", "smartcast"):
            return "cast"
    raise Unavailable("No recognized HDMI or SmartCast selection.")


def signal(status):
    # These are fields from the TV. They do not prove an image or playback.
    if status.get("source_type") != "HDMI":
        return UNKNOWN, UNKNOWN, UNKNOWN
    value = status.get("resolution")
    if not isinstance(value, str) or not re.fullmatch(r"[1-9]\d{2,3}[pi]", value, re.ASCII):
        return UNKNOWN, UNKNOWN, UNKNOWN
    hz = status.get("vertical_frequency")
    frequency = UNKNOWN
    if (type(hz) in (int, float, str) and re.fullmatch(r"\d{1,3}(?:\.\d{1,3})?", str(hz), re.ASCII)
            and 0 < float(hz) <= 240):
        frequency = f"{float(hz):g} Hz"
    hdr = status.get("hdr")
    ranges = {"NO": "SDR", "YES": "HDR", "HDR10": "HDR10", "Dolby Vision": "Dolby Vision"}
    return value, frequency, ranges.get(hdr, UNKNOWN) if isinstance(hdr, str) else UNKNOWN


def snapshot(cli, binary):
    data = run([str(cli), "remote"], QUERIES, 6, "TV unavailable. Check power and Lumo CLI pairing.")
    first, status, last = objects(data, 3)
    selected = status.get("selected_inputs")
    if not isinstance(selected, list) or len(selected) != 1:
        raise Unavailable("The TV did not report a single input.")
    if not source(first.get("input")) == source(selected[0]) == source(last.get("input")):
        raise Unavailable("Input changed during the read. Refresh to check again.")
    # Use the exact canonical status field in the Rust observer. A saved app ID
    # is never sufficient evidence of a foreground application.
    if not re.fullmatch(r"hdmi[1-5]|cast", selected[0]):
        raise Unavailable("Unrecognized status identifier.")
    record = json.dumps({"selected_inputs": selected}).encode() + b"\n"
    result, = objects(run([str(binary), "--from-status"], record, 2,
                          "Lumo observer unavailable. Check the PC installation."), 1)
    origin = selected[0]
    port = None if origin == "cast" else int(origin[-1])
    expected = dict(source="apps" if port is None else {"hdmi": port},
                    signal="unknown", app=None, ready=False)
    state = dict(mode="observe", seq=1, current=expected, last_hdmi=port, pending=None)
    if result != dict(event="observed", state=state):
        raise Unavailable("Observer did not confirm the selection.")
    if port is None:
        return Snapshot("SmartCast", None)
    return Snapshot(f"HDMI-{port}", port, *signal(status))


def read(binary):
    local = Path.home() / ".local/bin/lumo-cli"
    cli = local if local.is_file() else shutil.which("lumo-cli")
    if not cli:
        raise Unavailable("Lumo CLI is missing. Install and pair it first.")
    return snapshot(cli, binary)


def main():
    parser = argparse.ArgumentParser(description="Read the selected input and reported signal once.")
    parser.add_argument("--text", action="store_true", help="print the snapshot and exit")
    args = parser.parse_args()
    binary = HERE / "lumo-manager"
    if args.text:
        try:
            print(read(binary).text())
        except Unavailable as error:
            sys.exit(str(error))
        return
    try:
        from status_window import show
    except ImportError:
        sys.exit("The window needs PySide6. Use --text for a terminal snapshot.")
    show(lambda: read(binary), Unavailable, HERE / "status.svg")


if __name__ == "__main__":
    sys.dont_write_bytecode = True
    main()
