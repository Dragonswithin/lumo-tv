#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Bound PC Menu dispatch to the first camera sample with all five strips halfway.

Only consumes relative time intervals and strip scores. No images, mobile SDK,
TV access or phone connection are needed to review a measurement.
"""
import argparse
from dataclasses import dataclass
import json
import math
from pathlib import Path

MS = 1_000_000
SECOND = 1_000 * MS
SPAN_LIMIT = 20 * SECOND
SLACK = 3 * MS
MAX_WIDTH = 120 * MS
N = 105
STRIPS = 5


def require(ok, message):
    if not ok:
        raise ValueError(message)


@dataclass(frozen=True)
class Estimate:
    previous_ms: tuple[float, float]
    halfway_ms: tuple[float, float]
    crossings: tuple[int, ...]
    uncertainty_ms: float
    largest_gap_ms: float

    def describe(self):
        def span(value):
            return f"{math.floor(value[0])} to {math.ceil(value[1])} ms"
        return "\n".join((
            "Menu request to camera sample with all five strips at halfway",
            f"  First matching sample       {span(self.halfway_ms)}",
            f"  Previous camera sample      {span(self.previous_ms)}",
            f"  Halfway frames, zero based  {' '.join(map(str, self.crossings))}",
            f"  Clock interval width        {self.uncertainty_ms:.1f} ms",
            f"  Largest sensor gap          {self.largest_gap_ms:.1f} ms",
            "Includes PC dispatch and controller time. Sensor timestamps do not measure key contact.",
        ))


def clock(probes, *, before):
    """Each phone reading happened inside a PC request and reply bracket.

    PC times are relative to the instant immediately before launching Menu.
    The phone origin is the first exposure. All fields are integer ns.
    Expand on both sides to allow up to 3 ms of drift over this short capture.
    """
    require(type(probes) is list and 3 <= len(probes) <= 24, "Need 3 to 24 clock samples per side")
    low, high, previous = -SPAN_LIMIT, SPAN_LIMIT, -SPAN_LIMIT
    for row in probes:
        require(type(row) is list and len(row) == 3 and all(type(x) is int for x in row),
                "Expected integer PC send, phone reading and PC receive times")
        start, phone, end = row
        require(previous <= start < end and -SPAN_LIMIT < start < end < SPAN_LIMIT
                and -SPAN_LIMIT < phone < SPAN_LIMIT, "Invalid or overlapping clock request")
        require((end < 0 and phone < 0) if before else (start > 0 and phone > 0),
                "Need clock readings on both sides of the capture")
        low = max(low, phone - end - SLACK)
        high = min(high, phone - start + SLACK)
        previous = end
    require(0 <= high - low <= MAX_WIDTH, "Clock readings disagree or leave too much uncertainty")
    return low, high


def crossings(scores, threshold):
    frames = []
    for column in zip(*scores, strict=True):
        hit = next((i for i in range(9, len(column) - 8)
                    if all(sample >= threshold for sample in column[i:i+4])), None)
        require(hit is not None, "Missing sustained panel transition")
        require(all(x >= threshold - 0.15 for x in column[hit + 4:]),
                "Panel transition did not remain visible")
        frames.append(hit)
    return tuple(frames)


def estimate(data):
    keys = {"clock", "before", "after", "sensor_ns", "progress"}
    require(type(data) is dict and data.keys() == keys and data["clock"] == "REALTIME",
            "Need a complete capture on the phone's elapsed real-time clock")
    earlier, later = data["before"], data["after"]
    lo1, hi1 = clock(earlier, before=True)
    lo2, hi2 = clock(later, before=False)
    low, high = max(lo1, lo2), min(hi1, hi2)
    require(low <= high and later[-1][2] - earlier[0][0] <= SPAN_LIMIT,
            "Clock discontinuity or long capture")
    times, scores = data["sensor_ns"], data["progress"]
    require(type(times) is list and len(times) == N and times[0] == 0 and all(type(t) is int for t in times),
            "Expected 105 relative sensor times beginning at zero")
    require(later[0][1] > times[-1], "Last clock reading overlaps the capture")
    gaps = [right - left for left, right in zip(times, times[1:])]
    require(min(gaps) >= 20 * MS and max(gaps) <= 48 * MS and 3 * SECOND <= times[-1] <= 4 * SECOND,
            "Missing or irregular camera samples")
    require(times[8] <= low and high <= times[-1] - SECOND, "Missing clean pre-press or post-press frames")
    require(type(scores) is list and len(scores) == N and all(
        type(row) is list and len(row) == STRIPS and all(
            type(x) in (int, float) and -2 <= x <= 3 and math.isfinite(x) for x in row)
        for row in scores), "Expected five finite strip scores for each exposure")
    require(all(abs(x) <= 0.20 for t, row in zip(times, scores) if t <= low for x in row)
            and all(abs(x-1) <= 0.20 for row in scores[-8:] for x in row),
            "Unstable background or final panel")
    frames = crossings(scores, 0.5)
    first = max(frames)
    require(times[min(frames)-1] >= high, "Transition may precede the request")
    require(max(crossings(scores, .65)) - max(crossings(scores, .35)) <= 2,
            "Halfway result sensitive to contrast")
    def interval(i):
        return (times[i] - high)/MS, (times[i] - low)/MS
    return Estimate(interval(first-1), interval(first), frames, (high-low)/MS, max(gaps)/MS)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path, help="Redacted relative times and scores as JSON")
    args = parser.parse_args()
    try:
        with args.capture.open("rb") as stream:
            raw = stream.read(65537)
        require(len(raw) < 65537, "Oversize capture")
        print(estimate(json.loads(raw)).describe())
    except (OSError, ValueError, OverflowError, RecursionError) as exc:
        parser.exit(1, f"Stopped. {exc}\n")


if __name__ == "__main__":
    main()
