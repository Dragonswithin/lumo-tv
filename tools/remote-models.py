"""Refresh the static Lumo Remote lookup and directory from the reviewed Vizio and Samsung CSV.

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
    vizio = [row for row in rows if row["Series"] in SERIES]
    samsung = [row for row in rows if row["Series"].startswith("Samsung ")]
    if len(vizio) + len(samsung) != len(rows) or {r["Series"] for r in vizio} != set(SERIES):
        raise ValueError("Update the series navigation to match the model list")
    statuses = {r["Model"]: r["Lumo Remote status"] for r in rows}
    if (len({m.upper() for m in statuses}) != len(rows)
            or any(not re.fullmatch(r"[A-Za-z0-9]+-[A-Za-z0-9]+", r["Model"]) for r in vizio)
            or any(not re.fullmatch(r"[A-Z0-9]+", r["Model"]) for r in samsung)):
        raise ValueError("Check the model numbers for duplicates or unexpected characters")
    tested = {m for m, status in statuses.items() if status == "Tested and confirmed"}
    partial = [r for r in vizio if statuses[r["Model"]] == "Partly worked"]
    other = [r for r in vizio if statuses[r["Model"]] == "Untested"]
    if (tested != {"M60-D1", "V555-H1"} or not partial or len(vizio) != len(tested) + len(partial) + len(other)
            or not samsung or any(statuses[r["Model"]] not in {"Untested", "Legacy PIN", "Unsupported"}
                                  for r in samsung)):
        raise ValueError("Review the confirmed TVs, status text and metadata before publishing")
    shared = {r["Model"] for r in other if GROUP_215 in r.values()}
    if f"These {len(other)} TVs" not in page or f"The {len(shared)} TVs marked" not in page:
        raise ValueError("Update the counts in the guide before publishing")
    options = []
    for model in sorted(statuses, key=str.casefold):
        status = "Confirmed" if model in tested else statuses[model]
        options.append(f'<option value="{model} · {status}"></option>')
    reports = []
    for row in partial:
        model = row["Model"]
        note = escape(row["Why this model is listed"])
        reports.append(f'<p id="{model}"><strong>Vizio {model}</strong> · {note}</p>')
    examples = []
    for row in samsung:
        model = row["Model"]
        year = escape(row["Series"].removeprefix("Samsung "))
        note = escape(row["Why this model is listed"])
        url = row["Source"]
        if not note or not url.startswith("https://"):
            raise ValueError(f"Missing evidence for {model}")
        examples.extend([
            f'<li id="{model}">',
            f'  <strong>{model}</strong> · {year} · {statuses[model]}',
            f'  <p>{note} <a href="{escape(url)}" aria-label="Source for {model}">Source</a></p>',
            '</li>',
        ])
    page = replace_block(page, "reports", reports)
    page = replace_block(page, "samsung", examples)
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
