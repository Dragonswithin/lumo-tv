#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Review saved HDMI-5 signal, screen and standby observations without a device."""
import argparse
from collections import defaultdict
import csv
from pathlib import Path
from statistics import mean

from m60_trials import BASE, LABELS, check
from stock_review import number, read_rows

ARMS = {key: LABELS[key] for key in ("stock", "period", "tenth", "ceil", "scoped", "guard")}
ARMS["startup"] = "Server exec"
STATES = ("Initial HDMI-1", "Empty HDMI-5", "Return HDMI-1", "Return HDMI-5",
          "Video", "Screen off", "Screen on", "Disconnected", "Reconnected")
SELECT = "Selected empty HDMI-5"
RESUME = "Video after HDMI-5 reselection"
CHARTS = {"Video", "Screen on", "Reconnected", RESUME}
METRICS = "wall_ms background_ms voluntary ui_ms main quiet power no_signal updates".split()
RETURN = ["variant", "divisor", "hold_ms", "input1_ms", "input5_ms", *METRICS]
PREVIEW = "chart black retained_black retained open unknown".split()
CABLE = "latency_ms release_ms title_ms".split()
POWER = "owner exits readings missed request_ms off_ms".split()
FIELDS = ["case", "variant", "leg", "window", "divisor", "stage", *METRICS, *PREVIEW, *CABLE, *POWER]
COUNTS = "main quiet power signal event_pause event_resume timer_change switch_in switch_out".split()
SIGHTINGS = "first_low_ms first_high_ms last_low_ms last_high_ms".split()
CHANGE = "variant stage span_ms gap_ms intervals".split()+COUNTS+SIGHTINGS


def optional(row, fields, expected):
    if expected:
        return {k: number(row[k]) for k in fields}
    check(all(row[k] == "" for k in fields), "Unexpected observation for this stage")
    return {}


def window_counts(row):
    values = {k: number(row[k], decimal=k in ("background_ms", "ui_ms")) for k in METRICS}
    check(20000 <= values["wall_ms"] < 21000
          and max(values["background_ms"], values["ui_ms"]) <= values["wall_ms"]/4+1,
          "Unexpected CPU time or observation length")
    check(values["quiet"] <= values["main"] <= 105 and 4 <= values["power"] <= 6
          and 9 <= values["no_signal"] <= 11 and 160 <= values["updates"] <= 205,
          "Unexpected callback counts")
    return values


def observations(records):
    """Keep one row per idle window. Restart metadata belongs only to each leg's last row."""
    groups = defaultdict(list)
    for row in records:
        check(row.keys() == set(FIELDS), "Unexpected source fields")
        case, variant, stage = (row[k] for k in ("case", "variant", "stage"))
        check(case in ("states", "restart") and variant in ARMS and row["divisor"] == "4",
              "Unknown source case, variant or clock")
        restart = case == "restart"
        check(restart or variant != "startup", "Only compare supervision across standby")
        group = groups[case, variant]
        i = len(group)
        stages = (SELECT,)*3 + (RESUME,)*3 if restart else STATES
        leg, window = (i//3+1, i%3+1) if restart else (1, i+1)
        check(i < len(stages) and stages[i] == stage and number(row["leg"]) == leg
              and number(row["window"]) == window, "Incomplete or disordered input sequence")
        values = window_counts(row)
        seen = optional(row, PREVIEW, stage in CHARTS and (not restart or window == 3))
        if seen:
            samples = seen["chart"] + seen["black"]
            check(samples >= 3 and seen["retained_black"] <= min(seen["black"], seen["retained"])
                  and seen["retained"] + seen["open"] + seen["unknown"] <= samples,
                  "Missing or inconsistent display observations")
        edge = optional(row, CABLE[:1], stage in STATES[4:])
        if edge:
            check(edge["latency_ms"] > 0, "Expected a transition after the request")
        loss = optional(row, CABLE[1:], stage == "Disconnected")
        if loss:
            check(0 < loss["release_ms"] <= loss["title_ms"] <= edge["latency_ms"],
                  "Inconsistent source loss and title times")
        owner = row["owner"]
        on_return = optional(row, POWER[1:], restart and window == 3)
        if on_return:
            expected = ("logwrapper", 1) if variant == "startup" else ("init", 2)
            check((owner, on_return["exits"]) == expected and on_return["readings"] >= 50
                  and 0 < on_return["request_ms"] < on_return["off_ms"],
                  "Incomplete ownership or standby observation")
        else:
            check(not owner, "Unexpected supervisor")
        group.append(dict(stage=stage, owner=owner, **values, **seen, **edge, **loss, **on_return))
    check(groups, "No source observations")
    for (case, _), group in groups.items():
        check(len(group) == (6 if case == "restart" else 9) and (case, "stock") in groups,
              "Missing complete trial or control")
    return groups


def remembered(source, rows):
    """Compare before standby, the first saved title, then video on the second boot."""
    blocks = observations(source)
    groups = {}
    for row in rows:
        check(row.keys() == set(RETURN) and row["divisor"] == "4", "Unexpected saved-input fields or clock")
        arm = row["variant"]
        check(("restart", arm) in blocks and arm not in groups, "Unmatched or repeated standby case")
        hold, first, second = (number(row[k]) for k in ("hold_ms", "input1_ms", "input5_ms"))
        check(all(32000 <= t < 33000 for t in (hold, first, second)), "Expected three eight-second holds")
        groups[arm] = dict(hold_ms=hold, **window_counts(row))
    check(groups and groups.keys() == {arm for case,arm in blocks if case=="restart"},
          "Missing remembered-input observation")
    lines = ["HDMI-5   Before standby (3 windows), saved input at startup (1), then video (3)",
             "Background CPU ms and main calls per five guest seconds. Hold is in wall ms.",
             "Variant              Hold    CPU before  Saved   Video     Calls before  Saved   Video"]
    for arm, label in ARMS.items():
        if arm in groups:
            data=blocks["restart", arm]
            parts=(data[:3], [groups[arm]], data[3:])
            cpu, calls = ("".join(f"{mean(r[key] for r in windows):8.2f}" for windows in parts)
                          for key in ("background_ms", "main"))
            lines.append(f"{label:18s}{groups[arm]['hold_ms']:7d}      {cpu}         {calls}")
    lines.append("Video follows a trip to empty HDMI-1 and back. No video was present at boot.")
    return "\n".join(lines)


def changes(source, rows):
    """Match the changing interval to the same settled window. Times are host ms."""
    blocks = observations(source)
    groups = defaultdict(list)
    for row in rows:
        check(row.keys() == set(CHANGE), "Unexpected transition fields")
        arm = row["variant"]
        matched = blocks.get(("states",arm),[])
        i = len(groups[arm])+1
        check(i < len(matched) and row["stage"] == matched[i]["stage"], "Unmatched transition")
        values = {k:number(row[k]) for k in CHANGE[2:] if k not in SIGHTINGS}
        span, gap = values["span_ms"], values["gap_ms"]
        check(0 < gap <= min(4000,span) and span <= (gap+1)*values["intervals"],
              "Invalid transition sampling times")
        if "latency_ms" in matched[i]:
            check(span == matched[i]["latency_ms"], "Different transition interval")
        entries = optional(row,SIGHTINGS,values["main"] > 0)
        if entries:
            a,b,c,d = (entries[k] for k in SIGHTINGS)
            check(0 <= a <= b <= d <= span and a <= c <= d and
                  (a == c and b == d or b <= c) and
                  (values["main"] > 1 or (a,b) == (c,d)) and
                  max(b-a,d-c) <= gap+1, "Inconsistent callback timestamps")
        groups[arm].append(dict(stage=row["stage"],**values,**entries))
    check(groups and groups.keys()=={arm for case,arm in blocks if case=="states"}
          and all(len(group) == len(STATES)-1 for group in groups.values()),
          "Need all eight transitions per signal trial")
    lines = ["Input transitions    Host wall ms from the request until the stable interval begins",
             "Main and quiet are separate counters. Event requests can share a sampling interval."]
    for arm in ARMS:
        if arm not in groups:
            continue
        lines.extend(("",ARMS[arm],"Destination            Span   Gap  Main  Quiet   Pause  Resume  Timer   Last main bounds"))
        for row in groups[arm]:
            last = f"{row['last_low_ms']}–{row['last_high_ms']}" if row["main"] else "none"
            lines.append(f"{row['stage']:19s}{row['span_ms']:8d}{row['gap_ms']:6d}"
                         f"{row['main']:6d}{row['quiet']:7d}{row['event_pause']:8d}"
                         f"{row['event_resume']:8d}{row['timer_change']:7d}   {last}")
    lines.append("Blocks requesting a timer change cannot identify the resulting state of a specific job.")
    return "\n".join(lines)


def preview(row):
    if "chart" not in row:
        return ""
    return f"{row['chart']}/{row['black']}/{row['retained_black']}"


def report(records):
    groups = observations(records)
    lines = ["M60-D1   Same accepted Settings and storage launcher   Clock divisor 4",
             "CPU ms per nominal 5 guest seconds. Voluntary switches per guest second.",
             "Preview counts show chart / black / black with the secondary plane closed.",
             "Receiver lock was checked independently. An absent reading is blank."]
    for arm, label in ARMS.items():
        states = groups.get(("states", arm))
        if not states:
            continue
        lines.extend(("", f"Signal changes    {label}",
                      "Step                 BG CPU   Vol/s   UI CPU  Main  Wait ms  Preview counts"))
        for row in states:
            rate = 4000*row["voluntary"]/row["wall_ms"]
            lines.append(f"{row['stage']:19s}{row['background_ms']:8.2f}{rate:8.2f}"
                         f"{row['ui_ms']:9.2f}{row['main']:6d}{row.get('latency_ms', ''):9}  {preview(row)}".rstrip())
        loss = states[7]
        lines.append(f"  Unplug to release and black {loss['release_ms']} ms, first title {loss['title_ms']} ms.")
    if ("restart", "stock") in groups:
        lines.extend(("", "Standby then fresh boot on the same virtual storage. Three windows per leg.",
                      "Video connects after returning from empty HDMI-1. Power times use wall milliseconds.",
                      "Variant         HDMI-5   BG CPU   Vol/s   Main  Owner        Exits  Request   Off  Preview counts"))
        for arm, label in ARMS.items():
            restart = groups.get(("restart", arm))
            if not restart:
                continue
            for signal, rows in (("empty", restart[:3]), ("video", restart[3:])):
                last = rows[-1]
                bg = mean(r["background_ms"] for r in rows)
                rate = 4000 * sum(r["voluntary"] for r in rows) / sum(r["wall_ms"] for r in rows)
                calls = sum(r["main"] for r in rows)
                lines.append(f"{label:16s}{signal:7s}{bg:8.2f}{rate:8.2f}{calls:7d}  {last['owner']:12s}"
                             f"{last['exits']:6d}{last['request_ms']:9d}{last['off_ms']:7d}  {preview(last)}".rstrip())
    lines.extend(("", "Wait is from the request to the start of the qualifying interval, sampled about every 500 wall ms.",
                  "Request and Off are wall ms from a keypad press. Main is the sum across each row's windows.",
                  "These guest observations establish neither a physical picture nor an energy saving."))
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path, nargs="?", default=BASE/"m60-sources.csv")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--changes", type=Path, metavar="FILE", help="Review the corresponding transitions")
    group.add_argument("--remembered", type=Path, metavar="FILE", help="Check the empty input before connecting video")
    args = parser.parse_args()
    try:
        source = read_rows(args.csv, FIELDS)
        if args.remembered:
            print(remembered(source, read_rows(args.remembered, RETURN)))
        else:
            print(changes(source,read_rows(args.changes,CHANGE)) if args.changes else report(source))
    except (OSError, ValueError, csv.Error) as error:
        parser.exit(1, f"Stopped. {error}\n")
