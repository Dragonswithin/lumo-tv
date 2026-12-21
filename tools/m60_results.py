#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Recompute the published comparisons from the included redacted measurements."""
import json
import math
from statistics import median
import sys

import m60_controller as controller
import m60_latency as latency
import m60_menu_pair as menu_pair
import m60_windows as windows
import stock_review as review


def hardware(data):
    if (data["model"], data["firmware"], data["input"], data["signal"]) != (
            "M60-D1", "11.0.120.1-1", "HDMI-5", "1080p120 SDR"):
        raise ValueError("Expected the documented HDMI-5 hardware sample")
    camera = data["settings"]
    warm, cold = camera["before_restart"], camera["after_restart"]
    if len(warm) != 3 or len(cold) != 3 or camera["fps_approx"] != 30:
        raise ValueError("Expected three recordings on each side of the restart")
    steps = [r["visible_positions"] for r in warm]
    elapsed = [r["first_motion_to_settle_ms"] for r in warm]
    strips = [r["halfway_frames"] for r in cold]
    if any(len(row) != 5 or any(type(x) is not int or x < 0 for x in row) for row in strips):
        raise ValueError("Need five recorded halfway crossings per opening")
    together = sum(max(row) == min(row) for row in strips)
    keys = ", ".join(r["closing_key"] for r in cold)
    returns = sum(r["picture_returned"] is True for r in cold)
    remote = data["remote"]
    previous, corrected = remote["previous"], remote["corrected"]
    if (remote["client"], remote["panel"], previous["key"], corrected["key"]) != (
            "paired PC CLI", "Audio", "9/0", "4/3"):
        raise ValueError("Expected the paired CLI Exit comparison on Audio")
    for trial in (previous, corrected):
        closed = trial["closed"]
        if not isinstance(closed, list) or not closed or any(type(v) is not bool for v in closed):
            raise ValueError("Need an observed screen result for every press")
    if previous["acknowledged"] != len(previous["closed"]):
        raise ValueError("Incomplete record of previous Exit acknowledgements")

    def dismissals(trial):
        return f'{sum(trial["closed"])}/{len(trial["closed"])}'

    rows = [data["storage"][v] for v in ("original", "waiting")]
    for row in rows:
        if row["one_pair"] is not True or row["reads"] != 6 or row["seconds"] != 15:
            raise ValueError("Need one stable launcher/daemon pair in both 15-second samples")
        if not 0 <= row["distinct_sleeps"] <= row["with_sleep"] <= row["reads"]:
            raise ValueError("Inconsistent sleep counts")
        if not 0 <= row["exited_child_ticks"] <= row["total_ticks"] or row["total_ticks"] <= 0:
            raise ValueError("Inconsistent CPU counts")

    def pair(key):
        return " -> ".join(str(row[key]) for row in rows)

    return "\n".join([
        "One physical M60-D1 on 11.0.120.1-1, HDMI-5 at 1080p120 SDR",
        "Settings  | Shorten the visible slide without changing global animation.",
        f"  File installed, before restart   {steps} positions, {elapsed} ms of motion",
        f"  After restart                    {together}/3 openings changed in one camera frame at halfway",
        f"  Picture back                     {returns}/3 after {keys}",
        "  About 30 fps. These first recordings measured visible movement only.",
        "Exit      | A successful reply alone did not show whether Settings closed.",
        f"  Previous 9/0, acknowledged     {dismissals(previous)} presses closed Settings",
        f"  Corrected 4/3, paired PC CLI   {dismissals(corrected)} closed Settings in a separate check",
        "Storage   | Stop creating a new sleep process every five seconds.",
        f"  Distinct sleep processes         {pair('distinct_sleeps')} across matched 15-second samples",
        f"  Reads with a sleep process       {pair('with_sleep')} out of 6",
        f"  Exited child CPU ticks           {pair('exited_child_ticks')}",
        f"  Total CPU ticks, four cores      {pair('total_ticks')}",
        "  One stable daemon per sample. Longer-term CPU savings remain unmeasured.",
    ])


def request_times(data):
    """Review elapsed PC command times. Only the input groups reuse connections."""
    if (data["units"] != "ms" or data["input_columns"] != ["command", "connection", "current_input"]
            or data["status_columns"] != ["command", "connection", "inputs", "information", "current_app"]):
        raise ValueError("Unknown timing fields")
    requests, status = data["input"], data["status"]
    if len(requests) != 3 or any(len(group) != 4 for group in requests) or len(status) != 3:
        raise ValueError("Need three input groups and three separate status reads")
    for group in [*requests, *[[row] for row in status]]:
        for order, row in enumerate(group):
            if (len(row) != (5 if len(group) == 1 else 3)
                    or any(type(ms) not in (int, float) or not math.isfinite(ms) or ms < 0 for ms in row)
                    or min(row[2:]) <= 0 or (row[1] > 0) != (order == 0) or row[0] < sum(row[1:])):
                raise ValueError("Unexpected command timing or connection reuse")
    first = median(group[0][0] for group in requests)
    repeats = [row[0] for group in requests for row in group[1:]]
    total, info = (median(row[i] for row in status) for i in (0, 3))
    return ("Earlier CLI, excluding startup. "
            f"Input reads took {first:.1f} ms on a fresh connection and {median(repeats):.1f} ms on reuse "
            f"(medians, slowest repeat {max(repeats):.1f} ms).\n"
            f"Full status median {total:.1f} ms, TV information query median {info:.1f} ms. "
            "These are read requests only.")


def followup(data, folder):
    """Read the post-install hardware checks separately from the installation controls."""
    if tuple(data[k] for k in ("model", "firmware", "input", "signal", "settings", "storage_launcher", "timer")) != (
            "M60-D1", "11.0.120.1-1", "HDMI-5", "1080p120 SDR", "one step", "wait", "original"):
        raise ValueError("Unexpected hardware or installed reference")
    phases=data["dismissals"]
    if ([r["key"] for r in phases] != ["Exit","Back"]
            or any(r["row"] != "Audio" or r["picture_returned"] is not True or r["reader_delay_ms"] != 550
                   for r in phases) or data["equal_menu_holds"] is not False):
        raise ValueError("Expected the two visually checked dismissals with different menu holds")
    lines=["Follow-up on the same TV   Original timer, shorter Settings panel and waiting launcher",
           "                      Time   Background CPU   UI CPU   UI ticks"]
    for phase in ("Idle", "Exit", "Back", "Repeat"):
        path=folder/f"m60-tv-hdmi5-{phase.lower()}.csv"
        with path.open(encoding="ascii", newline="") as stream:
            total=windows.aggregate(windows.read_windows(stream))
        bg, _, ui, _ = total.rates()
        lines.append(f"{phase:18s}{total.centiseconds/100:7.2f}s{bg:15.3f}%{ui:8.3f}%{total.ui_ticks:10d}")
    service=data["services"]
    storage=data["storage"]
    for sample in (service,storage):
        if any(type(n) is not int or n<0 for k,n in sample.items()
               if k not in ("manager_server_parent","stable_identities","one_pair")):
            raise ValueError("Expected nonnegative counts")
    if (service["observations"]!=2 or service["requested_gap_s"]!=5 or service["stable_identities"] is not True
            or (service["managers"],service["servers"],service["manager_server_parent"])!=(1,2,"init")):
        raise ValueError("Check the manager and both servers")
    if (storage["one_pair"] is not True or storage["reads"]!=6
            or not 0<=storage["distinct_sleeps"]<=storage["with_sleep"]<=6
            or not 1500<=storage["centiseconds"]<=1800
            or not 3.5*storage["centiseconds"]<=storage["total_ticks"]<=4.5*storage["centiseconds"]
            or storage["launcher_ticks"]+storage["exited_child_ticks"]>storage["total_ticks"]):
        raise ValueError("Incomplete six-reading follow-up")
    exited=service["exited_startup_shells"]+service["exited_wrappers"]
    optional=sum(service[k] for k in ("diagnostics","provisioning_launcher","video_helper","serial_bridge"))
    lines.extend(["Both keys restored the picture from Audio. Menu holds differed.",
                  f"Stable manager and two servers, {exited} exited records. "
                  f"{optional} optional processes used {service['optional_cpu_ticks']} ticks in a short sample.",
                  f"One storage pair in six readings over {storage['centiseconds']/100:.2f}s. "
                  f"Distinct sleep processes {storage['distinct_sleeps']}."])
    checks = data["later_checks"]
    if (checks["system_mount"] != "read-only ext4"
            or checks["installed_files_matched"] != ["Settings", "storage launcher"]
            or checks["original_files_matched"] != ["SmartCast launcher", "sysapp", "libUtility"]
            or checks["camera_frames"] != 105 or checks["opening_time_ms"] is not None
            or not all(checks[key] is True for key in ("menu_acknowledged", "exit_acknowledged",
                       "desktop_after_exit", "rejected_for_motion", "temporary_app_removed"))):
        raise ValueError("Unexpected physical recheck")
    lines.append("Five files matched. The system mount was read-only. The moving-background attempt was excluded.")
    lines.append(request_times(data["controller"]))
    return "\n".join(lines)


def timed_opening(data):
    """Summarize the separate static-card observation with its own clock limits."""
    result = latency.estimate(data)
    previous, current = result.previous_ms, result.halfway_ms
    frame = max(result.crossings)
    gap_ms = (data["sensor_ns"][frame] - data["sensor_ns"][frame - 1]) / latency.MS
    thresholds = [max(latency.crossings(data["progress"], n)) for n in (.35, .50, .65)]
    return "\n".join((
        "One physical Settings opening on a static HDMI-5 picture, from PC Menu dispatch",
        f"  Frame {frame - 1:3d}   {math.floor(previous[0])} to {math.ceil(previous[1])} ms   Preceding exposure",
        f"  Frame {frame:3d}   {math.floor(current[0])} to {math.ceil(current[1])} ms   All five strips at least halfway",
        f"  Final crossing frames at 35%, 50% and 65%   {', '.join(map(str, thresholds))}",
        f"  Clock interval {result.uncertainty_ms:.1f} ms. Adjacent exposures {gap_ms:.1f} ms apart.",
        "  Includes PC and controller time. One sample cannot establish a speedup.",
    ))


def main():
    physical = json.loads(review.SAMPLE.with_name("m60-tv.json").read_text(encoding="utf-8"))
    print("Saved observations only. No TV, network connection or firmware needed.\n")
    print(hardware(physical))
    print()
    folder = review.SAMPLE.parent
    print(followup(json.loads((folder/"m60-tv-followup.json").read_text(encoding="utf-8")), folder))
    print()
    print(timed_opening(json.loads((folder/"m60-tv-menu.json").read_text(encoding="ascii"))))
    print()
    controller.main()
    print()
    print(menu_pair.report(json.loads(menu_pair.SAMPLE.read_bytes())))
    print()
    rows = list(review.read_rows(review.SAMPLE, review.SETTINGS))
    print(review.settings_report(rows, "video1 current"))
    print()
    print("The timing above is from the emulator. See docs/reproduce.md for the procedure.")


if __name__ == "__main__":
    try:
        main()
    except (KeyError, TypeError, ValueError, OSError) as exc:
        sys.exit(f"Cannot verify saved results. {exc}")
