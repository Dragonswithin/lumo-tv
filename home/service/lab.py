#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Lumo's manager with its two helpers on a TV that exists only in this file.

tools/home.sh starts this file in new user, mount, process and network
namespaces, where "root" is an unprivileged host user. A small root directory
has the places that the manager uses on the TV. The manager is the build for
the TV's processor, run by QEMU. lumo-bridge and lumo-window are built from the
same source as for the TV, but for this PC, with the compiler's checks for
memory errors and with the libraries of parts/lab.c instead of the TV's.

`Television` is the TV's interface program: it keeps values, takes changes, asks
for signs of life and tells its manager about keys. `Properties` is what the TV's
first program keeps for all others. `Web` stands for the TV's web server, which
speaks FastCGI. `Lab` starts the manager like that server does and can restart
the TV.

The tests of the parts are in tests/. This file asks whether the three programs
work together, what happens if one of them fails, and what is left behind.

usage: lab.py EMULATOR PROGRAMS
PROGRAMS holds lumo-manager (ARM), lumo-bridge, lumo-window and the folder lib.
"""
import ctypes
import json
import os
import shutil
import signal
import socket
import stat
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path

WIDTH, HEIGHT, PITCH = 1920, 1080, 8192
KEYS, CURRENT = "/key_command/", "/app/current"
POWER = "state/device/power_mode"
VOLUME = "/menu_native/dynamic/tv_settings/audio/volume"
HOME, RIGHT, OK, EXIT, MENU = (4, 15), (3, 7), (3, 2), (4, 3), (4, 8)
PHONE, LOCAL = "192.0.2.7", "127.0.0.1"
OLD_KEY = "Zoldphone1"
WORD = Path("/tmp/cred.dat")
# The user and the group of the TV's program that announces it, and the same without its group.
ANNOUNCER, STRANGER = (1000, 1015), (1000, 1000)
HOLD, FOLDER = Path("/data/lumo-manager.hold"), Path("/data/lumo")
ORIGINAL = Path("/data/tv/save/pairedDevices")
GLASS, FAULT = Path("/lab/glass"), Path("/lab/fault")
# The step that connects the screen to the TV's apps instead of an input.
CONNECT = "connect 802"
WINDOW = Path("/system/lumo/lumo-window")
ACCEPTED = "lumo-manager: the TV has accepted Lumo's manager"


def original_list():
    """One phone in the form of the original manager (tests/original/mod.rs)."""
    def text(word):
        return b"U" + bytes([len(word)]) + word.encode()
    fields = b"".join(text(name) + text(value) for name, value in
                      (("id", "old"), ("name", "Old phone"), ("authToken", OLD_KEY)))
    return b"\x80\x02}" + text("old") + b"(cREST\nPhone\no}(" + fields + b"ubs."


def readable(file, owner):
    """What a program of this user and group gets from a file."""
    user, group = owner
    done = subprocess.run(["cat", file], user=user, group=group, extra_groups=[], capture_output=True)
    return done.stdout.decode()


def until(condition, limit=30):
    """Wait for something that another program does. Returns the last answer."""
    end = time.monotonic() + limit
    while not (seen := condition()) and time.monotonic() < end:
        time.sleep(0.01)
    return seen


def hold(process):
    """Keep a program from going away, like a driver that does not let go of it.

    Linux shows the end of a traced program to its parent only after the tracer has seen
    it. Returns what lets it go."""
    seize = 0x4206
    if ctypes.CDLL(None, use_errno=True).ptrace(ctypes.c_long(seize), process, None, None):
        raise OSError(ctypes.get_errno(), "ptrace")
    return lambda: os.waitpid(process, 0x40000000)


class Properties:
    """The TV's system properties, in the place where its `init` keeps them (src/properties.rs).

    This program is process 1 here, like `init` on the TV."""
    def __init__(self):
        path = "/dev/__properties__"
        self.file = os.open(path, os.O_RDWR | os.O_CREAT | os.O_EXCL)
        os.unlink(path)

    def clear(self, mark=b"PROPvOCE"):
        """The TV starts again."""
        os.pwrite(self.file, struct.pack("<II8s", 0, 0, mark).ljust(32768, b"\0"), 0)
        self.add("ro.product.model", "Lab")

    def add(self, name, value):
        count, = struct.unpack("<I", os.pread(self.file, 4, 0))
        place = 1024 + 128 * count
        os.pwrite(self.file, struct.pack("<32sI92s", name.encode(), len(value) << 24, value.encode()), place)
        os.pwrite(self.file, struct.pack("<I", len(name) << 24 | place), 32 + 4 * count)
        os.pwrite(self.file, struct.pack("<I", count + 1), 0)


class Television:
    """What the TV's library reaches (parts/lab.c). It may restart with the lab."""
    def __init__(self):
        names = [(f"hdmi{n}", f"HDMI-{n}", 0) for n in range(1, 6)] + [("cast", "SmartCast", 1)]
        rows = [{"CNAME": cname, "NAME": name, "CUSTOM_NAME": name, "INPUT_TYPE": kind,
                 "ENABLED": True, "VISIBLE": True, "SELECTED": cname == "hdmi1"} for cname, name, kind in names]
        self.properties = Properties()
        self.values = {
            "system/input/list": rows, "app/current": None, "uli/is_updating": 0,
            POWER: 1, "tv_settings/audio/volume": 20, "oobe/currentstate": '{"CS":"ALL_SET"}',
            "system/systemInfo": {"MODEL_NAME": "M60-D1", "SERIAL_NUMBER": "LAB", "VERSION": "0"},
        }
        self.reads, self.changes, self.slow, self.answers = [], [], {}, {}
        self.calls = self.notices = None
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        self.server.bind("/lab/tv")
        self.server.listen()
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            link, _ = self.server.accept()
            if link.recv(20) == b"notices":
                self.notices = link
            else:
                # The library of a new start. It opens the other connection after this one.
                self.calls, self.notices = link, None
                threading.Thread(target=self.serve, args=(link,), daemon=True).start()

    def notice(self, packet):
        until(lambda: self.notices).send(packet)

    def serve(self, link):
        while packet := link.recv(20000):
            kind, (path, value) = packet[:1], packet[1:].decode().split("\n", 1)
            time.sleep(self.slow.get(path, 0))
            link.send(self.answer(kind, path, value))

    def answer(self, kind, path, value):
        if kind == b"G":
            self.reads.append(path)
        if path in self.answers:
            return self.answers[path]
        if kind == b"G":
            if path not in self.values:
                return b"4 "
            return b"0 " + json.dumps({"SUCCESS": 0, "VALUE": self.values[path]}).encode()
        value = json.loads(value)
        if path == "server/ready":
            self.greet()
        self.changes.append((path, value))
        if path == "system/input/current_input":
            self.select(value["VALUE"])
        return b"0 "

    def greet(self):
        """How things are, as soon as there is a manager. The list only comes if AirPlay is on."""
        if self.values[POWER] == 1:
            self.power(1)
        self.tell("system/input/list", 1)
        self.tell("tv_settings/network/connection_status", 0)

    def select(self, name):
        for row in self.values["system/input/list"]:
            row["SELECTED"] = row["CNAME"] == name

    def told(self, path):
        return [value for name, value in self.changes if name == path]

    def tell(self, uri, value):
        self.notice(b"0" + json.dumps({"TYPE": "PUT", "URI": uri, "VALUE": value}).encode())

    def power(self, value):
        """The TV puts a comma after this value, which JSON does not allow."""
        self.values[POWER] = value
        self.notice(b'1{\n"URI": "%s", "VALUE": %d, \n}' % (POWER.encode(), value))

    def runs(self):
        """The interface program begins to take changes, long after the rest of the TV has started."""
        self.properties.add("sysinfo.propertyready", "true")

    def key(self, *codes):
        keys = [{"CODESET": s, "CODE": c, "ACTION": "KEYPRESS"} for s, c in codes]
        self.tell("key_command", {"KEYLIST": keys})
        return keys

    def ping(self, number):
        """Ask for a sign of life. Returns a test for the answer."""
        event = {"TYPE": "T_VALUE_V1", "URI": "system/ping", "VALUE": number}
        self.notice(b"8" + json.dumps(event).encode())
        return lambda: {"TYPE": "T_VALUE_V1", "VALUE": number} in self.told("system/pong")


class Web:
    """One FastCGI request for each call, like the TV's web server."""
    def __init__(self, path):
        self.path = path

    def ask(self, method, uri, body=None, key=None, address=PHONE):
        """Returns the HTTP status, the reply, and how long both took."""
        body = body if isinstance(body, bytes) else b"" if body is None else json.dumps(body).encode()
        fields = {"REQUEST_METHOD": method, "REQUEST_URI": uri, "REMOTE_ADDR": address,
                  "CONTENT_LENGTH": str(len(body)), **({"HTTP_AUTH": key} if key else {})}
        names = b"".join(struct.pack(">BI", len(n), len(v) | 1 << 31) + n.encode() + v.encode()
                         for n, v in fields.items())

        def record(kind, data):
            return struct.pack(">BBHHBB", 1, kind, 1, len(data), 0, 0) + data
        packet = record(1, b"\0\1\0\0\0\0\0\0") + record(4, names) + record(4, b"")
        packet += (record(5, body) if body else b"") + record(5, b"")
        began, reply = time.monotonic(), b""
        with socket.socket(socket.AF_UNIX) as link:
            link.settimeout(60)
            link.connect(self.path)
            link.sendall(packet)
            with link.makefile("rb") as stream:
                while head := stream.read(8):
                    kind, size, padding = struct.unpack(">xBxxHBx", head)
                    data = stream.read(size + padding)[:size]
                    reply += data if kind == 6 else b""
        head, _, text = reply.partition(b"\r\n\r\n")
        return int(head.split()[1]), json.loads(text), time.monotonic() - began

    def key(self, codeset, code, key=OLD_KEY):
        """One key of a phone. Returns the TV's word for the outcome, and how long it took."""
        keys = [{"CODESET": codeset, "CODE": code, "ACTION": "KEYPRESS"}]
        _, reply, took = self.ask("PUT", KEYS, {"KEYLIST": keys}, key)
        return reply["STATUS"]["RESULT"], took

    def press(self, *codes, key=OLD_KEY):
        """Keys of a phone, one by one. Returns the slowest answer."""
        slowest = 0
        for code in codes:
            # Right after a start the TV may still be busy.
            answers = (self.key(*code, key) for _ in range(500))
            taken = (answer for answer in answers if answer[0] != "BUSY" or time.sleep(0.02))
            word, took = next(taken, ("BUSY", 0))
            assert word == "SUCCESS", word
            slowest = max(slowest, took)
        return slowest


class Lab:
    def __init__(self):
        self.passed = self.failed = 0
        self.tv = Television()
        self.web = Web("/lab/web")
        self.child = self.listener = None
        self.starts = 0

    def check(self, what, good, seen=None):
        self.passed += bool(good)
        self.failed += not good
        if not good:
            print("FAILED:", what, repr(seen)[:600], flush=True)

    def start(self, ready=True, **properties):
        """Start the manager with an empty /tmp, like the TV after a restart."""
        self.stop()
        self.tv.properties.clear(**properties)
        subprocess.run(["umount", "/tmp"], stderr=subprocess.DEVNULL)
        subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/tmp"], check=True)
        HOLD.touch()
        for old in (GLASS, FAULT, Path("/lab/web")):
            old.unlink(missing_ok=True)
        self.tv.reads.clear()
        self.tv.changes.clear()
        self.starts += 1
        self.log = Path(f"/lab/log.{self.starts}")
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind("/lab/web")
        self.listener.listen()
        with self.log.open("wb") as log:
            self.child = subprocess.Popen(
                ["/lab/qemu", "-cpu", "cortex-a9", "/system/lumo/lumo-manager", "runfcgi", "method=threaded"],
                stdin=self.listener, stdout=log, stderr=log, env={"PATH": "/usr/bin"})
        if ready:
            self.announce()
            self.tv.runs()

    def announce(self):
        Path("/tmp/DslSysSupply.1").touch()
        return until(lambda: self.tv.told("server/ready"))

    def stop(self):
        if self.child:
            self.child.kill()
            self.child.wait()
            self.listener.close()

    def ended(self, limit=20):
        """How the manager ended by itself, or None."""
        try:
            return self.child.wait(limit)
        except subprocess.TimeoutExpired:
            return None

    @staticmethod
    def running(name):
        """Process numbers of a helper, without those that have ended."""
        found = []
        for entry in Path("/proc").glob("[0-9]*"):
            try:
                program, state = (entry / "stat").read_text().split("(")[1].split(") ")
                if program == name and state[0] != "Z":
                    found.append(int(entry.name))
            except OSError:
                pass
        return found

    def lines(self):
        return self.log.read_text().splitlines()

    @staticmethod
    def glass():
        """What the window has done, without the steps that lead nowhere."""
        return GLASS.read_text().splitlines() if GLASS.exists() else []

    def visible(self):
        """Whether someone in front of the TV sees Lumo's window."""
        steps = [line for line in self.glass() if line.startswith("opacity")]
        return bool(steps) and steps[-1] == "opacity 255"

    def open_home(self):
        self.web.press(HOME)
        self.check("Lumo Home opens", until(self.visible))


def screen():
    data = Path("/lab/screen").read_bytes()
    return [data[y * PITCH:y * PITCH + WIDTH * 4] for y in range(HEIGHT)], data


def beginning(lab):
    tv, web, check = lab.tv, lab.web, lab.check
    lab.start(ready=False)
    early = []
    waiting = threading.Thread(target=lambda: early.append(web.ask("GET", CURRENT, key=OLD_KEY)))
    waiting.start()
    time.sleep(1)
    check("nothing starts before the TV's interface", not tv.changes and not lab.running("lumo-bridge"))
    check("the TV learns once that its manager is ready", lab.announce() == [{"TYPE": "T_VALUE_V1", "VALUE": 1}])
    check("it looks again and again whether the TV is on", until(lambda: tv.reads.count(POWER) > 2))
    check("the stock manager starts next time, as long as nobody has asked for a sign of life", HOLD.exists())
    check("a sign of life", until(tv.ping(2147483647)))
    check("now Lumo starts next time", until(lambda: not HOLD.exists()))
    check("the log says so", until(lambda: lab.lines() == [ACCEPTED]), lab.lines())
    waiting.join(20)
    check("the early request has its answer", early and early[0][1]["ITEM"]["VALUE"]["APP_ID"] == "hdmi1", early)
    refused = web.key(*RIGHT)[0], web.key(*RIGHT)[0]
    check("the TV is busy until its interface program runs", refused == ("BUSY",) * 2, refused)
    check("and gets no change until then", not tv.told("key_command"), tv.changes)
    tv.runs()
    check("then it takes a key", until(lambda: web.key(*RIGHT)[0] == "SUCCESS"))
    check("but none of the earlier ones", len(tv.told("key_command")) == 1, tv.changes)
    mode = WORD.stat()
    check("nobody else can change the word for the TV's programs",
          (stat.S_IMODE(mode.st_mode), mode.st_uid) == (0o640, 0), oct(mode.st_mode))
    check("no other program without root can read it", readable(WORD, STRANGER) == "")
    check("it opens no network address", len(Path("/proc/net/tcp").read_text().splitlines()) == 1)
    check("one helper so far", (len(lab.running("lumo-bridge")), lab.running("lumo-window")) == (1, []))


def access(lab):
    web, check = lab.web, lab.check
    for key in (None, "Zoldphone2"):
        status, reply, _ = web.ask("GET", CURRENT, key=key)
        check("a stranger", (status, reply["STATUS"]["RESULT"]) == (403, "REQUIRES_PAIRING"), reply)
    status, reply, _ = web.ask("GET", VOLUME, key=OLD_KEY)
    check("a phone from before Lumo", (status, reply["ITEMS"][0]["VALUE"]) == (200, 20), reply)
    status, reply, _ = web.ask("PUT", KEYS, b"{", OLD_KEY)
    check("a damaged request", (status, reply["STATUS"]["RESULT"]) == (400, "INVALID_PARAMETER"), reply)
    # The real program puts the whole file into the address and changes nothing.
    word = readable(WORD, ANNOUNCER)
    status, reply, _ = web.ask("GET", "/pairing/getSessionAuthToken?CRED=" + word, address=LOCAL)
    key = reply["ITEM"]["SESSION"]
    status, reply, _ = web.ask("GET", "/state/device/power_mode?format=json", key=key, address=LOCAL)
    check("the TV's announcement", (status, reply["ITEMS"][0]["VALUE"]) == (200, 1), reply)
    status, reply, _ = web.ask("GET", "/oobe/currentstate?format=json", key=key, address=LOCAL)
    check("the first setup is done", (status, reply["ITEM"]["VALUE"]) == (200, '{"CS":"ALL_SET"}'), reply)
    web.ask("GET", "/system/country?format=json", key=key, address=LOCAL)
    web.ask("GET", "/system/country?private=1", key=key, address=LOCAL)
    asked = "lumo-manager: a program of the TV asked for GET /system/country"
    check("the log names once what else it wants", lab.lines()[1:] == [asked], lab.lines())
    with socket.socket(socket.AF_UNIX) as link:
        link.connect(web.path)
        link.sendall(b"\1\1\0\1\0\10\0\0\0\1")
    check("a broken connection", web.ask("GET", CURRENT, key=OLD_KEY)[0] == 200)


def home(lab):
    tv, web, check = lab.tv, lab.web, lab.check
    before = tv.told("key_command")
    took = web.press(HOME)
    check("Lumo Home is on the screen", until(lab.visible))
    rows, data = screen()
    colors = {row[x:x + 4] for row in rows[::9] for x in range(0, WIDTH * 4, 36)}
    check("a whole picture", len(colors) > 20 and all(color[3] == 255 for color in colors), len(colors))
    check("nothing beside it", not any(any(data[y * PITCH + WIDTH * 4:(y + 1) * PITCH]) for y in range(0, HEIGHT, 90)))
    steps = "create window picture size lock unlock flip opacity raise".split()
    check("the window's steps", [line.split()[0] for line in lab.glass()] == steps, lab.glass())
    check("the TV gets no Home key", tv.told("key_command") == before)
    web.press(RIGHT, RIGHT)
    until(lambda: lab.glass().count("flip 0") > 1)
    check("a new picture for a new choice", screen()[1] != data)
    # OK counts only after the picture. The phone waits for that in the same way.
    until(lambda: web.press(OK) and tv.told("system/input/current_input"))
    check("the input", tv.told("system/input/current_input") == [{"TYPE": "T_STRING_V1", "VALUE": "hdmi3"}], tv.changes)
    check("Home leaves when the TV shows it", until(lambda: not lab.visible()))
    window = lab.running("lumo-window")
    web.press(HOME)
    check("Home again", until(lab.visible) and lab.running("lumo-window") == window)
    web.press(EXIT)
    check("and gone", until(lambda: not lab.visible()))
    print(f"The first Home key had its answer after {took * 1000:.0f} ms", flush=True)


def events(lab):
    tv, web, check = lab.tv, lab.web, lab.check
    tv.key(HOME)
    check("the TV's own Home key", until(lab.visible))
    tv.key(HOME)
    check("closes it as well", until(lambda: not lab.visible()))
    tv.key(HOME)
    until(lab.visible)
    tv.tell("system_menu/enabled", 1)
    check("a menu of the TV is never below Lumo Home", until(lambda: not lab.visible()))
    tv.key(HOME)
    until(lab.visible)
    tv.power(0)
    check("Lumo Home closes when the TV falls asleep", until(lambda: not lab.visible()))
    tv.power(1)
    keys = tv.key((4, 17))
    check("any other key goes back as it came", until(lambda: tv.told("app/key/delegate")) == [keys], tv.changes)
    tv.slow["tv_settings/audio/volume"] = 3
    slow = threading.Thread(target=web.ask, args=("GET", VOLUME, None, OLD_KEY))
    slow.start()
    time.sleep(0.5)
    alive = tv.ping(5)
    tv.key(HOME)
    check("a sign of life right after a slow call", until(alive, 4))
    slow.join()
    check("and the key that came meanwhile", until(lab.visible))
    tv.slow.clear()
    # More events than the connection can hold, while the manager waits for the TV.
    tv.slow["tv_settings/audio/volume"] = 2
    slow = threading.Thread(target=web.ask, args=("GET", VOLUME, None, OLD_KEY))
    slow.start()
    for number in range(3000):
        tv.tell("tv_settings/audio/volume", number)
    tv.select("hdmi2")
    slow.join()
    tv.slow.clear()
    check("a flood of events", until(tv.ping(6), 20))
    check("after a lost event it looks for itself", until(lambda: not lab.visible(), 10))
    tv.tell("system/input/list", "x" * 9000)
    check("an event that is too long", until(tv.ping(7)))
    tv.notice(b"8" + b'{"URI":"system/ping","VALUE":-1}')
    tv.notice(b"8" + b'{"URI":"system/ping","VALUE":99999999999999999999}')
    tv.notice(b"8" + b'{"URI":"system/ping"}' + b" " * 500)
    check("questions that make no sense", until(tv.ping(8)) and len(tv.told("system/pong")) == 5, tv.changes)


def answers(lab):
    """The TV's library is closed, so its answers are not trusted."""
    tv, web, check = lab.tv, lab.web, lab.check
    path = "tv_settings/audio/volume"
    long = json.dumps({"SUCCESS": 0, "VALUE": "y" * 65000})
    for name, answer, expected in [
        ("a refusal", b"9 ", "FAILURE"), ("no value", b"0 ", "FAILURE"), ("no JSON", b"0 {", "FAILURE"),
        ("a zero inside", b'0 {"VALUE":\0 1}', "FAILURE"), ("a call that fails", b'77 {"VALUE": 1}', "FAILURE"),
        ("far too long", b'0 {"VALUE":"' + b"y" * 66000 + b'"}', "FAILURE"),
        ("an unknown word", b'0 {"SUCCESS": 4, "VALUE": 1}', "FAILURE"),
        ("the longest one", b"0 " + long.encode(), "SUCCESS"),
    ]:
        tv.answers[path] = answer
        status, reply, _ = web.ask("GET", VOLUME, key=OLD_KEY)
        items = reply.get("ITEMS", [{}])[0]
        known = "VALUE" in items if expected == "SUCCESS" else "VALUE" not in items
        check(name, status == 200 and known, str(reply)[:300])
    tv.answers.clear()
    check("and a good one", web.ask("GET", VOLUME, key=OLD_KEY)[1]["ITEMS"][0]["VALUE"] == 20)


def pairing(lab):
    """Returns the key of a new phone."""
    tv, web, check = lab.tv, lab.web, lab.check
    who = {"DEVICE_ID": "new", "DEVICE_NAME": "New phone"}
    started = web.ask("PUT", "/pairing/start", who)[1]
    pin = tv.told("pairing/start")[-1]["VALUE"]
    answer = {**who, **started["ITEM"]}
    wrong = web.ask("PUT", "/pairing/pair", {**answer, "RESPONSE_VALUE": "0000"})[1]
    check("a wrong PIN", wrong["STATUS"]["RESULT"] == "CHALLENGE_INCORRECT", wrong)
    paired = web.ask("PUT", "/pairing/pair", {**answer, "RESPONSE_VALUE": pin})[1]
    key = paired["ITEM"]["AUTH_TOKEN"]
    check("the new phone", web.ask("GET", CURRENT, key=key)[0] == 200)
    check("the TV closes its window", tv.told("pairing/stop") == [{"TYPE": "T_STRING_V1", "VALUE": "PAIRED"}])
    files = [path for path in (*FOLDER.rglob("*"), *Path("/tmp").rglob("*"), lab.log) if path.is_file()]
    known = b"".join(path.read_bytes() for path in files)
    check("neither PIN nor key in any file", files and pin.encode() not in known and key.encode() not in known)
    return key


def restart(lab, key):
    tv, web, check = lab.tv, lab.web, lab.check
    word = WORD.read_text()
    # SmartCast was the last input, so the TV wants the original's home page open.
    tv.select("cast")
    lab.start(ready=False)
    lab.announce()
    tv.tell("app/launch", {"NAME_SPACE": 2, "APP_ID": "1"})
    check("both phones after a restart", [web.ask("GET", CURRENT, key=k)[0] for k in (OLD_KEY, key)] == [200, 200])
    check("a sign of life while the TV starts", until(tv.ping(15)))
    time.sleep(1)
    check("what the TV wants open waits for its interface program", not lab.running("lumo-window"))
    tv.runs()
    # Without that program's sign, only the ten seconds for a new start would bring it.
    check("then Lumo Home opens in its place at once", until(lab.visible, 5))
    check("it takes the TV's connection, like an app", until(lambda: lab.glass()[-2:] == ["reach 0", CONNECT]), lab.glass())
    check("a new word", WORD.read_text() != word)
    check("the original's list is as it was", ORIGINAL.read_bytes() == original_list())


def nothing_else(lab):
    """SmartCast is the input and no app is open, so the TV shows nothing without Lumo Home."""
    tv, web, check = lab.tv, lab.web, lab.check
    pictures = lab.glass().count("flip 0")
    web.press(EXIT)
    check("Lumo Home has a new picture after Exit", until(lambda: lab.glass().count("flip 0") > pictures))
    check("and has never left", lab.visible() and "opacity 0" not in lab.glass(), lab.glass())
    who = {"DEVICE_ID": "third", "DEVICE_NAME": "Third phone"}
    for what, comes, goes in [
        ("a menu of the TV", *(lambda on=on: tv.tell("system_menu/enabled", on) for on in (1, 0))),
        ("a PIN", *(lambda step=step: web.ask("PUT", f"/pairing/{step}", who) for step in ("start", "cancel"))),
    ]:
        comes()
        check(f"{what} is never below it", until(lambda: not lab.visible()))
        time.sleep(1)
        check(f"it stays away as long as there is {what}", not lab.visible())
        goes()
        check(f"it comes back after {what}", until(lab.visible))
    tv.values["app/current"] = {"NAME_SPACE": 4, "APP_ID": "10", "MESSAGE": None}
    tv.tell("app/current", 1)
    check("it makes way for an app", until(lambda: not lab.visible()))
    tv.values["app/current"] = None
    tv.tell("app/current", 1)
    check("and comes back after the app", until(lab.visible))
    tv.select("hdmi1")
    tv.tell("system/input/current_input", 1)
    check("an input of the TV does not need it", until(lambda: not lab.visible()))
    connected = lab.glass().count(CONNECT)
    # The TV hides the picture of its input for this app. The input only gets it back if
    # something else has had the connection.
    tv.tell("app/launch", {"NAME_SPACE": 4, "APP_ID": "99"})
    check("it opens in place of an app that nobody knows", until(lab.visible))
    chosen = tv.told("system/input/current_input")
    check("and SmartCast is the input then", chosen == [{"TYPE": "T_STRING_V1", "VALUE": "cast"}], chosen)
    check("and Lumo Home has the connection", until(lambda: lab.glass().count(CONNECT) == connected + 1), lab.glass())
    tv.select("hdmi1")
    tv.tell("system/input/current_input", 1)
    check("until someone chooses another one", until(lambda: not lab.visible()))


def standby(lab):
    """The power comes back, and the TV stays dark. It asks for no sign of life then."""
    tv, web, check = lab.tv, lab.web, lab.check
    # The manager deletes the mark first and then says so.
    counted = lambda: not HOLD.exists() and lab.lines() == [ACCEPTED]
    tv.values[POWER] = 0
    lab.start()
    check("a start into standby counts as well", until(counted), lab.lines())
    web.press(HOME)
    check("a TV that sleeps gets its Home key", len(tv.told("key_command")) == 1 and not lab.running("lumo-window"))
    tv.values[POWER] = 1
    web.press(HOME)
    check("Lumo Home opens once it is on", until(lab.visible))
    # In Eco Mode the TV says for some seconds that it is on. Then it does not answer the
    # question any more and turns itself off.
    lab.start()
    until(lambda: POWER in tv.reads)
    check("a TV that is on has not accepted anything yet", HOLD.exists() and not lab.lines(), lab.lines())
    tv.answers[POWER] = b"-1 "
    check("a start that ends in Eco Mode, too", until(counted), lab.lines())
    web.press(HOME)
    check("this TV also gets its Home key", len(tv.told("key_command")) == 1 and not lab.running("lumo-window"))
    # A failed call, another refusal and a damaged answer do not mean that.
    others = [b"77 ", b"78 ", b"9 ", b"0 [", b"0 {}"]
    tv.answers[POWER] = others[0]
    lab.start()

    def asks_again(answer):
        tv.answers[POWER] = answer
        seen = tv.reads.count(POWER)
        return until(lambda: tv.reads.count(POWER) > seen)
    check("it asks again after each of them", all(asks_again(answer) for answer in (*others, others[0])))
    check("no other answer proves a start", HOLD.exists() and not lab.lines(), lab.lines())
    check("but a sign of life still does", until(tv.ping(12)) and until(lambda: not HOLD.exists()))
    del tv.answers[POWER]
    # Each look takes the TV longer than the pause before the next one.
    tv.slow[POWER] = 0.7
    lab.start()
    check("phones are heard as well", web.ask("GET", CURRENT, key=OLD_KEY)[2] < 5)
    # The TV's own Home key is pressed while the TV takes its time for the last look.
    tv.slow[POWER], tv.values[POWER] = 1, 0
    lab.start()
    time.sleep(0.5)
    tv.key(HOME)
    check("an event during a look is not left waiting", until(lab.visible, 5))
    del tv.slow[POWER]
    tv.values[POWER] = 1


def falling_asleep(lab):
    """The TV says that it is off before it has room for a change again (src/bridge.rs)."""
    tv, web, check = lab.tv, lab.web, lab.check
    power = lambda: web.ask("GET", "/" + POWER, key=OLD_KEY)[1]["ITEMS"][0]["VALUE"]
    seen = [power()]
    tv.values[POWER], tv.answers["key_command"] = 0, b"2000 "
    seen.append(power())

    def go_on():
        time.sleep(0.5)
        del tv.answers["key_command"]
        tv.power(0)
    room = threading.Thread(target=go_on)
    room.start()
    word = web.key(11, 1)[0]
    room.join()
    check("a key waits for a TV that falls asleep", (seen, word) == ([1, 0], "SUCCESS"), word)
    check("and reaches it", [keys[0]["CODE"] for keys in tv.told("key_command")] == [1], tv.changes)
    tv.values[POWER] = 1


def faults(lab):
    tv, web, check = lab.tv, lab.web, lab.check
    lab.open_home()
    for process in lab.running("lumo-window"):
        os.kill(process, signal.SIGKILL)
    # Home has closed with its window, so this key is the TV's.
    check("a window that dies closes Home", until(lambda: web.press(RIGHT) and tv.told("key_command")))
    GLASS.unlink()
    web.press(HOME)
    check("the next Home key starts it again", until(lab.visible))
    web.press(EXIT)
    until(lambda: not lab.visible())

    def home_keys_lead_nowhere():
        """The TV would hide its input if one came back, and ask for the original's home page."""
        web.press(HOME, HOME, HOME, HOME)
        tv.key(HOME)
        works = until(tv.ping(9)) and web.ask("GET", CURRENT, key=OLD_KEY)[0] == 200
        return works and not tv.told("key_command") and not tv.told("app/key/delegate")
    for step in ("create", "window", "lock", "flip"):
        lab.start()
        FAULT.write_text(step)
        tries = lambda: lab.glass().count(f"{step} fails")
        check(f"without {step} Lumo Home tries it three times", until(lambda: web.press(HOME) and tries() == 3))
        check("then only the Home key does nothing", home_keys_lead_nowhere(), tv.changes)
        check("and the window rests", tries() == 3 and until(lambda: not lab.running("lumo-window")), lab.glass())
    tv.select("cast")
    for step in ("reach", "connect"):
        lab.start()
        FAULT.write_text(step)
        web.press(HOME)
        until(lambda: f"{step} fails" in lab.glass())
        web.press(RIGHT, RIGHT)
        check(f"without {step} Lumo Home still works", until(lambda: lab.glass().count("flip 0") > 1) and lab.visible())
        check("and its window has always been there", lab.glass().count("create 0") == 1, lab.glass())
        check("and the TV's connection is as it was", CONNECT not in lab.glass(), lab.glass())
    tv.select("hdmi1")
    lab.start(ready=False)
    WORD.mkdir()
    lab.announce()
    check("without the word for the TV's programs phones still work", web.ask("GET", CURRENT, key=OLD_KEY)[0] == 200)
    check("and the log says what is missing", "cannot find the TV" in lab.lines()[0], lab.lines())
    lab.start()
    away = WINDOW.rename("/system/lumo/away")
    check("the same if the program is missing", home_keys_lead_nowhere(), tv.changes)
    away.rename(WINDOW)
    lab.start()
    FAULT.write_text("stuck create")
    web.press(HOME)
    until(lambda: lab.running("lumo-window"))
    let_go = hold(lab.running("lumo-window")[0])
    check("nobody waits for a window that does not start", until(tv.ping(10), 5))
    took = max(web.ask("GET", CURRENT, key=OLD_KEY)[2] for _ in range(3))
    check("phones do not either", took < 5, took)
    check("Home closes after a while", until(lambda: web.press(RIGHT) and tv.told("key_command"), 20))
    check("even if the window cannot be ended", until(tv.ping(14), 5))
    let_go()
    lab.start()
    lab.open_home()
    until(tv.ping(11))
    until(lambda: not HOLD.exists())
    for process in lab.running("lumo-bridge"):
        os.kill(process, signal.SIGKILL)
    check("without the TV the manager ends", lab.ended() == 1)
    check("it says why", lab.lines() == [ACCEPTED, "lumo-manager: lost the TV: unexpected end of file"], lab.lines())
    gone = lambda: not lab.running("lumo-bridge") and not lab.running("lumo-window")
    check("and leaves nothing running", until(gone))
    lab.start()
    lab.open_home()
    lab.child.kill()
    check("a killed manager takes its helpers along", until(gone))


def refusals(lab):
    """Starts that must fail, so that the stock manager takes over."""
    tv, check = lab.tv, lab.check
    tv.answers["system/pong"] = b"5 "
    lab.start()
    tv.ping(13)
    check("a sign of life that the TV does not take proves nothing", lab.ended() == 1 and HOLD.exists())
    del tv.answers["system/pong"]
    lab.start(mark=b"PROPvOCF")
    word = lab.web.key(*RIGHT)[0]
    check("without the TV's properties changes have to wait", word == "BUSY", word)
    check("but questions do not", lab.web.ask("GET", CURRENT, key=OLD_KEY)[0] == 200)
    check("and the log says why", "still starting: invalid data" in lab.lines()[0], lab.lines())
    lab.start()
    lab.stop()
    FOLDER.chmod(0o777)
    lab.start(ready=False)
    check("a folder that others can change", lab.ended() == 1)
    check("the log names it", lab.lines() == ["lumo-manager: cannot use /data/lumo: permission denied"], lab.lines())
    FOLDER.chmod(0o700)
    (FOLDER / "phones.json").write_text("{")
    lab.start()
    check("a damaged list pairs nobody", lab.web.ask("GET", CURRENT, key=OLD_KEY)[0] == 403)
    check("and the log says so", "damaged" in lab.lines()[0], lab.lines())
    bridge = Path("/system/lumo/lumo-bridge")
    away = bridge.rename("/system/lumo/away")
    lab.start(ready=False)
    Path("/tmp/DslSysSupply.1").touch()
    check("without its helper", lab.ended() == 1 and HOLD.exists())
    away.rename(bridge)


def enter(emulator, programs):
    new = Path("/mnt")
    subprocess.run(["mount", "-t", "tmpfs", "-o", "mode=755", "tmpfs", new], check=True)
    for name in ("usr", "proc", "dev", "tmp", "lab", "system/lumo", "system/lib", "data/tv/save"):
        (new / name).mkdir(parents=True)
    for name in ("bin", "lib", "lib64"):
        (new / name).symlink_to("usr/" + os.readlink(f"/{name}").split("/")[-1])
    for name in ("usr", "proc"):
        subprocess.run(["mount", "--rbind", f"/{name}", new / name], check=True)
    for name in ("null", "urandom"):
        (new / "dev" / name).touch()
        subprocess.run(["mount", "--bind", f"/dev/{name}", new / "dev" / name], check=True)
    shutil.copyfile(emulator, new / "lab/qemu")
    for name in ("lumo-manager", "lumo-bridge", "lumo-window"):
        shutil.copyfile(Path(programs) / name, new / "system/lumo" / name)
        (new / "system/lumo" / name).chmod(0o755)
    shutil.copytree(Path(programs) / "lib", new / "system/lib", dirs_exist_ok=True)
    (new / "lab/qemu").chmod(0o755)
    os.chroot(new)
    os.chdir("/")
    ORIGINAL.write_bytes(original_list())


def main():
    enter(*sys.argv[1:])
    lab = Lab()
    try:
        beginning(lab)
        access(lab)
        home(lab)
        events(lab)
        answers(lab)
        restart(lab, pairing(lab))
        nothing_else(lab)
        standby(lab)
        falling_asleep(lab)
        faults(lab)
        refusals(lab)
    finally:
        lab.stop()
    for report in Path("/lab").glob("memory*"):
        lab.check("no memory error", False, report.read_text())
    print(f"{lab.passed} checks of the manager and its helpers passed, {lab.failed} failed")
    return lab.failed > 0


if __name__ == "__main__":
    sys.exit(main())
