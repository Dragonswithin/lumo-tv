# SPDX-License-Identifier: GPL-2.0-or-later
"""Check Cast evidence for a receiver change. This never contacts a TV or a phone."""

import os
from pathlib import Path
import sys
import tomllib

RECEIVER = ("built_in", "same_network", "independent_of_lumo_remote_and_jellyfin")
SENDER = (
    "unmodified", "standard_cast_menu", "discover_from_home", "discover_from_hdmi",
    "play", "pause", "seek", "resume", "volume", "reconnect", "stop",
    "previous_screen_restored", "no_residual_audio_or_video",
)


def present(value):
    return isinstance(value, str) and bool(value.strip())


def blockers(report, candidate):
    if not present(candidate) or report.get("build_id") != candidate:
        yield "Supply the matching receiver build ID."
    if report.get("model") != "M60-D1" or report.get("environment") != "physical":
        yield "A physical M60-D1 result is required."
    if not present(report.get("supported_receiver")):
        yield "Describe the built-in SmartCast receiver."
    for key in RECEIVER:
        if report.get(key) is not True:
            yield f"Receiver check missing or failed ({key})."

    senders = report.get("sender")
    if not isinstance(senders, list) or any(not isinstance(s, dict) for s in senders):
        yield "Missing sender results."
        return
    apps = set()
    for number, sender in enumerate(senders, 1):
        if not all(present(sender.get(key)) for key in ("app", "version", "format", "evidence")):
            yield f"Sender {number} needs an app, version, playback format and evidence."
        else:
            apps.add(" ".join(sender["app"].casefold().split()))
        if sender.get("result") != "pass":
            yield f"Sender {number} has no passing result."
        missing = [k for k in SENDER if sender.get(k) is not True]
        if missing:
            yield f"Sender {number} has missing or failed checks ({', '.join(missing)})."
    if len(apps) < 2:
        yield "Two distinct unmodified phone apps must pass."


def main():
    path = os.environ.get("LUMO_CAST_REPORT")
    if not path:
        sys.exit("Cast evidence missing. See docs/playback.md and tools/cast-report.toml.")
    try:
        source = Path(path)
        if not source.is_file():
            sys.exit("The Cast report must be a regular file.")
        with source.open("rb") as stream:
            report = tomllib.load(stream)
    except (OSError, ValueError):
        sys.exit("Cannot read a valid TOML Cast report.")
    reasons = list(blockers(report, os.environ.get("LUMO_BUILD_ID")))
    if reasons:
        sys.exit("Incomplete Google Cast evidence.\n" + "\n".join(reasons))
    print("Cast report complete for this candidate. Human review of the evidence is still required.")


if __name__ == "__main__":
    main()
