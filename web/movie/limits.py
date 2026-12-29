#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Turn the shared H.264 limits into C initializers in the build directory."""
import json
from pathlib import Path


def references():
    table = Path(__file__).resolve().parents[2] / "line/src/cast/h264/limits.json"
    return "".join(f"{{{width:d}, {height:d}, {count:d}}},\n"
                   for width, height, count in json.loads(table.read_text()))


if __name__ == "__main__":
    print(references(), end="")
