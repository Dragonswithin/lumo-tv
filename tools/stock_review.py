# SPDX-License-Identifier: GPL-2.0-or-later
"""Review redacted SmartCast measurements on the host. No connection to a TV."""

import argparse
import csv
from pathlib import Path
import re
from statistics import median
import sys

SAMPLE = Path(__file__).resolve().parents[1] / "examples" / "settings.csv"
REOPEN = ("second_ms", "third_ms", "fourth_ms")
CLOSE = ("exit_1_ms", "back_1_ms", "exit_2_ms", "back_2_ms")
PANEL = [
    "comparison", "port", "signal", "connection", "services", "variant", "preview",
    "first_ms", *REOPEN, "repeat_median_ms",
]
SETTINGS = [*PANEL, *CLOSE, "close_median_ms"]
QUICK = [*PANEL, "firmware", "emulator", "divisor", "dismissals", "confirmed_pairs", "visible_returns"]
ROLLBACK = [
    "candidate", "condition", "file_bytes", "changed_positions",
    "kept_saved_services", "restored_system", "restored_card",
]
CHANGES = {"panel": "Settings", "wait": "Storage launcher", "startup": "SmartCast startup", "timer": "Shared timer"}
RUNTIME = (
    "group process count matched_all_samples self_ticks reaped_child_ticks "
    "pss_before_kib private_before_kib pss_after_kib private_after_kib"
).split()


def read_rows(path, columns):
    if not path.is_file():
        raise ValueError("Supply a regular, redacted CSV file.")
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = csv.reader(stream, strict=True)
        header = next(rows, [])
        if not set(columns).issubset(header) or len(set(header)) != len(header) or "" in header:
            raise ValueError("Unexpected columns. See docs/build.md for the CSV format.")
        for values in rows:
            if len(values) != len(header):
                raise ValueError(f"Wrong column count at row {rows.line_num}.")
            yield dict(zip(header, values))


def number(value, *, decimal=False, positive=False):
    pattern = r"[0-9]{1,18}(?:\.[0-9]{1,6})?" if decimal else r"[0-9]{1,18}"
    if not re.fullmatch(pattern, value):
        raise ValueError("Expected a nonnegative measurement.")
    n = float(value) if decimal else int(value)
    if positive and n <= 0:
        raise ValueError("Expected a positive measurement.")
    return n


def label(value):
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9 ,.+_/-]{0,79}", value):
        raise ValueError("Expected a short, redacted label.")
    return value


def timings(row, *, quick=False):
    """Check medians against their own trials. The first opening is always separate."""
    def checked_median(values, field):
        computed = median(values)
        if computed != number(row[field], decimal=True, positive=True):
            raise ValueError(f"{field} disagrees with the recorded key timings.")
        return computed

    first = number(row["first_ms"], positive=True)
    repeats = [number(row[k], positive=True) for k in REOPEN]
    opening = checked_median(repeats, "repeat_median_ms")
    closing = None
    if not quick:
        closing = checked_median([number(row[k], positive=True) for k in CLOSE], "close_median_ms")
    return first, opening, f"{min(repeats)}–{max(repeats)}", closing


def other_settings_costs(stock, short):
    """Navigation and idle time are independent of the transition latency."""
    def pair(key, *, decimal=False):
        values = (stock.get(key, ""), short.get(key, ""))
        return tuple(number(v, decimal=decimal) if v else None for v in values)

    for key, action in (("down_ms", "Down to Audio"), ("up_ms", "Up to Picture")):
        a, b = pair(key)
        if None not in (a, b):
            yield f"  {action:<28}{a} -> {b} ms (one press each)"

    counts = pair("idle_windows")
    if None in counts or 0 in counts:
        return
    if counts[0] != counts[1]:
        yield "  Idle window counts differ. No idle CPU comparison."
        return
    costs = []
    for key, title in (("ui_initial_ms", "UI before Menu"),
                       ("ui_cpu_mean_ms", "UI mean"),
                       ("bg_cpu_mean_ms", "Background mean")):
        a, b = pair(key, decimal=True)
        if None not in (a, b):
            costs.append(f"    {title:<26}{a:.2f} -> {b:.2f} ms")
    if costs:
        yield f"  Guest CPU time per 5 s idle window ({counts[0]} windows per boot)"
        yield from costs


def settings_report(rows, comparison=None, *, quick=False):
    pairs = {}
    for row in rows:
        if comparison is not None and row["comparison"] != comparison:
            continue
        variant = row["variant"]
        if variant not in {"stock", "short"}:
            continue
        name = label(row["comparison"])
        pair = pairs.setdefault(name, {})
        if variant in pair:
            raise ValueError("Duplicate panel within one comparison.")
        pair[variant] = row

    title = "Menu then immediate Down to Audio" if quick else "Settings"
    lines = [title + " in the stock OS emulator (wall milliseconds for key presses)"]
    incomplete = 0
    for name, pair in sorted(pairs.items()):
        if pair.keys() != {"stock", "short"}:
            incomplete += 1
            continue
        a, b = pair["stock"], pair["short"]
        for field in ("port", "signal", "connection", "services", "firmware", "emulator", "divisor", "dismissals", "harness"):
            if field in a or field in b:
                if a.get(field) != b.get(field):
                    raise ValueError(f"Cannot compare panels with different {field} values.")
                label(a[field])
        port = a["port"]
        if port not in {f"HDMI-{i}" for i in range(1, 6)}:
            raise ValueError("Unknown HDMI input.")
        if "divisor" in a:
            number(a["divisor"], positive=True)
        first_a, open_a, spread_a, close_a = timings(a, quick=quick)
        first_b, open_b, spread_b, close_b = timings(b, quick=quick)
        delta = 100 * (open_b / open_a - 1)
        first = "First trip to Audio" if quick else "First opening"
        repeat = "Repeat median (n=3)" if quick else "Reopen median (n=3)"
        lines += [
            "",
            f"{port}  {a['signal']}  {name}  ({a['services']} services)",
            f"  {'Source connection':<28}{a['connection']}",
            f"  {first:<28}{first_a} -> {first_b} ms ({first_b-first_a:+d} ms)",
            f"  {repeat:<28}{open_a} -> {open_b} ms ({delta:+.1f}%)",
            f"  {'Repeat range':<28}{spread_a} -> {spread_b} ms",
        ]
        if quick:
            keys = a["dismissals"].split("/")
            if len(keys) != 4 or set(keys) - {"Back", "Exit"}:
                raise ValueError("Expected four Exit or Back confirmations.")
            expected = "no signal title" if a["signal"] == "empty" else "source chart"
            if (any(row["preview"] != expected for row in (a, b))
                    or any(number(row[k]) != 4 for row in (a, b) for k in ("confirmed_pairs", "visible_returns"))):
                raise ValueError("Four complete Menu/Down pairs and four visible returns are required per boot.")
            lines.append(f"  Four verified pairs and returns per panel using {a['dismissals']}.")
        else:
            clear = "No Signal" if a["signal"] == "empty" else "Clear menu"
            lines.append(f"  {clear + ' median (n=4)':<28}{close_a:g} -> {close_b:g} ms")
            lines.extend(other_settings_costs(a, b))
        previews = (a["preview"], b["preview"])
        if a["signal"] == "empty" and previews == ("no signal title",) * 2:
            lines.append("  No Signal title returned. No active video was tested.")
        elif a["signal"] != "empty" and previews == ("source chart",) * 2:
            lines.append("  Source visible before and after dismissal on both panels.")
        else:
            lines.append("  HOLD. Visible return to the source was unverified.")
            if previews == ("opaque black overlay",) * 2:
                lines.append("  Both versions showed a black overlay.")
            elif previews[0] != previews[1]:
                known = {"opaque black overlay", "source chart", "no signal title"}
                left, right = (v if v in known else "unverified" for v in previews)
                lines.append(f"  {'Visible result':<28}{left} -> {right}")
    if len(pairs) == incomplete:
        raise ValueError("No complete stock and short pair for the selected comparison.")
    if incomplete:
        lines.append(f"\nSkipped {incomplete} comparison(s) without a stock and short pair.")
    lines += ["", "Stock -> shorter transition. These timings do not predict latency on the TV."]
    return "\n".join(lines)


INSTALLED = "One-step Settings and waiting storage launcher"
CONTROL_EXPERIMENTS = {"period": "App 58 ms", "tenth": "App 100 ms", "ceil": "Add 2 ms",
                       "round": "Add 1 ms", "scoped": "Named worker", "guard": "Long waits"}
CONTROL_VARIANTS = ("panel", "wait", "startup", *CONTROL_EXPERIMENTS)
CONTROL_SETUP = ["firmware", "emulator", "harness", "divisor", "port", "signal", "connection", "services"]
CONTROLS = [
    *CONTROL_SETUP, "variant", "keys", "menu_frames", "volume", "returns", "watchdog", "stable_services",
    "startup_reads", "startup_missed", "samples", "missed", "seconds", "max_gap", "owner", "exited",
    "sleep_samples", "sleep_children", "launcher_ms", "child_ticks",
]
SUPERVISION = ("direct_reads", "direct_missed", "absent_reads", "duplicate_reads",
               "daemon_identities", "launcher_identities")


def supervision(row):
    """A failed identity read is unknown. A readable absence is a failed boot."""
    if not any(k in row for k in SUPERVISION):
        return None
    if not all(k in row for k in SUPERVISION):
        raise ValueError("Incomplete direct storage observations.")
    reads, missed, absent, duplicate, daemons, launchers = (number(row[k]) for k in SUPERVISION)
    if reads < 2 or absent or duplicate or daemons != 1 or launchers != 1:
        raise ValueError("Expected one continuous launcher and daemon pair on a completed boot.")
    return reads, missed


def check_controls(row):
    """Check one completed walk. The control and each variant use separate boots."""
    for key in CONTROL_SETUP:
        label(row[key])
    divisor = number(row["divisor"], positive=True)
    if (row["port"], row["signal"], row["connection"], row["services"]) != (
            "HDMI-1", "1080p120", "after title", "current"):
        raise ValueError("Expected the active HDMI-1 walk with both saved services.")
    if (number(row["keys"]) != 13 or number(row["returns"]) != 3 or row["watchdog"] != "yes"
            or not re.fullmatch(r"[a-f0-9]{64}", row["menu_frames"])):
        raise ValueError("Incomplete keys, frames, video return or watchdog.")
    levels = row["volume"].split("/")
    if len(levels) != 5:
        raise ValueError("Need five readings of the volume indicator.")
    level = number(levels[1])
    if not 0 < level < 100 or levels != [str(level - 1), str(level), f"{level}m", str(level + 1), str(level)]:
        raise ValueError("Expected mute, unmute and return to the starting level.")
    samples = number(row["samples"])
    seconds = number(row["seconds"], decimal=True)
    gap = number(row["max_gap"], decimal=True)
    if (row["stable_services"] != "yes" or number(row["startup_reads"]) < 2 or samples < 50
            or seconds < 30 * divisor or not 0 < gap < 2 * divisor
            or (gap + 0.001) * (samples - 1) < seconds):
        raise ValueError("Incomplete service observations.")
    for key in ("startup_missed", "missed"):
        number(row[key])
    expected = ("logwrapper", 1) if row["variant"] == "startup" else ("init", 2)
    if (row["owner"], number(row["exited"])) != expected:
        raise ValueError("Unexpected server parent or exited children.")
    children = number(row["sleep_children"])
    sleeps = number(row["sleep_samples"])
    ticks = number(row["child_ticks"])
    number(row["launcher_ms"], decimal=True)
    if not children <= sleeps <= samples or bool(sleeps) != bool(children):
        raise ValueError("Inconsistent polling counts.")
    installed = row.get("baseline") == INSTALLED
    if row["variant"] in CONTROL_EXPERIMENTS and not installed:
        raise ValueError("A timing experiment needs the installed Settings and launcher reference.")
    if installed and (row["variant"] in ("panel", "wait") or supervision(row) is None):
        raise ValueError("The installed comparison needs direct readings with both accepted files fixed.")
    if row["variant"] == "wait" or installed:
        if sleeps or ticks:
            raise ValueError("Polling continued in the waiting launcher.")
    elif children < 6:
        raise ValueError("The original launcher did not exercise six polling periods.")


def controls_report(rows, candidate=None):
    """Match every candidate to one unchanged control and never compare two candidates."""
    indexed = {}
    for row in rows:
        name = row["variant"]
        if name not in ("stock", *CONTROL_VARIANTS) or name in indexed:
            raise ValueError("Expected at most one boot per controls variant.")
        indexed[name] = row
    if "stock" not in indexed or (candidate is not None and candidate not in CONTROL_VARIANTS):
        raise ValueError("Select one controls variant and include the original boot.")
    control = indexed["stock"]
    variants = [candidate] if candidate else [k for k in CONTROL_VARIANTS if k in indexed]
    if not variants or any(k not in indexed for k in variants):
        raise ValueError("Missing the requested controls comparison.")
    lines = [
        "Offline HDMI-1 controls and service checks (1080p120)",
        "Startup and service columns show successful / missed readings.",
        f"{'Variant':<19}{'Startup':>10}{'Service':>10}{'Sleep children':>16}  {'Server parent':<14}{'Exited':>7}",
    ]
    baseline = control.get("baseline")
    if baseline is not None:
        lines.insert(1, f"Starting system — {label(baseline)}")
    lifetimes = []
    for name in ("stock", *variants):
        row = indexed[name]
        check_controls(row)
        if row.get("baseline") != baseline:
            raise ValueError("Controls use different starting systems.")
        lifetime = supervision(row)
        if lifetime is not None:
            lifetimes.append(f"{name} {lifetime[0]}/{lifetime[1]}")
        for key in (*CONTROL_SETUP, "volume", "menu_frames"):
            if row[key] != control[key]:
                raise ValueError(f"Control and candidate differ in {key}.")
        title = CHANGES.get(name, CONTROL_EXPERIMENTS.get(name, "Control"))
        early = f"{row['startup_reads']}/{row['startup_missed']}"
        observed = f"{row['samples']}/{row['missed']}"
        lines.append(f"{title:<19}{early:>10}{observed:>10}{row['sleep_children']:>16}  "
                     f"{row['owner']:<14}{row['exited']:>7}")
    if lifetimes:
        if len(lifetimes) != len(variants) + 1:
            raise ValueError("Direct storage observations must cover both sides of each comparison.")
        lines.append("One storage child per launcher. Readable / missed samples — " + ", ".join(lifetimes) + ".")
    lines += [
        f"13 inputs and three video returns per boot. Volume readings {control['volume']} (m means muted).",
        "Matching menu frames. The volume display cannot confirm audible sound or Cast playback.",
    ]
    return "\n".join(lines)


SESSION_SETUP = ("firmware", "emulator", "harness", "divisor", "port", "signal", "services", "baseline")
SESSION_EVENTS = ("first_seen", "first_gone", "second_seen", "second_gone", "press", "request", "off")
SESSIONS = [
    *SESSION_SETUP, "variant", *SUPERVISION, "session_reads", "session_missed", "writes", "matches", "closed",
    "workers", *SESSION_EVENTS, "watchdog_requests", "power_cycles", "offline", "healthy",
]


def sessions_report(rows):
    """Two independent guest boots, each with a writer followed by a read-only client."""
    pair = sorted(rows, key=lambda row: row["variant"])
    if [row["variant"] for row in pair] != ["stock", "wait"]:
        raise ValueError("Need one original and one waiting launcher.")
    for key in SESSION_SETUP:
        if label(pair[0][key]) != label(pair[1][key]):
            raise ValueError(f"Different storage session setup in {key}.")
    number(pair[0]["divisor"], positive=True)
    lines = ["Offline storage sessions and standby", f"Starting system — {pair[0]['baseline']}",
             "Launcher   Daemon checks   Worker checks   Power press / request / off (wall seconds)"]
    for r in pair:
        if (r["port"], r["signal"], r["services"], r["offline"], r["healthy"]) != (
                "HDMI-1", "empty", "current", "yes", "yes"):
            raise ValueError("Expected a healthy offline guest at the empty HDMI-1 checkpoint.")
        daemon = supervision(r)
        if daemon is None or number(r["session_reads"]) < 5:
            raise ValueError("Missing daemon or worker observations.")
        missed = number(r["session_missed"])
        if [number(r[k]) for k in ("writes", "matches", "closed")] != [1, 2, 2] or r["workers"] != "0/1/0/2/0":
            raise ValueError("Expected one write, two matching reads and two distinct closed sessions.")
        events = [number(r[k], positive=True, decimal=True) for k in SESSION_EVENTS]
        if (any(a >= b for a, b in zip(events, events[1:])) or number(r["watchdog_requests"]) < 2
                or number(r["power_cycles"]) != 1):
            raise ValueError("Worker transitions or requested standby were incomplete or out of order.")
        direct = f"{daemon[0]}/{daemon[1]}"
        workers = f"{r['session_reads']}/{missed}"
        power = " / ".join(r[k] for k in ("press", "request", "off"))
        lines.append(f"{r['variant']:<11}{direct:<16}{workers:<16}{power}")
    lines += ["Checks show readable / missed observations. Each boot saved once, read twice and closed both sessions.",
              "Standby confirmed in the emulator. This check cannot explain startup exits or verify data after restart."]
    return "\n".join(lines)


def rollback_report(rows, candidate=None):
    """Summarize recorded tests. This function has no access to any guest or TV."""
    records = {}
    for row in rows:
        name, case = row["candidate"], row["condition"]
        if name not in CHANGES or case not in ("normal", "interrupt"):
            raise ValueError("Expected a single named candidate and a known test condition.")
        if (name, case) in records:
            raise ValueError("Duplicate rollback trial.")
        size = number(row["file_bytes"], positive=True)
        count = number(row["changed_positions"], positive=True)
        if count > size:
            raise ValueError("More changed positions than file bytes.")
        checks = tuple(row[k] for k in ("kept_saved_services", "restored_system", "restored_card"))
        if set(checks) - {"yes", "no", ""}:
            raise ValueError("Use yes, no or an empty field for rollback checks.")
        records[name, case] = size, count, all(v == "yes" for v in checks)
    if not records or (candidate and candidate not in CHANGES):
        raise ValueError("No matching rollback records.")
    lines = ["Disposable guest filesystem trials", "", "Change                Changed / file bytes   Normal     Interrupted"]
    for name, title in CHANGES.items():
        if candidate and name != candidate:
            continue
        checks = [records.get((name, case)) for case in ("normal", "interrupt")]
        sizes = {item[:2] for item in checks if item}
        if len(sizes) > 1:
            raise ValueError("The two rollback trials describe different edits.")
        size, changed = next(iter(sizes), (None, None))
        numbers = f"{changed:,} / {size:,}" if sizes else "unmeasured"
        normal, interrupted = ("pass" if item and item[2] else "HOLD" for item in checks)
        lines.append(f"{title:<21} {numbers:<22} {normal:<10} {interrupted}")
    lines += ["", "Pass requires both saved services, the reference system and the restored card.",
              "An interrupted trial exercises host cleanup. Physical recovery remains unverified."]
    return "\n".join(lines)


def runtime_report(rows, total_ticks):
    if total_ticks <= 0:
        raise ValueError("Supply the total CPU ticks across all cores for this interval.")
    seen = set()
    total = matched = self_ticks = 0
    pss = pss_change = private = private_change = 0
    measurements = []
    for row in rows:
        group, process = label(row["group"]), label(row["process"])
        if (group, process) in seen:
            raise ValueError("Duplicate process within a group.")
        seen.add((group, process))
        count = number(row["count"], positive=True)
        stable = number(row["matched_all_samples"])
        if stable > count:
            raise ValueError("Matched identities exceed the process count.")
        total += count
        matched += stable
        before = number(row["pss_before_kib"])
        after = number(row["pss_after_kib"])
        own = number(row["private_after_kib"])
        private += own
        private_change += own - number(row["private_before_kib"])
        pss += after
        pss_change += after - before
        ticks = (row["self_ticks"], row["reaped_child_ticks"])
        if stable != count:
            if any(ticks):
                raise ValueError("Changed process identities require blank CPU fields.")
            cpu = None
        else:
            cpu = tuple(number(x) for x in ticks)
            # A reaped child can be credited for work it did before sampling began.
            self_ticks += cpu[0]
            if self_ticks > total_ticks:
                raise ValueError("Process CPU ticks exceed the interval. Check for overlapping rows.")
        measurements.append((cpu, group, process, after, after - before, own, count))
    if not measurements:
        raise ValueError("No runtime samples.")
    lines = [
        f"Saved process sample   {matched}/{total} identities matched throughout",
        f"Total proportional memory   {pss:,} KiB ({pss_change:+,} KiB)",
        f"Private memory within PSS   {private:,} KiB ({private_change:+,} KiB)",
        "",
        "Self CPU  Child CPU    PSS KiB     Change    Private  Process (count) / group",
    ]
    for cpu, group, process, after, change, own, count in sorted(
        measurements, key=lambda r: (-(r[0][0] if r[0] else -1), r[1], r[2])
    ):
        fields = ["       -", "       -"] if cpu is None else [f"{n / total_ticks:8.3%}" for n in cpu]
        lines.append(f"{fields[0]}  {fields[1]}  {after:9,}  {change:+9,}  {own:9,}  {process} ({count}) / {group}")
    lines += [
        "",
        "Memory in KiB. Change is the difference in PSS between the two readings.",
        "CPU percentages use all cores. Reaped child time is shown separately.",
        "A dash means process identity changed. Idle time cannot establish that a service is unused.",
    ]
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="mode", required=True)
    settings = commands.add_parser("settings", help="compare paired Settings measurements")
    settings.add_argument("file", nargs="?", type=Path, default=SAMPLE)
    settings.add_argument("--comparison", help="review just the named comparison in a larger export")
    quick = commands.add_parser("quick", help="compare immediate Menu then Down on the same input")
    quick.add_argument("file", nargs="?", type=Path, default=SAMPLE.with_name("quick-audio.csv"))
    quick.add_argument("--comparison", help="review just the named comparison")
    controls = commands.add_parser("controls", help="compare controls and services with a matched reference")
    controls.add_argument("file", nargs="?", type=Path, default=SAMPLE.with_name("controls.csv"))
    controls.add_argument("--candidate", choices=CONTROL_VARIANTS)
    sessions = commands.add_parser("sessions", help="check two storage workers, readback and guest standby")
    sessions.add_argument("file", nargs="?", type=Path, default=SAMPLE.with_name("storage-sessions.csv"))
    rollback = commands.add_parser("rollback", help="review independent guest rollback records")
    rollback.add_argument("file", nargs="?", type=Path, default=SAMPLE.with_name("rollback.csv"))
    rollback.add_argument("--candidate", choices=CHANGES)
    runtime = commands.add_parser("runtime", help="rank a saved process sample")
    runtime.add_argument("file", type=Path)
    runtime.add_argument("--total-ticks", type=int, required=True, help="all CPU ticks including idle, same interval")
    args = parser.parse_args(argv)
    try:
        if args.mode in {"settings", "quick"}:
            quick_mode = args.mode == "quick"
            rows = read_rows(args.file, QUICK if quick_mode else SETTINGS)
            report = settings_report(rows, args.comparison, quick=quick_mode)
        elif args.mode == "controls":
            report = controls_report(read_rows(args.file, CONTROLS), args.candidate)
        elif args.mode == "sessions":
            report = sessions_report(read_rows(args.file, SESSIONS))
        elif args.mode == "rollback":
            report = rollback_report(read_rows(args.file, ROLLBACK), args.candidate)
        else:
            report = runtime_report(read_rows(args.file, RUNTIME), args.total_ticks)
    except (OSError, ValueError, csv.Error) as exc:
        print(f"Cannot review measurements. {exc}", file=sys.stderr)
        return 2
    print(report)
    return 0


if __name__ == "__main__":
    sys.exit(main())
