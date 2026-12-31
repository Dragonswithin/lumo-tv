#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Take the addresses of the streaming apps out of the owner's own saved copy of the TV.

A TV that has been cleaned no longer has the maker's list of them. SAVED has the folder `data` of
the copy. FOLDER is the folder that tools/streaming_put.sh brings to the TV. It has the list `apps`
and gets the file `addresses`: the address of every app that the list names by its number, in the
two tables of the maker's file. That file has the maker's data in it, so it stays out of Git and of
releases, and FOLDER may not be inside a Git repository. The maker's access keys are in the same saved
file, so only these two tables are ever taken out of it, and nothing else is written or printed.
line/src/streaming/addresses.rs reads the result on the TV.

usage: streaming_addresses.py SAVED FOLDER
"""
import json
import sys
from pathlib import Path

# Cobalt, the program for YouTube, has numbers of its own.
PAGES, COBALT = "ChromiumHtmlAppUris", "CobaltAppUris"


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    folder = Path(sys.argv[2]).resolve(strict=True)
    if any((place / ".git").exists() for place in (folder, *folder.parents)):
        sys.exit("The addresses are the maker's data, so they do not go into a repository.")
    saved = Path(sys.argv[1]) / "data/tv/save/sc-config.json"
    known = {name: table for name, table in json.loads(saved.read_text("utf-8")).items() if name in (PAGES, COBALT)}
    apps = [json.loads(line) for line in (folder / "apps").read_text("utf-8").splitlines() if line]
    found, missing = {PAGES: {}, COBALT: {}}, []
    for app in (app for app in apps if "number" in app):
        table = COBALT if app.get("browser") == "cobalt" else PAGES
        address = known.get(table, {}).get(app["number"])
        if address:
            found[table][app["number"]] = address
        else:
            missing.append(app["name"])
    with open(folder / "addresses", "x", encoding="utf-8") as file:
        file.write(json.dumps(found, separators=(",", ":")) + "\n")
    print(f"{sum(map(len, found.values()))} addresses.", f"Not in the copy: {', '.join(missing)}." if missing else "")


if __name__ == "__main__":
    main()
