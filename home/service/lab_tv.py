# SPDX-License-Identifier: GPL-2.0-or-later
"""The TV that Lumo's manager meets in the lab (lab.py).

`Television` is the TV's interface program: it keeps values, takes changes, asks
for signs of life and tells its manager about keys. The TV's library in
parts/lab.c is at the other end of its two connections. `Properties` is what the
TV's first program keeps for all others. `Web` stands for the TV's web server,
which speaks FastCGI.

Nothing here checks anything. `Television` keeps what it was asked and told, and
a test can give it wrong answers, or let it take its time.
"""
import json
import os
import socket
import struct
import threading
import time

KEYS = "/key_command/"
POWER = "state/device/power_mode"
PHONE = "192.0.2.7"
OLD_KEY = "Zoldphone1"


def until(condition, limit=30):
    """Wait for something that another program does. Returns the last answer."""
    end = time.monotonic() + limit
    while not (seen := condition()) and time.monotonic() < end:
        time.sleep(0.01)
    return seen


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
