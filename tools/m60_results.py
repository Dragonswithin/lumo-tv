#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Recompute the published comparisons from the included redacted measurements."""
import json
import sys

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
        "  About 30 fps. Total time from Menu to Settings was not measured on the TV.",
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


def main():
    physical = json.loads(review.SAMPLE.with_name("m60-tv.json").read_text(encoding="utf-8"))
    print("Saved observations only. No TV, network connection or firmware needed.\n")
    print(hardware(physical))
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
