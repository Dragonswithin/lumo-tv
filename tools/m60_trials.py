#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Review independent offscreen M60-D1 trials with both accepted changes present.

Compare only like signal states and key order. Retain cold openings and the
three five-second windows following the first Exit and the first Back.
"""
import argparse
from collections import defaultdict
import csv
from pathlib import Path
from statistics import mean, median

from stock_review import number, read_rows

BASE = Path(__file__).resolve().parents[1] / "examples"
COMMON = "input signal first_close variant run divisor".split()
ACTIVITY = COMMON + ("window after wall_ms background_ms voluntary ui_ms ui_voluntary "
                     "main quiet power no_signal updates").split()
DISPATCH = COMMON + "opening queue_ms drawing_ms total_ms close close_queue_ms close_draw_ms close_ms".split()
RAPID = COMMON + "trip down_ms audio_ms close returned".split()
INFRARED = COMMON + ("press key reports first_ms second_ms max_gap_ms transmit_ms "
                     "window_entries window_prior_ms window_ms handlers handler_ms frame_ms").split()
VARIANTS = ("stock", "timer", "round", "ceil", "period", "tenth", "scoped", "guard")
VISITS = ("stock", "startup", "period", "tenth", "scoped", "guard")
LABELS = {"stock":"Reference", "timer":"Zero to 1 ms", "round":"Add 1 ms", "scoped":"Named worker",
          "guard":"Long waits",
          "ceil":"Add 2 ms", "period":"App 58 ms", "tenth":"App 100 ms", "startup":"Server exec"}
CADENCE = {"period": (78, 90), "tenth": (45, 53)}
SIGNALS = ("empty", "1080p120")
SCHEDULER = ("case sequence variant duration_us process_cpu_us voluntary period_ms calls "
             "minimum_us middle_us p95_us maximum_us initial_pause resumed single_pause "
             "resumed_trigger deleted").split()
PERIODS = {"main": (50,500,1000), "short": (5,10,16,25,33,100)}
WORKERS = ("APPBGThread","LumoTiming")
WORKER = ["worker",*SCHEDULER]
REVERSAL = "variant file_bytes changed_positions normal interrupted rejected_inputs".split()
FILES = {"startup": (1097,86), "period": (3253432,1), "tenth": (3253432,1),
         "timer": (168816,4), "round": (168816,4), "ceil": (168816,5),
         "scoped": (168816,155), "guard": (168816,158)}
PAIRED = ("stock","scoped","scoped","stock")
LONG_WAITS = ("stock","guard","guard","stock")


def check(test, message):
    if not test:
        raise ValueError(message)


def identity(row, *, revisit=False):
    signal, order, variant = row["signal"], row["first_close"], row["variant"]
    if revisit:
        check(row["input"] == "HDMI-5" and signal == "1080p120" and variant in VISITS
              and (variant == "stock" or order == "Exit"), "Expected video after reselecting HDMI-5")
    else:
        check(row["input"] == "HDMI-1" and signal in SIGNALS and variant in VARIANTS, "Unexpected HDMI-1 trial")
    check(row["divisor"] == "4" and order in ("Exit", "Back"), "Unknown clock or first dismissal")
    return signal, order, variant, number(row["run"], positive=True)


def closings(order):
    a, b = ("Exit", "Back") if order == "Exit" else ("Back", "Exit")
    return a, b, a, b


def intervals(signal, order):
    a, b, *_ = closings(order)
    return ("Initial", a, b, a, b) if signal == "empty" else ("Initial", a, a, a, b, b, b, a, b)


def group(rows, columns, kind, *, revisit=False):
    result = defaultdict(list)
    for row in rows:
        check(row.keys() == set(columns), "Unexpected trial fields")
        key = identity(row, revisit=revisit)
        signal, order, variant, _ = key
        n = len(result[key])
        if kind == "activity":
            expected = intervals(signal, order)
            check(n < len(expected) and number(row["window"]) == n+1 and row["after"] == expected[n],
                  "Missing or misordered idle window")
            values = {k:number(row[k], decimal=k in ("background_ms", "ui_ms")) for k in ACTIVITY[8:]}
            check(20000 <= values["wall_ms"] < 21000 and
                  max(values["background_ms"], values["ui_ms"]) <= values["wall_ms"]/4+1,
                  "Unexpected window length or CPU time")
            main = values["main"]
            check(0 <= values["quiet"] <= main <= 105 and 4 <= values["power"] <= 6
                  and 9 <= values["no_signal"] <= 11 and 160 <= values["updates"] <= 205,
                  "Unexpected callback counts")
            if signal == "empty":
                low, high = CADENCE.get(variant, (85, 105))
                check(low <= main <= high and main == values["quiet"], "Wrong main callback cadence")
            result[key].append(values)
        else:
            check(n < 4 and number(row["opening"]) == n+1 and row["close"] == closings(order)[n],
                  "Missing or misordered opening and dismissal")
            values = {k:number(row[k]) for k in ("queue_ms","drawing_ms","total_ms",
                                                "close_queue_ms","close_draw_ms","close_ms")}
            check(values["queue_ms"] > 0 and values["close_queue_ms"] > 0
                  and abs(values["close_ms"] - values["close_queue_ms"] - values["close_draw_ms"]) <= 1
                  and abs(values["total_ms"] - values["queue_ms"] - values["drawing_ms"]) <= 1,
                  "Request and drawing time disagree")
            result[key].append(values)
    return result


def matched(activity, dispatch, *, revisit=False):
    windows = group(activity, ACTIVITY, "activity", revisit=revisit)
    keys = group(dispatch, DISPATCH, "keys", revisit=revisit)
    check(windows and windows.keys() == keys.keys(), "Need matching activity and opening records")
    for key in windows:
        signal, order, variant, run = key
        check(len(windows[key]) == len(intervals(signal, order)) and len(keys[key]) == 4,
              "Incomplete boot")
        check((signal, order, "stock", run) in keys, "Missing matched reference in this round")
        yield key, windows[key], keys[key]


def describe(trials, *, revisit=False):
    series = defaultdict(list)
    for (signal, order, variant, run), windows, keys in trials:
        series[signal, order, variant].append((run, windows, keys))
    check(series, "No completed boots")
    route = "HDMI-5, second visit" if revisit else "HDMI-1"
    lines = [f"M60-D1   Settings and waiting launcher installed in the guest   {route}   divisor 4",
             "CPU ms per nominal 5 guest seconds. Voluntary switches per guest second.",
             "Menu in wall ms. First use and the median of three repeats are separate."]
    for signal in SIGNALS:
        for order in ("Exit", "Back"):
            if (signal, order, "stock") not in series:
                continue
            lines.extend(("", f"{signal}   {order} first",
                          "Trial            Run    BG CPU    Vol/s   UI CPU    Main    First   Repeat   Queue   Draw"))
            for variant in VISITS if revisit else VARIANTS:
                for run, windows, keys in sorted(series.get((signal, order, variant), [])):
                    bg = mean(r["background_ms"] for r in windows)
                    ui = mean(r["ui_ms"] for r in windows)
                    rate = 4000 * sum(r["voluntary"] for r in windows) / sum(r["wall_ms"] for r in windows)
                    main = sum(r["main"] for r in windows)
                    opening = keys[0]["total_ms"]
                    total, queue, draw = (median(row[k] for row in keys[1:])
                                          for k in ("total_ms","queue_ms","drawing_ms"))
                    lines.append(f"{LABELS[variant]:16s}{run:4d} {bg:9.2f} {rate:8.2f} {ui:8.2f}"
                                 f" {main:7d} {opening:8d} {total:8d} {queue:7d} {draw:6d}")
            if signal == "1080p120":
                for run, windows, _ in sorted(series[signal, order, "stock"]):
                    for key in ("Exit","Back"):
                        start = intervals(signal, order).index(key)
                        times = ", ".join(f'{r["ui_ms"]:.2f}' for r in windows[start:start+3])
                        lines.append(f"  Reference {run} after first {key}   UI CPU ms   {times}")
            for run, _, keys in sorted(series[signal, order, "stock"]):
                pairs = zip(closings(order),keys,strict=True)
                times = ", ".join(f"{k} {v['close_queue_ms']}" for k,v in pairs)
                lines.append(f"  Reference {run} dismissal queue to handler in wall ms   {times}")
    lines.extend(("", "Main counts include every idle window in that boot.",
                  "Queue and Draw are separate repeat medians. Their sum can differ from Repeat.",
                  "Virtual timing and callback counts do not establish TV speed or power draw."))
    return "\n".join(lines)


def review(root, *, revisit=False):
    prefix = "m60-revisit-" if revisit else "m60-"
    activity = read_rows(root/(prefix+"activity.csv"), ACTIVITY)
    dispatch = read_rows(root/(prefix+"dispatch.csv"), DISPATCH)
    return describe(matched(activity, dispatch, revisit=revisit), revisit=revisit)


def rapid(rows):
    """Keep Menu to Down spacing distinct from the time to the settled Audio row."""
    groups = defaultdict(list)
    for row in rows:
        check(row.keys() == set(RAPID), "Unknown rapid input fields")
        signal, close, variant, run = identity(row)
        check(close == "Exit" and variant in ("stock","period","tenth","ceil","scoped","guard"), "Unknown rapid pair")
        group = groups[signal, variant, run]
        i = len(group)
        down, audio = (number(row[k], positive=True) for k in ("down_ms", "audio_ms"))
        check(i < 4 and number(row["trip"]) == i+1 and down < audio,
              "Invalid trip or second key timing")
        check(row["close"] == ("Exit" if signal == "empty" or i%2==0 else "Back")
              and row["returned"] == ("title" if signal == "empty" else "chart"),
              "Wrong close order or missing input return")
        group.append((down, audio))
    check(groups, "No rapid key observations")
    lines = ["HDMI-1 rapid Menu and Down   Wall ms from queue to confirmed Audio",
             "Gap is the median time to queue Down over the three repeats.",
             "", "Input        Variant          Run  First  Repeat   Gap  Change from reference"]
    for signal in SIGNALS:
        for arm in VARIANTS:
            for key, data in sorted(groups.items()):
                if key[:2] != (signal,arm):
                    continue
                run = key[-1]
                original = groups.get((signal,"stock",run))
                check(original and len(original) == len(data) == 4, "Missing trips or matching control")
                gap, repeat = (median(row[k] for row in data[1:]) for k in (0,1))
                delta = repeat - median(row[1] for row in original[1:])
                difference = "reference" if arm == "stock" else f"{delta:+d} ms"
                lines.append(f"{signal:13s}{LABELS[arm]:16s}{run:4d}{data[0][1]:7d}{repeat:8d}"
                             f"{gap:6d}  {difference}")
    return "\n".join(lines)


def infrared(rows, dispatch):
    """Match each reference key to the same boot's confirmed frames.

    Each counter records a routine entry without the key argument.
    A single handler, the key order and a matching frame are all required.
    One earlier run recorded the count but only timed the first report.
    """
    captures = defaultdict(list)
    for row in rows:
        check(row.keys() == set(INFRARED), "Unexpected controller fields")
        port = row["input"]
        signal, first, arm, run = identity(row, revisit=port == "HDMI-5")
        check(arm == "stock", "Use the unchanged controller reference")
        key = (port, signal, first, arm, run)
        group_rows = captures[key]
        a, b, c, d = closings(first)
        sequence = ("Menu", a, "Menu", b, "Menu", "Down", "Up", c, "Menu", d)
        i = len(group_rows)
        check(i < len(sequence) and row["key"] == sequence[i] and number(row["press"]) == i+1,
              "Incorrect input sequence")
        sample = {f: number(row[f]) for f in INFRARED[8:] if f != "second_ms"}
        check(sample["reports"] == 2 and sample["window_entries"] == 4 and sample["handlers"] == 1,
              "Unexpected input counters")
        check(0 < sample["first_ms"] <= sample["window_ms"] <= sample["handler_ms"]+1 and
              0 <= sample["window_ms"]-sample["window_prior_ms"] <= sample["max_gap_ms"]+1 and
              sample["handler_ms"] <= sample["frame_ms"]+1 and
              sample["first_ms"] < sample["transmit_ms"] and sample["max_gap_ms"] > 0,
              "Incorrect controller or frame order")
        if row["second_ms"]:
            second = number(row["second_ms"])
            check(sample["first_ms"] < second <= sample["transmit_ms"]+1, "Unconfirmed second report")
            sample["second_ms"] = second
        group_rows.append(sample)
    check(captures, "No controller observations")
    lines = ["Reference infrared keys   Median wall ms since queue, grouped by boot",
             "Input  Signal    First  Run  Keys    Report 1  Report 2   Window  Handler    Frame   Max gap"]
    counts = defaultdict(lambda:[0,0,0,0,0])
    for (port, signal, first, arm, run), samples in sorted(captures.items()):
        openings = dispatch.get(port, {}).get((signal, first, arm, run), [])
        check(len(samples) == 10 and len(openings) == 4, "Incomplete matching controller run")
        for (m, end), opening in zip(((0,1), (2,3), (4,7), (8,9)), openings, strict=True):
            for idx, prefix in ((m, ""), (end, "close_")):
                frame = "close_ms" if prefix else "total_ms"
                check(samples[idx]["handler_ms"] == opening[prefix+"queue_ms"]
                      and samples[idx]["frame_ms"] == opening[frame], "Different opening record")
        for name, indices in (("Menu", (0,2,4,8)), ("Close", (1,3,7,9)), ("Arrows", (5,6))):
            subset = [samples[i] for i in indices]
            totals = counts[port,signal]
            for sample in subset:
                if "second_ms" not in sample:
                    totals[4] += 1
                    continue
                totals[0 if name=="Menu" else 2] += 1
                if name == "Menu" and sample["window_prior_ms"] > sample["second_ms"]:
                    totals[1] += 1
                if name != "Menu" and sample["window_ms"] < sample["second_ms"]:
                    totals[3] += 1
            fields = ("first_ms", "second_ms", "window_ms", "handler_ms", "frame_ms")
            times = [(f"{median(row[field] for row in subset):8g}" if all(field in row for row in subset)
                      else "       -") for field in fields]
            lines.append(f"{port} {signal:9s} {first:5s} {run:4d}  {name:6s} " + " ".join(times)
                         + f" {max(row['max_gap_ms'] for row in subset):9d}")
    for (port,signal),(menus,late,others,early,unknown) in sorted(counts.items()):
        lines.append(f"{port} {signal}   Window entry observed after report 2 for {late}/{menus} Menu keys,"
                     f" before it for {early}/{others} other keys. Untimed second reports {unknown}.")
    lines.append("Two controller messages and four window entries accompanied a single TV key handler.")
    lines.append("An unmeasured second time is blank. No message is assigned a press or release meaning.")
    return "\n".join(lines)


def controller(folder):
    records = list(read_rows(folder/"m60-infrared.csv", INFRARED))
    dispatch = {}
    for port in {row["input"] for row in records}:
        revisit = port == "HDMI-5"
        filename = "m60-revisit-dispatch.csv" if revisit else "m60-dispatch.csv"
        dispatch[port] = group(read_rows(folder/filename, DISPATCH), DISPATCH, "keys", revisit=revisit)
    return infrared(records, dispatch)


def scheduler(rows, *, sequence=None):
    """Independent ARM clients, two opposite trial orders, no full-system timing."""
    cases = {}
    if sequence is None:
        sequence = (*VARIANTS[:4], *reversed(VARIANTS[:4]))
    for row in rows:
        case, arm = row["case"], row["variant"]
        check(case in PERIODS and row.keys() == set(SCHEDULER), "Unknown scheduler input")
        index = number(row["sequence"], positive=True)
        check(1 <= index <= len(sequence) and arm == sequence[index-1], "Unexpected trial order")
        metrics = [number(row[k]) for k in SCHEDULER[3:]]
        duration, cpu, switches, period, count, low, middle, p95, high, paused, resumed, held, wake, deleted = metrics
        nominal = 5200000 if case == "main" else 2500000
        check(nominal-1000 <= duration < nominal+100000 and cpu > 0 and switches > 0,
              "Incorrect ARM sample")
        check(not (paused or held or deleted) and resumed > 0 and wake > 0, "Timer lifecycle failed")
        check(period in PERIODS[case] and 1 < count <= 2048 and 0 <= low <= middle <= p95 <= high < duration,
              "Invalid timer observations")
        same = (duration, cpu, switches, paused, resumed, held, wake, deleted)
        shared, rates = cases.setdefault((case, index), (same, {}))
        check(same == shared and period not in rates, "Duplicate or conflicting timer group")
        rates[period] = count
    lines = ["Isolated ARM timers   Synthetic jobs, separate from TV and full-system results",
             "Process CPU ms and voluntary switches cover each entire sample."]
    for case, periods in PERIODS.items():
        lines.extend(("", f"{case}   Callback counts for {' / '.join(map(str,periods))} ms periods",
                      "Order   Variant          CPU ms    Switches    Counts"))
        for index, arm in enumerate(sequence,1):
            check((case,index) in cases, "Incomplete scheduler sequence")
            stats, counts = cases[case,index]
            check(set(counts) == set(periods), "Missing client period")
            lines.append(f"{index:5d}   {LABELS[arm]:15s} {stats[1]/1000:7.2f} {stats[2]:11d}    "
                         + " / ".join(str(counts[p]) for p in periods))
    lines.append("The short intervals are synthetic. Compare their counts before judging CPU savings.")
    return "\n".join(lines)


def reversals(rows):
    """Each trial must restore the complete reference with both accepted changes."""
    seen = {}
    for row in rows:
        check(row.keys() == set(REVERSAL), "Unexpected reversal fields")
        arm = row["variant"]
        check(arm in FILES and arm not in seen, "Unknown or duplicate rehearsal")
        length, changed = number(row["file_bytes"]), number(row["changed_positions"])
        check((length, changed) == FILES[arm], "Unexpected candidate size or change count")
        rejected = number(row["rejected_inputs"])
        results = (row["normal"], row["interrupted"])
        check(set(results) <= {"yes","no"} and rejected <= 3, "Invalid rehearsal evidence")
        seen[arm] = (*results, rejected)
    check(seen.keys() == FILES.keys(), "Missing independent reversal")
    lines = ["Eight-file guest reference   One experimental file at a time",
             "Variant             Bytes  Changed   Normal   Interrupted    Rejected"]
    for arm, (length, changed) in FILES.items():
        normal, interrupted, rejected = seen[arm]
        warning = "" if normal == interrupted == "yes" and rejected == 3 else "  HOLD"
        lines.append(f"{LABELS[arm]:16s}{length:9,d}{changed:9d}{normal:>9s}{interrupted:>14s}"
                     f"{rejected:10d}/3{warning}")
    lines.append("Interrupted means a software exception after verification. Power loss and physical recovery remain untested.")
    return "\n".join(lines)


def worker_comparison(rows, *, limited=False):
    """The same jobs under both names distinguish a targeted adjustment from a general one."""
    groups = defaultdict(list)
    for row in rows:
        check(row.keys() == set(WORKER) and row["worker"] in WORKERS, "Unexpected worker")
        groups[row["worker"]].append({k:row[k] for k in SCHEDULER})
    check(set(groups) == set(WORKERS), "Need both worker names")
    sequence = LONG_WAITS if limited else PAIRED
    return "\n\n".join("Worker " + label + "\n" + scheduler(groups[label],sequence=sequence)
                       for label in WORKERS)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", nargs="?", type=Path, default=BASE)
    options = parser.add_mutually_exclusive_group()
    options.add_argument("--scheduler", action="store_true", help="Only review the isolated timer client runs")
    options.add_argument("--worker", action="store_true", help="Compare identical jobs under different worker names")
    options.add_argument("--reversals", action="store_true", help="Verify the single-file reversal records")
    options.add_argument("--ordinary", action="store_true", help="Leave waits below 49 ms unchanged")
    options.add_argument("--rapid", action="store_true", help="Only review Menu and immediate Down")
    options.add_argument("--revisit", action="store_true", help="Only review HDMI-5 on the second visit")
    options.add_argument("--infrared", action="store_true", help="Check controller and key dispatch observations")
    try:
        args = parser.parse_args()
        if args.scheduler:
            print(scheduler(read_rows(args.folder/"m60-timers.csv", SCHEDULER)))
        elif args.reversals:
            print(reversals(read_rows(args.folder/"m60-reversals.csv", REVERSAL)))
        elif args.worker:
            print(worker_comparison(read_rows(args.folder/"m60-workers.csv", WORKER)))
        elif args.ordinary:
            print(worker_comparison(read_rows(args.folder/"m60-ordinary.csv", WORKER),limited=True))
        elif args.rapid:
            print(rapid(read_rows(args.folder/"m60-rapid.csv", RAPID)))
        elif args.infrared:
            print(controller(args.folder))
        else:
            print(review(args.folder, revisit=args.revisit))
    except (OSError, csv.Error, ValueError) as error:
        parser.exit(1,f"Stopped. {error}\n")
