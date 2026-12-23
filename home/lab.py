# SPDX-License-Identifier: GPL-2.0-or-later
"""Virtual Lumo Remote and a disconnected display. Never opens a TV connection."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

CODES = {"home": (4, 15), "up": (3, 8), "down": (3, 0), "left": (3, 1),
         "right": (3, 7), "ok": (3, 2), "back": (4, 0), "exit": (4, 3)}
WIDTH, HEIGHT = 1920, 1080
SIZE = WIDTH * HEIGHT * 4


def press(name):
    group, code = CODES[name]
    return {"op": "remote", "method": "PUT", "path": "/key_command/",
            "body": {"KEYLIST": [{"CODESET": group, "CODE": code, "ACTION": "KEYPRESS"}]}}


def require(ok, message):
    if not ok:
        raise ValueError(message)


class Lab:
    """Default to video on HDMI-5. Tests can also supply an explicit signal reading."""
    def __init__(self, command):
        self.command = command
        self.seq = 0
        self.frames = []
        self.history = []
        self.screen = None
        self.surface = None

    def __enter__(self):
        self.child = subprocess.Popen([*self.command, "--frames"], stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE)
        return self

    def __exit__(self, kind, *_):
        self.child.stdin.close()
        self.child.stdout.close()
        try:
            code = self.child.wait(timeout=3)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
            raise
        if kind is None:
            require(code == 0, "Home exited unexpectedly")

    def read_frame(self, size):
        return self.child.stdout.read(size)

    def send(self, msg):
        self.child.stdin.write(json.dumps(msg, separators=(",", ":")).encode() + b"\n")
        self.child.stdin.flush()
        response = json.loads(self.child.stdout.readline(2048))
        self.screen = response["screen"]
        size = response["bytes"]
        require(size in (0, SIZE), "Invalid display size")
        if size:
            require("current_app" not in response, "Reported an app before presenting it")
            surface = self.read_frame(size)
            require(len(surface) == size and not self.screen["ready"], "Bad display transfer")
            self.surface = surface
            self.frames.append(hashlib.sha256(surface).hexdigest())
            # The virtual display owns all the pixels before it confirms this revision.
            ready = self.send({"op": "presented", "revision": self.screen["revision"]})
            require(ready["event"] == "ready" and self.screen["ready"], "Stale frame")
        elif self.screen["page"] == "closed":
            self.surface = None
        return response

    def observe(self, port, request=None, *, signal=None):
        self.seq += 1
        return self.send({"op": "observe", "seq": self.seq, "id": request,
                          "view": {"source": {"hdmi": port}, "available": [True] * 5,
                                   "signal": signal or ("present" if port == 5 else "absent")}})

    def key(self, name):
        reply = self.send(press(name))
        if reply["event"] == "switch":
            request, port = reply["id"], reply["port"]
            self.history.append(port)
            ack = self.send({"op": "ack", "id": request, "accepted": True})
            require(ack["event"] == "waiting", "Selection confirmed without a fresh view")
            result = self.observe(port, request)
            require(result["event"] == "confirmed", "Simulated input did not settle")
        return self.screen["page"]


def walkthrough(command):
    with Lab(command) as demo:
        demo.observe(5)
        for key, expected in [("home", "home"), ("down", "home"), ("ok", "guide"),
                              ("back", "home"), ("left", "home"), ("ok", "signal"),
                              ("exit", "closed"), ("home", "home"), ("left", "home"),
                              ("ok", "closed"), ("home", "home"), ("right", "home"),
                              ("ok", "closed")]:
            require(demo.key(key) == expected, f"Unexpected page after {key}")
        require(demo.history == [4, 5] and demo.surface is None, "Unexpected input history")
        require(demo.screen["input"]["source"] == {"hdmi": 5}, "Missing return to HDMI-5")
        require(len(demo.frames) == 12 and len(set(demo.frames)) >= 8, "Missing app frames")
        print("Lumo Remote opened Home, Remote guide and Signal info. Exit closed the surface.")
        print("Virtual HDMI-5 with video -> empty HDMI-4 -> HDMI-5 with video.")
        return demo.frames


def all_inputs(command):
    # Match the empty-input guest walk. Separate the key, dispatch
    # response, new selection and settled signal observation.
    with Lab(command) as lab:
        active = 1
        lab.observe(active, signal="absent")
        for serial, target in enumerate((2, 3, 4, 5, 1), 1):
            require(lab.key("home") == "home" and lab.screen["focus"] == {"hdmi": active},
                    "Home did not reopen on the latest input")
            for direction in (["left"] * 4 if target == 1 else ["right"]):
                require(lab.key(direction) == "home", "Direction left the input row")
            require(lab.screen["focus"] == {"hdmi": target}, "Wrong input highlighted")
            intent = lab.send(press("ok"))
            require(intent["event"] == "switch" and intent["port"] == target and intent["id"] == serial,
                    "Unexpected input request")
            ack = lab.send({"op": "ack", "id": serial, "accepted": True})
            require(ack["event"] == "waiting" and lab.screen["input"]["source"] == {"hdmi": active},
                    "Selected an input before a fresh reading")
            require(lab.observe(target, serial, signal="unknown")["event"] == "confirmed"
                    and lab.screen["page"] == "closed", "Unconfirmed input")
            require(lab.observe(target, signal="absent")["event"] == "snapshot"
                    and lab.screen["input"]["source"] == {"hdmi": target}, "Wrong settled input")
            active = target
        require(len(lab.frames) == len(set(lab.frames)) == 18, "Expected 18 distinct input frames")
        print("Five empty HDMI inputs selected once each. Home returned to HDMI-1.")
        return lab.frames


def signal_frames(command):
    with Lab(command) as lab:
        def observe(signal, video=None):
            lab.seq += 1
            view = {"source": {"hdmi": 1}, "available": [True] * 5, "signal": signal}
            if video is not None:
                view["video"] = video
            return lab.send({"op": "observe", "seq": lab.seq, "view": view})

        first = {"port": 1, "resolution": "1080p", "hz": "120", "range": "SDR"}
        observe("present", first)
        for key, page in (("home", "home"), ("down", "home"), ("ok", "signal")):
            require(lab.key(key) == page, "Signal info navigation failed")
        require(lab.screen["input"]["video"] == first, "Lost HDMI timing")
        before = lab.screen["revision"]
        other = {"port": 1, "resolution": "3840x2160", "hz": "59.940", "range": "HDR 10"}
        require(observe("present", other)["event"] == "paint", "New HDMI mode was not drawn")
        require(lab.screen["input"]["video"] == {
            "port": 1, "resolution": "4K UHD", "hz": "59.94", "range": "HDR10"
        }, "HDMI mode was misreported")
        require(lab.send({"op": "presented", "revision": before})["event"] == "ignored",
                "Old receipt was accepted")
        require(observe("present", other)["event"] == "snapshot", "Repeated information repainted")
        observe("present")
        require("video" not in lab.screen["input"], "Held HDMI mode without fresh timing")
        observe("absent", other)
        require("video" not in lab.screen["input"], "Timing survived loss of signal")
        lab.send({"op": "lost"})
        require(lab.screen["input"] is None and lab.screen["page"] == "signal",
                "Signal info did not clear disconnected data")
        require(len(set(lab.frames[2:])) == 5, "Signal changes did not reach the display")
        require(lab.key("back") == "home" and lab.key("exit") == "closed",
                "Could not leave Signal info")
        require(len(lab.frames) == 8 and not lab.history, "Unexpected frame or input switch")
        print("Signal info updated, dropped stale timings and closed without changing input.")
        return lab.frames


def launches(command):
    with Lab(command) as lab:
        lab.observe(5)
        guide = {"op": "launch", "app": {"page": "guide", "namespace": 5, "id": "demo"}}
        require(lab.send(guide)["event"] == "ignored", "Accepted local launch on HDMI")
        lab.seq += 1
        lab.send({"op": "observe", "seq": lab.seq,
                  "view": {"source": "apps", "available": [True] * 5}})
        require(lab.send(guide)["event"] == "paint", "Local page refused")
        first = lab.screen["revision"]
        require(lab.screen["page"] == "guide", "Wrong local page")
        expected = {"NAME_SPACE": 5, "APP_ID": "demo", "MESSAGE": None}
        require(lab.send({"op": "status"}).get("current_app") == expected, "Guide identity missing")
        shown = lab.send({"op": "foreground", "request": 73})
        require(shown["event"] == "foreground" and shown["request"] == 73
                and shown.get("current_app") == expected and shown["bytes"] == 0
                and shown["screen"]["revision"] == first, "Wrong foreground reply")
        require(lab.key("back") == "home", "Back did not restore Home")
        cleared = lab.send({"op": "foreground", "request": 74})
        require(cleared["event"] == "foreground" and cleared["request"] == 74
                and "current_app" not in cleared, "Stale identity after Back")
        signal = {"op": "launch", "app": {"page": "signal", "namespace": 5, "id": "signal"}}
        require(lab.send(signal)["event"] == "paint", "Signal page refused")
        stale = lab.send({"op": "ended", "revision": first})
        require(stale["event"] == "ignored" and stale.get("current_app") == dict(expected, APP_ID="signal"),
                "Stale exit affected the new page")
        require(lab.screen["page"] == "signal", "Missed Signal info page")
        current = lab.screen["revision"]
        closed = lab.send({"op": "ended", "revision": current})
        require(closed["event"] == "closed" and "current_app" not in closed, "Lost page stayed visible")
        lab.send(guide)
        hdmi = lab.observe(5)
        require(hdmi["event"] == "closed" and "current_app" not in hdmi and lab.surface is None,
                "Stale app on return to HDMI")
        require(len(lab.frames) == 4 and lab.frames[0] == lab.frames[-1] and len(set(lab.frames)) == 3,
                "Wrong local launch frames")
        print("Four launch frames. Confirmed only after display, cleared on Back, exit or HDMI.")
        return lab.frames


def interrupted_switches(command):
    frames = []
    for cause, selected in (("lost", 2), ("overridden", 3)):
        with Lab(command) as lab:
            lab.observe(1)
            for key in ("home", "right"):
                require(lab.key(key) == "home", "HDMI-2 unreachable")
            switch = lab.send(press("ok"))
            require(switch["event"] == "switch" and switch["port"] == 2, "Wrong request")
            request_id = switch["id"]
            if cause == "lost":
                require(lab.send({"op": "lost"})["event"] == "lost", "Lost feed ignored")
                require(lab.screen["pending"] is None and lab.screen["input"] is None,
                        "Input survived a lost feed")
                require(lab.key("exit") == "closed", "Lost feed trapped the user")
                # The platform may already have acted. Only a fresh read can tell.
                require(lab.observe(selected)["event"] == "snapshot", "Unconfirmed after reconnect")
            else:
                require(lab.observe(selected)["event"] == "overridden", "Missed external change")
            after = lab.screen
            require(after["page"] == "closed" and after["pending"] is None,
                    "Pending overlay after interruption")
            late = lab.send({"op": "ack", "id": request_id, "accepted": True})
            require(late["event"] == "ignored" and lab.observe(2, request_id)["event"] == "ignored"
                    and lab.screen == after, "Late switch reply changed the input")
            require(lab.key("home") == "home" and lab.screen["focus"] == {"hdmi": selected},
                    "Reopened on an unconfirmed input")
            require(lab.key("back") == "closed" and not lab.history, "Unexpected retry")
            frames.extend(lab.frames)
    require(len(frames) == 9, "Missing interrupted switch frames")
    print("Disconnected and overridden HDMI requests ignored late replies and reopened on fresh inputs.")
    return frames


def extras(command):
    # The lab plays the adapter: it reports what is installed and decides
    # when a removal has happened.
    def row(name, on, works):
        return {"name": name, "does": f"{name} does something.", "without": f"{name} stops.",
                "on": on, "works": works}

    rows = [row("First", True, True), row("Second", False, True), row("Third", True, False)]
    with Lab(command) as lab:
        def report(number, rows):
            return lab.send({"op": "extras", "report": number, "rows": rows})["event"]

        lab.observe(5)
        require(report(1, rows) == "snapshot" and not lab.frames, "Drew extras on a closed screen")
        for key, page, step in (("home", "home", "list"), ("down", "home", "list"), ("ok", "extras", "list"),
                                ("down", "extras", "list"), ("down", "extras", "list"), ("ok", "extras", "extra"),
                                ("down", "extras", "extra"), ("ok", "extras", "remove"),
                                ("down", "extras", "remove")):
            require(lab.key(key) == page and lab.screen["extras"]["step"] == step, f"Unexpected step after {key}")
        wish = lab.send(press("ok"))
        require((wish["event"], wish["report"], wish["row"], wish["change"]) == ("change", 1, 2, "remove"),
                "Wrong request")
        require(lab.screen["notice"] == "changing", "Claimed a result without a report")
        require(report(2, rows[:2]) == "paint" and lab.screen["notice"] == "removed", "Missed the removal")
        require(lab.key("back") == "home" and report(3, []) == "paint" and "extras" not in lab.screen,
                "The tile outlived the last extra")
        require(lab.key("exit") == "closed" and not lab.history, "Unexpected input switch")
        # Home looks the same before and after the visit.
        require(len(lab.frames) == 13 and lab.frames[1] == lab.frames[11] and len(set(lab.frames)) == 12,
                "Wrong frames for extras")
        print("Extras listed, one removed after a question. Home had no tile without them.")
        return lab.frames


def idle(command):
    with Lab(command) as lab:
        lab.observe(5)
        lab.key("home")
        # No background scheduling work is needed after the first screen.
        def sample():
            status = Path(f"/proc/{lab.child.pid}/stat").read_text().rsplit(")", 1)[1].split()
            return status[0], int(status[11]) + int(status[12])
        import select
        # On a busy computer the program can still be on its way to sleep.
        until = time.monotonic() + 5
        while sample()[0] != "S" and time.monotonic() < until:
            time.sleep(.01)
        before, ticks = sample()
        require(not select.select([lab.child.stdout], [], [], .45)[0], "Unsolicited frame")
        after, end = sample()
        require(before == after == "S" and ticks == end, "Home did not sleep between keys")
        require(lab.send({"op": "status"})["event"] == "snapshot", "Unexpected idle status")
        print("Home waited for a key with zero CPU ticks in a 450 ms host sample.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("check", "arm"))
    parser.add_argument("binary")
    parser.add_argument("runner", nargs="*")
    args = parser.parse_args()

    def exercise(command):
        return (walkthrough(command) + all_inputs(command) + launches(command) + signal_frames(command)
                + interrupted_switches(command) + extras(command))

    frames = exercise([args.binary])
    if args.mode == "arm":
        runner, path = args.runner
        command = [runner, "-cpu", "cortex-a9", path]
        arm = exercise(command)
        require(frames == arm, "Reference and ARM output differ")
        print(f"All {len(frames)} complete reference and ARM frames match.")
    if args.mode == "check":
        idle([args.binary])
    return 0


if __name__ == "__main__":
    sys.exit(main())
