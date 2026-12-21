#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Report only complete, aggregate UI windows from m60_observe.sh. No TV connection."""
import argparse
import csv
from dataclasses import dataclass
from pathlib import Path
import sys

HEADER = ("window", "centiseconds", "total_ticks", "background_ticks", "background_switches",
          "ui_ticks", "ui_switches")


@dataclass(frozen=True)
class Window:
    window: int
    centiseconds: int
    total_ticks: int
    background_ticks: int
    background_switches: int
    ui_ticks: int
    ui_switches: int

    def rates(self):
        return (100 * self.background_ticks / self.total_ticks,
                100 * self.background_switches / self.centiseconds,
                100 * self.ui_ticks / self.total_ticks,
                100 * self.ui_switches / self.centiseconds)


def read_windows(stream):
    records = csv.reader(stream, strict=True)
    if tuple(next(records, ())) != HEADER:
        raise ValueError("Expected the seven-column UI sample header")
    rows = []
    for i, cells in enumerate(records, 1):
        if (i > 3 or len(cells) != len(HEADER) or any(
                not (value.isascii() and value.isdecimal() and len(value) <= 10) for value in cells)):
            raise ValueError("Unexpected UI sample fields")
        row = Window(*map(int, cells))
        if row.window != i or not 480 <= row.centiseconds <= 600:
            raise ValueError("Expected ordered five-second windows")
        # 100 Hz, four cores. Reject an incomplete or single-core denominator.
        if not 3.5 * row.centiseconds <= row.total_ticks <= 4.5 * row.centiseconds:
            raise ValueError("Check four-core accounting and the capture interval")
        if max(row.background_ticks, row.ui_ticks) > row.centiseconds + 2:
            raise ValueError("A single thread exceeded a full core")
        rows.append(row)
    if len(rows) != 3:
        raise ValueError("Expected all three UI windows")
    return rows


def aggregate(rows):
    if len(rows) != 3 or [r.window for r in rows] != [1, 2, 3]:
        raise ValueError("Need three ordered windows")
    return Window(0, *(sum(getattr(r, field) for r in rows) for field in HEADER[1:]))


def report(rows):
    total = aggregate(rows)
    lines = ["M60-D1   CPU share of all four cores and voluntary switches per second",
             "Window    Seconds   Background CPU    Switches/s       UI CPU    Switches/s"]
    for row in (*rows, total):
        bg, bs, ui, us = row.rates()
        label = str(row.window) if row.window else "Total"
        lines.append(f"{label:7s}  {row.centiseconds/100:7.2f}   {bg:13.3f}%   {bs:11.2f}"
                     f"   {ui:9.3f}%   {us:11.2f}")
    lines.append(f"Of {total.total_ticks:,} total ticks, {total.background_ticks:,} were background and "
                 f"{total.ui_ticks:,} were UI. One tick changes the full sample by "
                 f"{100/total.total_ticks:.4f} percentage points.")
    lines.append("Counts do not identify the callback or measure power draw.")
    return "\n".join(lines)


def compare(exit_rows, back_rows):
    """Keep the two threads distinct and compare the initial and late intervals."""
    exit_total, back_total = aggregate(exit_rows), aggregate(back_rows)
    lines = ["Exit minus Back   CPU in percentage points of all cores, switches per second",
             "Window    Background CPU    Switches/s       UI CPU    Switches/s"]
    for a, b in zip((*exit_rows, exit_total), (*back_rows, back_total), strict=True):
        bg, bs, ui, us = [x-y for x, y in zip(a.rates(), b.rates(), strict=True)]
        label = str(a.window) if a.window else "Total"
        lines.append(f"{label:7s}   {bg:+13.3f}   {bs:+11.2f}   {ui:+10.3f}   {us:+11.2f}")
    lines.append("Compare the same source, menu row and closing level. Check key order before attributing a change.")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path, nargs="?", help="CSV file or omit for stdin")
    parser.add_argument("--versus-back", type=Path, metavar="BACK.csv",
                        help="First sample follows Exit. Compare it with a matched capture following Back.")
    args = parser.parse_args()
    try:
        if args.file is None:
            rows = read_windows(sys.stdin)
        else:
            with args.file.open(encoding="ascii", newline="") as stream:
                rows = read_windows(stream)
        if args.versus_back is None:
            print(report(rows))
        else:
            if args.file and args.file.samefile(args.versus_back):
                raise ValueError("Supply two distinct recordings")
            with args.versus_back.open(encoding="ascii", newline="") as stream:
                back = read_windows(stream)
            print("After Exit", report(rows), "After Back", report(back), compare(rows, back), sep="\n")
    except (OSError, csv.Error, ValueError) as error:
        parser.exit(1, f"Stopped. {error}\n")


if __name__ == "__main__":
    main()
