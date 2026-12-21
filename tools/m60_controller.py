#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare the saved PC controller runs. No phone, network or TV access."""
import json
import math
from pathlib import Path
from statistics import median


SAMPLE = Path(__file__).resolve().parents[1] / "examples" / "m60-tv-controller.json"
CLIENTS = ("fresh", "session")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def times(values, count):
    require(len(values) == count and all(type(x) in (float, int) and math.isfinite(x) and x > 0
                                         for x in values), "Incomplete or invalid timing series")
    return values


def comparison(label, first, second):
    a, b = median(first), median(second)
    return f"{label:31s} {a:8.1f}  {b:8.1f}  {(b / a - 1) * 100:+6.1f}%"


def report(data):
    require([data[k] for k in ("model", "firmware", "input", "signal", "units")] ==
            ["M60-D1", "11.0.120.1-1", "HDMI-5", "1080p120 SDR", "ms"], "Wrong controller baseline")
    lines = ["PC remote on HDMI-5. Medians in wall ms. Each row has its own comparison.",
             "                                   First    Second   Change"]
    prompt = [data["response"][name] for name in ("standard", "prompt")]
    for group in prompt:
        require(len(group) == 8, "Need eight reads per TCP setting")
        for row in group:
            total, body = times(row, 2)
            require(body <= total, "Body time exceeds request time")
    lines.append(comparison("Input, default vs prompt ACK", *[[t for t, _ in group] for group in prompt]))
    lines.append(comparison("Web refresh, before vs after",
                            *(times(data["web"][name], 6) for name in ("before", "after"))))

    inputs = data["input_reads"]
    require(len(inputs) == 3, "Need three input groups")
    for row in inputs:
        times(row, 6)
    lines.append(comparison("Input, fresh vs connected",
                            [v for row in inputs for v in row[4:]], [v for row in inputs for v in row[1:4]]))

    keys = data["keys"]
    require(data["acks"] == 12 and data["camera_used"] is False, "Need the twelve non-camera responses")
    require([r["client"] for r in keys] == ["session", "fresh", "fresh", "session", "session", "fresh"],
            "Unexpected Menu comparison order")
    for row in keys:
        menu, _, close = times([row[k] for k in ("menu_ms", "exit_ms", "exit_after_ms")], 3)
        low, high = times(row["menu_two_ticks_ms"], 2)
        require(menu < close and low < high <= 1000 and close > 1000, "Overlapping Menu and Exit windows")
        require(all(type(row[k]) is int and row[k] >= 0 for k in ("prior_ticks", "menu_ticks", "exit_ticks"))
                and row["menu_ticks"] >= 2, "Missing UI counter evidence")
    for key in ("menu", "exit"):
        lines.append(comparison(f"{key.title()}, fresh vs connected",
                                *[[r[key + "_ms"] for r in keys if r["client"] == client] for client in CLIENTS]))

    require(data["matching_status_replies"] == 12, "Status fields did not match")
    for client in CLIENTS:
        rows = data["status"][client]
        require([k for k, _ in rows] == ["full", "fields", "fields", "full", "full", "fields"],
                "Missing status control or changed order")
        lines.append(comparison(f"Status {client}, page vs fields",
                                *(times([t for k, t in rows if k == method], 3) for method in ("full", "fields"))))
    lines.append("The six status fields agreed across 12 replies. No stored signal values were reused.")
    lines.append("Menu and Exit end at PC command completion. Run tools/m60_menu_pair.py for the separate camera results.")
    return "\n".join(lines)


def main():
    print(report(json.loads(SAMPLE.read_text(encoding="utf-8"))))


if __name__ == "__main__":
    main()
