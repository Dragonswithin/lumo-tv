#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare thread accounting across matched signal states in disconnected M60-D1 guests."""
import argparse
from collections import Counter, defaultdict
import csv
from pathlib import Path
from statistics import mean

from m60_sources import ARMS, FIELDS as SOURCE, observations
from m60_trials import BASE, check
from stock_review import number, read_rows

LABELS = {"sysapp":"Interface", "manage":"Manager", "conjure":"Browser", "cast_shell":"Cast shell",
          "platform":"Platform", "server":"Local servers", "app_manager":"App manager",
          "storage":"Storage", "cast_control":"Cast control"}
STATUS = {"matched", "unreadable", "absent", "changed", "regressed", "slow"}
COUNTERS = "leaders threads active cpu_ms busiest_ms voluntary busiest_switches peak_switches peak_cpu_ms".split()
FIELDS = "case variant leg window stage first_ms last_ms group state".split() + COUNTERS


def index(data):
    expected = {}
    for (case,variant), rows in data.items():
        for i,row in enumerate(rows):
            leg, window = divmod(i,3) if case == "restart" else (0,i)
            expected[case,variant,leg+1,window+1] = row
    return expected


def components(source, records):
    expected = index(source)
    results = defaultdict(dict)
    spans = {}
    for row in records:
        check(row.keys() == set(FIELDS), "Unexpected accounting fields")
        key = row["case"],row["variant"],number(row["leg"]),number(row["window"])
        check(key in expected and expected[key]["stage"] == row["stage"], "Unmatched signal state")
        group,state = row["group"],row["state"]
        check(group in LABELS and group not in results[key] and state in STATUS,
              "Unknown group, repeated row or unexpected sample state")
        times = tuple(number(row[k],decimal=True) for k in ("first_ms","last_ms"))
        check(spans.setdefault(key,times) == times and (max(times)>100) == (state=="slow"),
              "Inconsistent measurement duration")
        if state != "matched":
            check(all(row[k] == "" for k in COUNTERS), "Omit counters for unmatched tasks")
            results[key][group] = {"state":state}
            continue
        counts = {k:number(row[k],decimal=k.endswith("_ms")) for k in COUNTERS}
        check(0 < counts["leaders"] <= counts["threads"] and counts["active"] <= counts["threads"],
              "Inconsistent thread totals")
        check(counts["busiest_ms"] <= counts["cpu_ms"] <= expected[key]["wall_ms"]+200
              and counts["cpu_ms"] <= counts["active"] * (counts["busiest_ms"]+.001)+.001,
              "Inconsistent CPU accounting")
        peak, busy = counts["peak_switches"], counts["busiest_switches"]
        check(busy <= peak <= counts["voluntary"] <= counts["threads"] * peak
              and counts["peak_cpu_ms"] <= counts["busiest_ms"], "Inconsistent per-thread maxima")
        if peak == busy:
            check(counts["peak_cpu_ms"] == counts["busiest_ms"], "Different times at the same maximum")
        else:
            check(busy+peak <= counts["voluntary"]
                  and counts["busiest_ms"]+counts["peak_cpu_ms"] <= counts["cpu_ms"]+.0011,
                  "Double-counted single thread")
        results[key][group] = dict(state=state,**counts)
    check(expected and results.keys() == expected.keys()
          and all(row.keys() == LABELS.keys() for row in results.values()),
          "Missing program or signal window")
    return results


def cost(group, windows):
    values = [w[group]["cpu_ms"] for w in windows if w[group]["state"] == "matched"]
    if len(values) != len(windows):
        return f"{len(values)}/{len(windows)} read"
    return f"{mean(values):.2f}"


def report(source, records):
    groups = observations(source)
    data = components(groups,records)
    states = Counter(value["state"] for window in data.values() for value in window.values())
    lines = ["M60-D1  Scheduled guest thread ms per nominal 5 guest seconds",
             "One row includes all matched threads of the named program. Unknown intervals are not zero.",
             "    ".join(f"{name} {states[name]}" for name in sorted(states))]
    for leg,title in ((1,"Selected empty HDMI-5"),(2,"Video connected after HDMI-5 reselection")):
        arms = [arm for arm in ARMS if ("restart",arm) in groups]
        if not arms:
            continue
        lines.extend(("",title + "    Mean of three windows or number readable",
                      f"{'Program':15s}" + "".join(f"{ARMS[a]:>13s}" for a in arms)))
        for name,label in LABELS.items():
            columns = [cost(name,[data["restart",arm,leg,i] for i in (1,2,3)]) for arm in arms]
            lines.append(f"{label:15s}"+"".join(f"{v:>13s}" for v in columns))
        if leg == 2 and "stock" in arms:
            lines.extend(("", "Reference, video after reselection    Means of per-window maxima",
                          "Program          Busiest ms   Its switches   Most switches   Its CPU ms"))
            for name,label in LABELS.items():
                rows = [data["restart","stock",leg,i][name] for i in (1,2,3)]
                if any(r["state"] != "matched" for r in rows):
                    continue
                cells = [mean(r[field] for r in rows) for field in
                         ("busiest_ms","busiest_switches","peak_switches","peak_cpu_ms")]
                lines.append(f"{label:15s} {cells[0]:11.2f} {cells[1]:14.1f} {cells[2]:15.1f} {cells[3]:12.2f}")
            lines.append("Switch counts cover five guest seconds. The leading thread can differ by window.")
    if ("states","stock") in groups:
        names = ("sysapp","manage","platform","conjure","cast_shell")
        lines.extend(("", "Reference    One window per screen state",
                      f"{'Stage':19s}"+"".join(f"{LABELS[n]:>12s}" for n in names)))
        for i,row in enumerate(groups["states","stock"],1):
            lines.append(f"{row['stage']:19s}" + "".join(
                f"{cost(n,[data['states','stock',1,i]]):>12s}" for n in names))
    lines.extend(("", "The interface includes the two UI and background thread readings.",
                  "Do not add those thread readings again. The guest has no external clients."))
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder",type=Path,nargs="?",default=BASE)
    args = parser.parse_args()
    try:
        print(report(read_rows(args.folder/"m60-sources.csv",SOURCE),
                     read_rows(args.folder/"m60-components.csv",FIELDS)))
    except (OSError,ValueError,csv.Error) as error:
        parser.exit(1,f"Stopped. {error}\n")
