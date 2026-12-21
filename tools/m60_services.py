#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Review stopped and restarted services in disconnected M60-D1 guests.

One row per settled interval. Counts describe the last reading in each
interval. Multiple distinct states invalidate claims of stable ownership.
No argument, task identity, memory address or unfiltered log is required.
"""
from collections import defaultdict
import argparse
import csv
from pathlib import Path

from stock_review import number, read_rows

EXAMPLE = Path(__file__).resolve().parents[1] / "examples/m60-services.csv"
PAIR = ("survey", "rest", "missing", "early", "reply", "finish")
OPTIONAL = ("tcp", "udp", "provision", "helper", "serial")
PASSIVE = ("survey", "standby")
ORDER = (*PAIR, "standby", *OPTIONAL)
WITH_COMPANION = ("provision","helper")
COMPANIONS = ("companions","linked","companion_kept","companion_kib")
RETRIES = ("before_stop", "after_stop", "first_retry_ms")
CLIENTS = ("browser", "cast")
ACTIVITY = tuple(role + suffix for role in CLIENTS for suffix in ("","_peak","_kept","_same_end"))
FAULT = ("missing","early")
LABELS = {"survey":"Observation", "rest":"Manager cycle", "missing":"Missing program",
          "early":"Early exit", "tcp":"TCP diagnostic", "udp":"UDP diagnostic",
          "provision":"Provisioning", "helper":"Amazon helper", "serial":"Serial bridge",
          "reply":"Power readback", "finish":"Exit request", "standby":"Timed control"}
PHASES = ("stable", "stopped", "started")
FIELDS = ("case variant phase readings states managers servers owner startup_exit wrapper_exit "
          "other_exits target kept new other_kept ui_kept server_kept through private_kib exercise "
          "service_misses storage_reads storage_misses watchdog after_start standby").split() + list(COMPANIONS + RETRIES + ACTIVITY)


def check(condition, message):
    if not condition:
        raise ValueError(message)


def check_row(row):
    check(row.keys() == set(FIELDS), "Unexpected service fields")
    case, arm = row["case"], row["variant"]
    check(case in LABELS and arm in (("stock","startup") if case in PAIR else ("stock",)),
          "Unknown or combined service experiment")
    phase, owner = row["phase"], row["owner"]
    check(phase in PHASES and owner in ("init","logwrapper","other","incomplete"),
          "Unexpected interval or parent")
    out = {}
    for k in FIELDS[3:]:
        if k in ("owner","exercise"):
            out[k] = row[k]
        elif (k in ("other_exits","startup_exit","wrapper_exit") and owner == "incomplete"
              or k == "private_kib" and (case not in OPTIONAL or row["target"] == "0")
              or k in COMPANIONS and case not in WITH_COMPANION
              or k in RETRIES and case not in FAULT
              or k == "first_retry_ms" and row["before_stop"] == "0"
              or k == "companion_kib" and row["companions"] == "0"
              or k == "after_start" and case in PASSIVE):
            check(row[k] == "", "Unavailable readings must be blank")
            out[k] = None
        else:
            out[k] = number(row[k])
    check(out["readings"] >= 6 and 0 < out["states"] <= out["readings"], "Short service interval")
    check(max(out["ui_kept"], out["other_kept"], out["through"],out["after_start"] or 0) <= 1 and out["standby"] == 1
          and out["storage_reads"] >= 2 and out["watchdog"] >= 2, "Incomplete health checks")
    check(out["kept"] + out["new"] == out["target"] and out["server_kept"] <= out["servers"],
          "Inconsistent process counts")
    for role in CLIENTS:
        check(out[role+"_kept"] <= out[role] <= out[role+"_peak"] and out[role+"_same_end"] <= 1,
              "Inconsistent client membership")
    if phase == "stable":
        check(out["new"] == 0 and out["other_kept"] and out["ui_kept"]
              and out["server_kept"] == out["servers"], "Invalid reference identities")
    if phase != "started":
        check(out["through"] == 1, "Only a restart can lose a surviving identity")
    if case not in OPTIONAL:
        check(out["target"] == out["managers"], "The manager is the tracked process")
    if case in FAULT and out["before_stop"]:
        check(out["first_retry_ms"] >= (5000 if case=="early" else 1), "Wrong time to new launch")
    if case in WITH_COMPANION:
        check(out["companion_kept"] <= out["companions"] and out["linked"] <= out["companions"],
              "Companion counts disagree")
        if phase == "stable":
            check(out["companion_kept"] == out["companions"], "Wrong initial companion count")
    if owner != "incomplete":
        check(out["managers"] == 1 and out["servers"] == 2,
              "Cannot establish ownership with a missing server pair")
    expected = {"early":"exit23","missing":"absent","reply":"power","finish":"power"}.get(case,"ordinary")
    check(out["exercise"] in (expected,"unconfirmed"), "Wrong service exercise")
    return out


def trials(rows):
    groups = defaultdict(dict)
    for row in rows:
        values = check_row(row)
        group = groups[row["case"],row["variant"]]
        check(row["phase"] not in group, "Duplicate interval")
        group[row["phase"]] = values
    check(groups, "Missing observations")
    for (case, arm), group in groups.items():
        if case in PAIR:
            check((case,"stock") in groups and (case,"startup") in groups, "Need both startup modes")
        expected = PHASES[:1] if case in PASSIVE else PHASES
        check(tuple(group) == expected, "Missing or misordered intervals")
        first = group["stable"]
        for stage in group.values():
            check(stage["kept"] <= first["target"] and stage["server_kept"] <= first["servers"],
                  "Too many retained identities")
            if case in WITH_COMPANION:
                check(stage["companion_kept"] <= first["companions"], "Too many original companions")
            for k in ("exercise","standby","service_misses","storage_reads","storage_misses","watchdog",
                      "after_start",*RETRIES,*ACTIVITY):
                check(stage[k] == first[k], "Mixed boot evidence")
    return groups


def intact(row, arm):
    counts = (row["managers"],row["servers"],row["owner"],row["startup_exit"],
              row["wrapper_exit"],row["other_exits"])
    return counts == ((1,2,"init",1,1,0) if arm == "stock" else (1,2,"logwrapper",0,1,0))


def assess(case, arm, group):
    """A failed outcome is useful evidence. Keep it in the comparison."""
    first = group["stable"]
    flags = dict(steady=all(v["states"] == 1 for v in group.values()),
                 interface=all(v["ui_kept"] for v in group.values()),
                 exercise=first["exercise"] != "unconfirmed")
    for role in CLIENTS:
        flags[role] = bool(first[role] and first[role] == first[role+"_kept"] and first[role+"_same_end"])
    if case in FAULT:
        flags["initial"] = first["managers"] == 0 and first["servers"] == 1
        # Retain the original prediction even if init retried by itself.
        flags["retried"] = first["before_stop"] == 0 and first["after_stop"] == 1
    else:
        flags["initial"] = intact(first, arm)
    if case in PASSIVE:
        return flags
    flags["watchdog"] = bool(first["after_start"])
    mid, end = group["stopped"], group["started"]
    flags["final"] = intact(end, arm)
    if case=="finish":
        flags["returned"] = end["new"] == 1 and end["server_kept"] == 1
    elif case in OPTIONAL:
        if case in WITH_COMPANION:
            flags["companion"] = (first["companions"] == first["linked"] == 1
                                  and mid["companions"] == 0 and end["companions"] == end["linked"] == 1
                                  and end["companion_kept"] == 0)
        flags["unaffected"] = all(v["other_kept"] and intact(v,arm) for v in (mid,end))
        flags["stopped"] = mid["target"] == first["target"] - 1 and mid["new"] == 0
        flags["returned"] = end["target"] == first["target"] and end["new"] == 1 and end["through"]
    else:
        flags["stopped"] = mid["managers"] == 0 and mid["servers"] == mid["server_kept"] == 1
        flags["returned"] = end["new"] == 1 and end["server_kept"] == 1 and end["through"]
    return flags


def report(rows):
    groups = trials(rows)
    lines = ["Isolated M60-D1 guests   SmartCast supervision and single service checks",
             "Numbers show the final reading before, during and after the requested stop.",
             "Target is the manager or the named optional group. Both diagnostics share a name.",
             "", "Case              Startup    Managers  Servers  Target   Final parent   Result"]
    for case in ORDER:
        for arm in ("stock","startup"):
            if (case,arm) not in groups:
                continue
            group = groups[case,arm]
            flags = assess(case, arm, group)
            final = group.get("started",group["stable"])
            def column(k):
                return "/".join(str(v[k]) if v[k] is not None else "-" for v in group.values())
            missing = [k for k,ok in flags.items() if not ok]
            outcome = "HOLD " + ", ".join(missing) if missing else "Matched"
            label = "original" if arm == "stock" else "exec"
            lines.append(f"{LABELS[case]:18s}{label:11s}{column('managers'):10s}{column('servers'):9s}"
                         f"{column('target'):9s}{final['owner']:15s}{outcome}")
            for role in CLIENTS:
                count = final[role]
                if final[role+"_peak"] != count or not flags[role]:
                    lines.append(f"  {role.capitalize()}   Original {count}, peak {final[role+'_peak']}, "
                                 f"minimum original members {final[role+'_kept']}, "
                                 f"same final set {'yes' if final[role+'_same_end'] else 'no'}")
            if case in OPTIONAL:
                lines.append(f"  Private KiB in selected leaders   {column('private_kib')}")
            if case in WITH_COMPANION:
                lines.append(f"  Companion count   {column('companions')}    Private KiB   {column('companion_kib')}")
            if case in FAULT:
                initial = group["stable"]
                delay = initial["first_retry_ms"]
                when = "" if delay is None else f"    First retry after {delay} guest ms"
                lines.append(f"  Further launch attempts before / after requested stop    "
                             f"{initial['before_stop']} / {initial['after_stop']}{when}")
            if case == "finish":
                lines.append(f"  Later window   New managers {final['new']}, "
                             f"original servers {final['server_kept']}, "
                             f"both power replies confirmed {'yes' if flags['exercise'] else 'no'}")
    if any(key[0] in FAULT for key in groups):
        lines.append("Failure trials predicted no restart until requested. An automatic retry fails that prediction.")
    if ("finish","stock") in groups:
        lines.append("One normal exit request, no manual restart. Counts alone cannot establish an exit.")
    lines.extend(("", "Matched describes the observed process pattern and requested guest standby.",
                  "Private pages are snapshots of selected leaders. No saving or live compatibility is implied."))
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", nargs="?", type=Path, default=EXAMPLE)
    try:
        print(report(read_rows(parser.parse_args().csv,FIELDS)))
    except (OSError, ValueError, csv.Error) as error:
        parser.exit(1,f"Stopped. {error}\n")
