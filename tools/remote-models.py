"""Refresh the static Lumo Remote lookup and directory from its reviewed model CSV.

Run python3 tools/remote-models.py from this checkout. Pass a CSV path if the
lumo-remote checkout is elsewhere. The site needs no generator at deployment.
"""
import argparse
import csv
from html import escape
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
PAGE = ROOT / "site/remote/compatibility/index.html"
SERIES = ("D-Series", "E-Series", "M-Series", "P-Series", "V-Series", "OLED",
          "4K", "HD", "Full HD", "Quantum 4K", "Quantum Pro", "Quantum Full HD", "Mini LED")
GROUP_215 = "https://support.vizio.com/s/article/Firmware-Information-215?language=en_US"


def replace_block(text, name, lines):
    start = f"<!-- {name} -->"
    end = f"<!-- end {name} -->"
    if text.count(start) != 1 or text.count(end) != 1:
        raise ValueError(f"Missing or repeated {name} markers")
    before, block = text.split(start)
    _, after = block.split(end)
    indent = before.rsplit("\n", 1)[-1]
    return before + start + "\n" + "".join(f"{indent}{line}\n" for line in lines) + indent + end + after


def render(source, page):
    with source.open(encoding="utf-8-sig", newline="") as stream:
        rows = list(csv.DictReader(stream))
    models = [r["Model"] for r in rows]
    if len(set(m.upper() for m in models)) != len(rows) or any(
        not re.fullmatch(r"[A-Za-z0-9]+-[A-Za-z0-9]+", m) for m in models
    ):
        raise ValueError("Check the model numbers for duplicates or unexpected characters")
    if {r["Series"] for r in rows} != set(SERIES):
        raise ValueError("Update the series navigation to match the model list")
    tested = [r["Model"] for r in rows if r["Lumo Remote status"] == "Tested and confirmed"]
    other = [r for r in rows if r["Lumo Remote status"] == "Untested"]
    if tested != ["M60-D1", "V555-H1"] or len(other) != len(rows) - len(tested):
        raise ValueError("Review the confirmed TVs, status text and metadata before publishing")
    shared = {r["Model"] for r in other if GROUP_215 in r.values()}
    if f"These {len(other)} TVs" not in page or f"The {len(shared)} TVs marked" not in page:
        raise ValueError("Update the counts in the guide before publishing")
    options = []
    for model in sorted(models, key=str.casefold):
        status = "Confirmed" if model in tested else "Untested"
        options.append(f'<option value="{model} · {status}"></option>')
    links, groups = [], []
    for name in SERIES:
        slug = name.lower().replace(" ", "-")
        listing = sorted((r["Model"] for r in other if r["Series"] == name), key=str.casefold)
        links.append(f'<a href="#{slug}">{escape(name)}</a>')
        groups.extend([
            f'<section class="group" id="{slug}">',
            f'  <div class="group-heading"><h3>{escape(name)}</h3><span>{len(listing)} untested</span></div>',
            '  <ul>',
        ])
        for model in listing:
            tag = " <small>Group 215</small>" if model in shared else ""
            groups.append(f'    <li id="{model}">{model}{tag}</li>')
        groups.extend(["  </ul>", "</section>"])
    page = replace_block(page, "suggestions", options)
    page = replace_block(page, "series", links)
    return replace_block(page, "groups", groups)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", nargs="?", type=Path, default=ROOT.parent / "lumo-remote/docs/tv-models.csv")
    parser.add_argument("--check", action="store_true", help="Report a stale page without writing it")
    args = parser.parse_args()
    current = PAGE.read_text(encoding="utf-8")
    updated = render(args.csv, current)
    if args.check:
        if current != updated:
            parser.error("The model guide is out of date")
    elif current != updated:
        PAGE.write_text(updated, encoding="utf-8")


if __name__ == "__main__":
    main()
