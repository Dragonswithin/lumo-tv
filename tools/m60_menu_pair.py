#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Recheck two Menu captures made with the same TV, framing and installed panel."""
import argparse
from dataclasses import dataclass
import json
import math
from pathlib import Path

from m60_latency import N, Estimate, crossings, estimate, require


SAMPLE = Path(__file__).resolve().parents[1] / "examples" / "m60-tv-menu-pair.json"
BASELINE = {"model": "M60-D1", "firmware": "11.0.120.1-1", "input": "HDMI-5",
            "signal": "1080p120 SDR", "settings": "one step"}


@dataclass(frozen=True)
class Pair:
    fresh: Estimate
    connected: Estimate

    @property
    def sample_difference(self):
        # The two dispatch clocks have independent bounds. Subtract opposite ends.
        a, b = self.fresh.halfway_ms, self.connected.halfway_ms
        return a[0] - b[1], a[1] - b[0]

    @property
    def transition_difference(self):
        # The physical crossing can be anywhere since the preceding exposure.
        a, b = self.fresh, self.connected
        return a.previous_ms[0] - b.halfway_ms[1], a.halfway_ms[1] - b.previous_ms[0]


def compare(data):
    require(isinstance(data, dict) and data.keys() == BASELINE.keys() | {"runs"}
            and all(data[k] == v for k, v in BASELINE.items()), "Unexpected TV or signal")
    runs = data["runs"]
    require(type(runs) is list and len(runs) == 2, "Need two openings")
    observations = {}
    for run in runs:
        require(isinstance(run, dict) and run.keys() == {
            "client", "crop_xy", "preflight_frames", "menu_ack", "exit_ack",
            "open_delta", "return_delta", "capture"}, "Unexpected camera record")
        client = run["client"]
        require(client in ("fresh", "connected") and client not in observations, "Need one of each client")
        crop = run["crop_xy"]
        require(type(crop) is list and len(crop) == 2 and all(type(i) is int for i in crop)
                and 0 <= crop[0] <= 315 and 0 <= crop[1] <= 305 and crop == runs[0]["crop_xy"],
                "Expected the same 55-pixel square on both panels")
        require(type(run["preflight_frames"]) is int and run["preflight_frames"] == N
                and run["menu_ack"] is True and run["exit_ack"] is True,
                "Missing preflight or key acknowledgement")
        opened, closed = run["open_delta"], run["return_delta"]
        require(all(type(d) in (int, float) and 0 <= d <= 255 for d in (opened, closed))
                and opened >= 10 and closed < min(10, opened * .45), "Card return unconfirmed")
        observations[client] = estimate(run["capture"])
    require(runs[0]["capture"]["sensor_ns"] != runs[1]["capture"]["sensor_ns"],
            "Expected two independent camera streams")
    return Pair(**observations)


def span(bounds):
    return f"{math.floor(bounds[0])} to {math.ceil(bounds[1])} ms"


def report(data):
    pair = compare(data)
    lines = ["Camera comparison on one M60-D1 at 1080p120 SDR. One opening per client.",
             "Client       Frames at 35 / 50 / 65%     First exposure past halfway"]
    for run in data["runs"]:
        client = run["client"]
        frames = [max(crossings(run["capture"]["progress"], t)) for t in (.35, .50, .65)]
        interval = getattr(pair, client).halfway_ms
        lines.append(f"{client:12s} {frames[0]:5d} / {frames[1]:2d} / {frames[2]:2d}               {span(interval)}")
    lines.extend([
        f"Fresh minus connected, matching samples    {span(pair.sample_difference)}",
        f"Allowing for the preceding frame as well   {span(pair.transition_difference)}",
        "Ranges include clock alignment. Both Exit checks restored the test card.",
        "Both runs used the same Settings file. This compares how Menu was sent.",
    ])
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sample", type=Path, nargs="?", default=SAMPLE)
    args = parser.parse_args()
    try:
        with args.sample.open("rb") as stream:
            raw = stream.read(131073)
        require(len(raw) <= 131072, "Oversize pair")
        print(report(json.loads(raw)))
    except (OSError, KeyError, ValueError, TypeError, OverflowError, RecursionError) as error:
        parser.exit(1, f"Cannot verify pair. {error}\n")


if __name__ == "__main__":
    main()
