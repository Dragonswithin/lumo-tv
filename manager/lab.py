#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise the actual manager on a local pipe. No device or network clients."""

import argparse
from contextlib import contextmanager
import csv
import json
from pathlib import Path
import select
import subprocess
import time


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def encode(data):
    return json.dumps(data, separators=(",", ":")).encode() + b"\n"


def batch(program, records, *flags):
    result = subprocess.run([*program, *flags], input=records, capture_output=True, timeout=10, check=True)
    require(not result.stderr, "unexpected diagnostic")
    return [json.loads(line) for line in result.stdout.splitlines()]


@contextmanager
def session(program, *flags):
    # Read one line at a time, without buffering across select calls.
    child = subprocess.Popen([*program, *flags], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
    try:
        yield child
        child.stdin.close()
        require(child.wait(timeout=5) == 0, "manager exit")
        require(not child.stdout.read(), "unexpected extra event at EOF")
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        child.stdin.close()
        child.stdout.close()


def receive(child, event):
    require(select.select([child.stdout], [], [], 3)[0], "missing " + event)
    reply = json.loads(child.stdout.readline(4096))
    require(reply["event"] == event, f"expected {event}, got {reply['event']}")
    return reply


def ask(child, event, **command):
    child.stdin.write(encode(command))
    return receive(child, event)


def demo(program, verbose):
    """Small simulated switch and launcher with independent readback."""
    with session(program, "--simulate", "--app", "music") as child:
        seq = 0

        def observe(source, event="observed", cause=None, **fields):
            nonlocal seq
            seq += 1
            return ask(child, event, op="observe", seq=seq, id=cause, view=dict(source=source, **fields))

        def say(line):
            if verbose:
                print(line)

        def start(number, target, back=False):
            request = dict(op="return") if back else dict(op="request", target=target)
            intent = ask(child, "simulate", id=number, **request)
            require(intent["id"] == number and intent["target"] == target, "unexpected simulation request")
            reply = ask(child, "accepted", op="ack", id=number, accepted=True)
            require(reply["state"]["pending"]["accepted"], "no pending action")
            return intent["target"]

        one, five = {"hdmi": 1}, {"hdmi": 5}
        observe(one, signal="present")
        say("Simulation starts on HDMI-1 with a signal.")
        selected = start(1, five)
        result = observe(selected, "confirmed", 1, signal="absent", app="music", ready=True)
        require(result["state"]["current"]["app"] is None, "resident app survived HDMI selection")
        say("HDMI-5 is selected. The cable has no signal. The old app is ignored.")
        observe(five, signal="present")
        desired = start(2, {"app": "music"})
        pending = observe("apps", cause=2, app=desired["app"], ready=False)
        require(pending["state"]["pending"]["id"] == 2, "premature launch confirmation")
        say("Music accepted the request. Waiting for its first ready page.")
        launched = observe("apps", "confirmed", 2, app=desired["app"], ready=True)
        require(launched["state"]["pending"] is None, "launch still pending")
        say("Music is ready.")
        selected = start(3, five, back=True)
        observe(selected, "confirmed", 3, signal="present")
        say("Return restores HDMI-5 with a signal.")
        start(4, {"app": "music"})
        observe(one, "overridden", signal="present")
        stale = observe("apps", "ignored", 4, app="music", ready=True)
        require(stale["state"]["current"]["source"] == one, "stock change lost")
        require(stale["reason"] == "unrelated_reply", "stale result accepted")
        say("The existing remote selected HDMI-1. A late Music reply leaves it there.")
        start(5, {"app": "music"})
        failed = observe("apps", "failed", 5, app="music", error="offline")
        require(failed["error"] == "offline" and not failed["state"]["current"]["ready"], "false success")
        say("An offline notice ends the next launch. Music never reports ready.")
        selected = start(6, one, back=True)
        observe(selected, "confirmed", 6, signal="present")
        say("An explicit Return goes back to HDMI-1.")


def replay_guest(program):
    """Replay the stock guest's recorded selections immediately, with no simulated clock."""
    tour = [5, 2, 3, 4, 1]
    routes = {
        "settled": (tour, ["title"] * 5),
        "first_match": (tour, ["banner", "title", "banner", "title", "banner"]),
        "active": ([5, 1], ["title", "chart"]),
    }
    signals = {"title": "absent", "banner": "unknown", "chart": "present"}
    cases = {}
    with Path(__file__).with_name("examples").joinpath("hdmi.csv").open(newline="") as data:
        records = csv.DictReader(data)
        require(records.fieldnames == ["run", "evidence", "requested_hdmi", "observed_hdmi",
                                        "signal", "request_wall_ms", "outcome_wall_ms"], "wrong replay columns")
        for row in records:
            require(None not in row and all(row.values()), "bad replay record")
            cases.setdefault(row["run"], []).append(row)
    require(cases.keys() == routes.keys(), "unexpected set of guest comparisons")
    for run, rows in cases.items():
        route, evidence = routes[run]
        require([int(r["requested_hdmi"]) for r in rows] == route, "unexpected input tour")
        require([r["evidence"] for r in rows] == evidence, "unexpected confirmation source")
        initial = "present" if run == "active" else "absent"
        last = 0
        with session(program, "--simulate") as child:
            ask(child, "observed", op="observe", seq=1, view={"source": {"hdmi": 1}, "signal": initial})
            for i, row in enumerate(rows, 1):
                start, finish = int(row["request_wall_ms"]), int(row["outcome_wall_ms"])
                signal = signals[row["evidence"]]
                require(last < start < finish <= start + 60_000 and row["signal"] == signal,
                        "inconsistent reference")
                last = finish
                target = {"hdmi": int(row["requested_hdmi"])}
                observed = {"source": {"hdmi": int(row["observed_hdmi"])}, "signal": signal}
                request = ask(child, "simulate", op="request", id=i, target=target)
                require(request["target"] == target, "unexpected target")
                ask(child, "accepted", op="ack", id=i, accepted=True)
                result = ask(child, "confirmed", op="observe", seq=i + 1, id=i, view=observed)
                current = result["state"]["current"]
                require(current["source"] == target and current["signal"] == signal,
                        "reported input does not match the screen")
        path = " → ".join(map(str, [1, *route]))
        interval = (last - int(rows[0]["request_wall_ms"])) / 1000
        print(f"Recorded guest {run.replace('_', ' ')} replay passed. HDMI {path}."
              f" Original emulator interval {interval:.3f} s.")


def replay_unavailable(program):
    """Reproduce the observed hidden User Manual outcome and one explicit Return."""
    one = {"hdmi": 1}
    manual = {"app": "user-manual"}
    with session(program, "--simulate", "--app", manual["app"]) as child:
        ask(child, "observed", op="observe", seq=1, view=dict(source=one, signal="absent"))
        intent = ask(child, "simulate", op="request", id=1, target=manual)
        require(intent["target"] == manual, "wrong manual")
        reply = ask(child, "accepted", op="ack", id=1, accepted=True)
        require(reply["state"]["pending"]["id"] == 1, "key acceptance counted as a launch")
        # The browser's ready event was followed by a hidden offline window.
        # The guest menu identified the apps input, with no usable page.
        page = dict(source="apps", **manual, error="unavailable")
        answer = ask(child, "failed", op="observe", seq=2, id=1, view=page)
        state = answer["state"]
        require(answer["error"] == "unavailable" and not state["current"]["ready"]
                and state["pending"] is None and state["last_hdmi"] == 1, "wrong hidden page result")
        # Closing the diagnostic menu supplies no new port observation.
        back = ask(child, "simulate", op="return", id=2)
        require(back["target"] == one, "lost HDMI history")
        ask(child, "accepted", op="ack", id=2, accepted=True)
        reply = ask(child, "confirmed", op="observe", seq=3, id=2, view={"source": one})
        current = reply["state"]["current"]
        require(current["source"] == one and current["signal"] == "unknown"
                and current["app"] is None, "banner indicated more than a port")
    print("Recorded guest manual replay passed. Unavailable, then explicit Return to HDMI-1.")


def replay_remote(program):
    """Hold the observed HDMI-5 banner until after a stock HDMI-1 selection."""
    one = {"source": {"hdmi": 1}, "signal": "absent"}
    five = {"source": {"hdmi": 5}, "signal": "unknown"}
    records = [
        dict(op="observe", seq=1, view=one),
        dict(op="request", id=1, target=five["source"]),
        dict(op="ack", id=1, accepted=True),
        dict(op="observe", seq=2, view=one),
        dict(op="observe", seq=3, id=1, view=five),
    ]
    rows = batch(program, b"".join(map(encode, records)), "--simulate")
    require([row["event"] for row in rows] ==
            ["observed", "simulate", "accepted", "overridden", "ignored"], "remote priority")
    state = rows[3]["state"]
    require(rows[1]["target"] == five["source"] and rows[3]["id"] == 1
            and state["pending"] is None and state["last_hdmi"] == 1
            and state["current"]["source"] == one["source"]
            and rows[4]["reason"] == "unrelated_reply" and rows[4]["state"] == state,
            "delayed result displaced the viewer")
    print("Recorded guest remote replay passed. HDMI-1 retained after a late HDMI-5 reply.")


def check_observer(program):
    sample = Path(__file__).with_name("examples").joinpath("status.jsonl").read_bytes()
    rows = batch(program, sample, "--from-status", "--app", "music")
    require([r["event"] for r in rows] == ["observed", "observed", "observed", "lost", "observed"],
            "status transitions")
    a, b, c, d, e = (r["state"] for r in rows)
    require(a["last_hdmi"] == 1 and b["last_hdmi"] == 5, "HDMI history")
    require(b["current"]["app"] is None and b["current"]["signal"] == "unknown", "stale status")
    require(c["current"]["app"] == "music" and not c["current"]["ready"], "false readiness")
    require(c["last_hdmi"] == 5 and d["current"] is d["last_hdmi"] is None, "loss retained a source")
    require(e["last_hdmi"] == 2, "source after loss")
    cases = [
        (["HDMI-3"], {"hdmi": 3}), (["cast"], "apps"), (["tuner"], "other"),
        ([], None), (["hdmi5", "cast"], None), (["hdmi6"], None), ([""], None),
    ]
    text = "\n".join(json.dumps(dict(selected_inputs=items, app_id="not-registered"), indent=2)
                     for items, _ in cases) + "\n"
    rows = batch(program, text.encode(), "--from-status")
    require(len(rows) == len(cases), "pretty status count")
    for row, (_, expected) in zip(rows, cases):
        current = row["state"]["current"]
        if expected is None:
            require(current is None and row["event"] == "lost", "ambiguous input")
        else:
            require(current["source"] == expected and current["app"] is None, "unknown app")
    require("not-registered" not in str(rows), "unexpected status data in output")
    for bad in [b'{}\n', b'{bad}\n', b'{"selected_inputs":', b"x" * 4097 + b"\n"]:
        row = batch(program, sample + bad, "--from-status")[-1]
        require(row["event"] == "lost" and row["state"]["current"] is None, "broken status kept old view")
    commands = [dict(op="observe", seq=1, view=dict(source={"hdmi": 2})),
                dict(op="request", id=1, target={"hdmi": 5}), dict(op="return", id=2)]
    rows = batch(program, b"".join(map(encode, commands)))
    require([r.get("reason") for r in rows] == [None, "observation_only", "observation_only"],
            "observer issued a request")


def check_listing(program):
    def listing(*entries, result="SUCCESS"):
        items = [dict(CNAME=label, SELECTED=flag, NAME="private label") for label, flag in entries]
        return encode(dict(STATUS=dict(RESULT=result), ITEMS=[dict(VALUE=items)]))

    samples = [
        listing(("hdmi1", True), ("hdmi5", False)),
        listing(("hdmi1", "FALSE"), ("hdmi5", "TRUE")),
        listing(("cast", True)),
        listing(("hdmi1", True), ("hdmi5", True)),
        listing(("hdmi1", True), result="ERROR"),
        listing(("hdmi1", "ambiguous")),
        listing(("hdmi1", False)),
        encode(dict(op="request", id=1, target={"hdmi": 3})),
    ]
    rows = batch(program, b"".join(samples), "--from-inputs")
    require([r["event"] for r in rows] == ["observed"] * 3 + ["lost"] * 5, "invalid list accepted")
    require([r["state"]["current"]["source"] for r in rows[:3]] ==
            [{"hdmi": 1}, {"hdmi": 5}, "apps"], "wrong selected input")
    require("private label" not in str(rows), "leaked custom input label")


def check_input(program):
    for flags in [
        ["--simulate", "--from-inputs"], ["--from-inputs", "--from-status"],
        ["--simulate", "--from-status"], ["--app", "two words"], ["--app", "x", "--app", "x"],
        ["--timeout-ms", "0"], ["--timeout-ms", "60001"], ["--unknown"],
        [arg for i in range(65) for arg in ("--app", str(i))],
    ]:
        r = subprocess.run([*program, *flags], input=b"", capture_output=True, timeout=5)
        require(r.returncode == 2 and not r.stdout, "invalid options accepted")
    base = encode(dict(op="observe", seq=1, view=dict(source={"hdmi": 2})))
    request = encode(dict(op="request", id=1, target={"hdmi": 5}))
    boundary = b" " * (4097 - len(request)) + request
    invalid = [
        b"\n", b"{}\n", b'{"op":"lost","extra":"do-not-copy"}\n', b"\xff\n",
        b'{"op":"status","op":"lost"}\n', b" " + boundary, b"x" * 8192 + request,
    ]
    rows = batch(program, base + b"".join(invalid) + boundary + request, "--simulate")
    require([r["event"] for r in rows] == ["observed"] + ["ignored"] * len(invalid) +
            ["simulate", "ignored", "lost"], "record limit or EOF")
    require("do-not-copy" not in str(rows), "bad data echoed")
    require(all(r["reason"] == "invalid_record" for r in rows[1:-3]), "accepted invalid line")
    require(rows[-2]["reason"] == "repeated_request", "replayed request")
    rows = batch(program, base + request.rstrip(), "--simulate")
    require([r["event"] for r in rows] == ["observed", "ignored"], "unterminated command")


def check_deadline(program):
    with session(program, "--simulate", "--app", "music", "--timeout-ms", "250") as child:
        ask(child, "observed", op="observe", seq=1, view={"source": {"hdmi": 1}})
        started = time.monotonic()
        ask(child, "simulate", op="request", id=1, target={"hdmi": 2})
        child.stdin.write(b'{"op":"ack","id":1,')
        result = receive(child, "timed_out")
        elapsed = time.monotonic() - started
        require(result["state"]["current"] is result["state"]["pending"] is None, "timeout cleanup")
        require(.24 <= elapsed < 2.5, "deadline outside tolerance")
        child.stdin.write(b'"accepted":true}\n')
        require(receive(child, "ignored")["reason"] == "unrelated_reply", "late completion")
        require(ask(child, "ignored", op="return", id=2)["reason"] == "no_observation", "blind retry")
        ask(child, "observed", op="observe", seq=2, view={"source": {"hdmi": 1}})
        ask(child, "simulate", op="request", id=3, target={"hdmi": 2})
        ask(child, "rejected", op="ack", id=3, accepted=False)
        ask(child, "simulate", op="request", id=4, target={"app": "music"})
        ask(child, "accepted", op="ack", id=4, accepted=True)
        receive(child, "timed_out")
        notice = dict(source="apps", app="music", error="offline")
        ask(child, "ignored", op="observe", id=4, seq=3, view=notice)
        blocked = ask(child, "ignored", op="return", id=5)
        require(blocked["reason"] == "no_observation", "returned on a stale page")
        ask(child, "observed", op="observe", seq=4, view=notice)
        back = ask(child, "simulate", op="return", id=6)
        require(back["target"] == {"hdmi": 1}, "wrong input after timeout")
        ask(child, "accepted", op="ack", id=6, accepted=True)
        ask(child, "confirmed", op="observe", id=6, seq=5, view={"source": {"hdmi": 1}})
        ask(child, "lost", op="lost")


def check_restart(program):
    """A new process never resumes the interrupted request or its return history."""
    scenario = [
        dict(op="observe", seq=1, view={"source": {"hdmi": 5}}),
        dict(op="request", id=1, target={"app": "music"}),
        dict(op="ack", id=1, accepted=True),
    ]
    flags = ("--simulate", "--app", "music")
    first = batch(program, b"".join(map(encode, scenario)), *flags)
    require([r["event"] for r in first] == ["observed", "simulate", "accepted", "lost"],
            "lost input stream did not cancel an accepted request")
    with session(program, *flags) as child:
        state = ask(child, "status", op="status")["state"]
        require(state["seq"] == 0 and state["pending"] is state["last_hdmi"] is state["current"] is None,
                "process inherited prior state")
        late = dict(source="apps", app="music", ready=True)
        reply = ask(child, "ignored", op="observe", seq=2, id=1, view=late)
        require(reply["reason"] == "unrelated_reply" and reply["state"] == state, "old launch resumed")
        require(ask(child, "ignored", op="return", id=2)["reason"] == "no_observation", "blind return")
        ask(child, "observed", op="observe", seq=1, view=late)
        require(ask(child, "ignored", op="return", id=3)["reason"] == "no_previous_input",
                "return history persisted across restart")


def proc_sample(pid):
    root = Path("/proc") / str(pid)
    stat = (root / "stat").read_text().rsplit(")", 1)[1].split()
    status = dict(line.split(":", 1) for line in (root / "status").read_text().splitlines())
    return stat[0], int(stat[11]) + int(stat[12]), int(status["voluntary_ctxt_switches"])


def check_idle(program, native):
    with session(program) as child:
        for i in range(1, 1001):
            n = 1 + i % 5
            state = ask(child, "observed", op="observe", seq=i, view={"source": {"hdmi": n}})["state"]
            require(state["last_hdmi"] == n and state["pending"] is None, "stream drift")
        time.sleep(.05)
        if native:
            before = proc_sample(child.pid)
        require(not select.select([child.stdout], [], [], 1)[0], "unsolicited idle output")
        if native:
            after = proc_sample(child.pid)
            ticks, switches = after[1] - before[1], after[2] - before[2]
            print(f"Native idle sample over 1 s, {ticks} CPU ticks and {switches} voluntary switches.")
            require(before[0] == after[0] == "S" and ticks <= 1 and switches < 5, "unexpected idle work")
        require(ask(child, "status", op="status")["state"] == state, "idle state changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("demo", "native", "arm"))
    parser.add_argument("program", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if not args.program:
        parser.error("expected a local manager command")
    demo(args.program, args.mode == "demo")
    replay_guest(args.program)
    replay_unavailable(args.program)
    replay_remote(args.program)
    if args.mode != "demo":
        check_observer(args.program)
        check_listing(args.program)
        check_input(args.program)
        check_deadline(args.program)
        check_restart(args.program)
        check_idle(args.program, args.mode == "native")
        print("PASS", args.mode, "switch, launch, return, override, saved status, framing, timeout and idle")


if __name__ == "__main__":
    main()
