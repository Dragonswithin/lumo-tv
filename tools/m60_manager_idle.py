#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Recompute guest manager costs from aggregate counters. No TV connection."""
import csv
from dataclasses import dataclass
from pathlib import Path
import sys

EXAMPLE = Path(__file__).resolve().parents[1] / "examples/m60-guest-manager-idle.csv"
ROLES = {"stock": ("manager", "web"), "lumo": ("manager", "bridge", "web")}


@dataclass(frozen=True)
class Cost:
    wall_ms: int
    divisor: int
    samples: int
    continuous: int
    other: int
    cpu_us: int
    voluntary: int
    pss_before_kib: int
    pss_after_kib: int
    private_before_kib: int
    private_after_kib: int

    @property
    def seconds(self):
        return self.wall_ms / (1000 * self.divisor)

    def validate(self, role):
        if self.divisor != 4 or self.samples != 11 or not 10 <= self.seconds <= 10.25:
            raise ValueError("Expected eleven readings across ten nominal guest seconds")
        if self.continuous < (2 if role == "web" else 1):
            raise ValueError("Missing continuous service threads")
        if self.cpu_us > self.seconds * 4_000_000:
            raise ValueError("CPU time exceeds the four-core interval")
        if (self.private_before_kib > self.pss_before_kib or
                self.private_after_kib > self.pss_after_kib or
                not self.pss_before_kib or not self.pss_after_kib):
            raise ValueError("Inconsistent resident memory")


HEADER = ("run", "role", *Cost.__annotations__)


def read(stream):
    records = csv.reader(stream, strict=True)
    if tuple(next(records, ())) != HEADER:
        raise ValueError("Expected the guest manager header")
    rows = {run: {} for run in ROLES}
    for row in records:
        if len(row) != len(HEADER):
            raise ValueError("Incomplete row")
        run, role, *values = row
        if run not in ROLES or role not in ROLES[run] or role in rows[run]:
            raise ValueError("Unexpected or duplicate guest service")
        if not all(v.isascii() and v.isdecimal() and len(v) <= 10 for v in values):
            raise ValueError("Expected bounded nonnegative integers")
        cost = Cost(*map(int, values))
        cost.validate(role)
        rows[run][role] = cost
    for run, roles in ROLES.items():
        if set(rows[run]) != set(roles) or len({c.wall_ms for c in rows[run].values()}) != 1:
            raise ValueError("Missing service or mismatched idle intervals")
    return rows


def summarize(roles):
    """Count the platform bridge once and keep both web servers separate."""
    manager = [row for role, row in roles.items() if role != "web"]
    total = {name: sum(getattr(row, name) for row in manager)
             for name in Cost.__annotations__ if name not in ("wall_ms", "samples", "divisor")}
    combined = Cost(roles["manager"].wall_ms, 4, 11, **total)
    combined.validate("manager")
    return combined


def report(rows):
    print("Emulator, empty HDMI-1, before the first key. Lumo implements a subset of the API.")
    for run in ROLES:
        for label, c in (("manager + helpers", summarize(rows[run])), ("web pair", rows[run]["web"])):
            print(f"{run} {label}, {c.seconds:.3f} guest s, {c.cpu_us / 1000:.3f} CPU ms, "
                  f"{c.voluntary} voluntary switches, {c.continuous} continuous threads, "
                  f"{c.other} excluded, PSS {c.pss_before_kib} to {c.pss_after_kib} KiB, "
                  f"private {c.private_before_kib} to {c.private_after_kib} KiB")
    print("Thread counts can miss short-lived work between samples. No physical power estimate.")


if __name__ == "__main__":
    if len(sys.argv) > 2:
        raise SystemExit("Usage: m60_manager_idle.py [aggregate.csv]")
    try:
        with (Path(sys.argv[1]) if len(sys.argv) == 2 else EXAMPLE).open(encoding="ascii", newline="") as f:
            report(read(f))
    except (ValueError, csv.Error, OSError) as error:
        raise SystemExit(str(error)) from error
