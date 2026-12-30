# SPDX-License-Identifier: GPL-2.0-or-later
"""Offline E5 radio, synthetic peripherals only. No report or identity output."""
import asyncio
from concurrent.futures import Future
import contextlib
import logging
import os
import select
import socket
import subprocess
import sys
import tempfile
import threading
import time

KEY, MOUSE, PAD, OLD, BAD = "mx-keyboard", "mx-mouse", "xbox", "xbox-old-bond", "broken"
BUNDLE = (KEY, MOUSE, PAD)


class Trial:
    def __init__(self, process, radio):
        self.process = process
        self.source = process.stdout.fileno()
        self.radio = radio
        self.data = b""
        self.state = {}
        self.issue = 0
        self.search = False
        self.legacy = False
        self.prompts = 0
        self.alias = False

    def send(self, action):
        self.process.stdin.write((action + "\n").encode())
        self.process.stdin.flush()

    def take(self, deadline):
        while b"\n" not in self.data:
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([self.source], [], [], left)[0]:
                raise TimeoutError("No state change")
            chunk = os.read(self.source, 8192)
            if not chunk:
                raise EOFError("Service ended")
            self.data += chunk
        one, self.data = self.data.split(b"\n", 1)
        line = one.decode()
        if line.startswith("state "):
            head, *items = line.split("\t")
            self.search = head.split()[1] == "true"
            self.issue = int(head.split()[2])
            self.state = {}
            self.alias = False
            for item in items:
                slot, kind, state, battery, name = item.split(" ", 4)
                self.alias |= slot == "0" and name == "First device"
                self.state[int(slot)] = (int(kind), int(state), int(battery))
        elif line.startswith("display "):
            self.prompts += 1
            if self.prompts > 1:
                raise RuntimeError("Unexpected prompt")
            while not self.radio.status(KEY)["waiting_for_passkey"]:
                if time.monotonic() > deadline:
                    raise TimeoutError("Prompt")
                time.sleep(.02)
            self.radio.enter_passkey(f"{int(line.split()[1]):06d}")
        elif line.startswith("legacy "):
            self.legacy = True
        return line

    def wait(self, condition, seconds=14):
        deadline = time.monotonic() + seconds
        while not condition():
            self.take(deadline)

    def event(self, prefix):
        deadline = time.monotonic() + 6
        while True:
            value = self.take(deadline)
            if value.split()[0] == prefix:
                return value

    def device(self, slot):
        return self.state.get(slot, (-1, -1, -1))

    def visible(self, kind):
        return next((n for n, (k, state, _) in self.state.items() if k == kind and state == 0), None)

    def choose(self, kind):
        self.send("search")
        self.wait(lambda: self.search and self.visible(kind) is not None)
        self.send("pair " + str(self.visible(kind)))
        self.wait(lambda: not self.search)

    def open(self, slot):
        self.wait(lambda: self.issue or self.device(slot)[1] in (2, 4), 40)
        assert self.device(slot)[1] == 2

    def close(self):
        self.send("stop")
        self.process.stdin.close()
        assert self.process.wait(timeout=6) == 0


@contextlib.contextmanager
def service(radio, start, passive=False):
    p = start(passive)
    try:
        yield Trial(p, radio)
    finally:
        if p.poll() is None:
            p.kill()
            p.wait(timeout=5)
        p.stdout.close()
        p.stdin.close()


def pad(radio, name, trial):
    radio.xbox_input(name, sticks=(111, 65432, 432, 50123), triggers=(231, 910),
                     buttons=0x4001, hat=6, share=True)
    check = trial.event("pad").split()[2:]
    assert list(map(int, check[:-1])) == [111, 65432, 432, 50123, 231, 910, 0x4001, 6]
    assert check[-1] == "true"


def measure(radio, test, stats):
    def sample(name, first):
        last = stats()
        elapsed = last["uptime_ms"] - first["uptime_ms"]
        ticks = last["ticks"] - first["ticks"]
        assert elapsed > 0 and ticks >= 0
        cpu = 100_000 * ticks / (last["hz"] * elapsed)
        print(name, "ms", elapsed, "ticks", ticks, "Hz", last["hz"],
              "one-core %", round(cpu, 2), "RSS KiB", last["rss_kib"],
              "peak KiB", last["peak_kib"])
    try:
        baseline = stats()
        time.sleep(6)
        sample("Idle", baseline)
        baseline = stats()
    except (RuntimeError, OSError, subprocess.TimeoutExpired):
        print("Guest process measurements unavailable")
        return
    started = time.monotonic()
    for n in range(750):
        time.sleep(max(0, started + n / 125 - time.monotonic()))
        radio.press(MOUSE)
        while test.data.count(b"\n") or select.select([test.source], [], [], 0)[0]:
            test.take(started + 12)
    radio.release(MOUSE)
    radio.set_battery(MOUSE, 90)
    test.wait(lambda: test.device(1)[2] == 90)
    print("Motion lab sent/s", round(750 / (time.monotonic() - started), 1))
    try:
        sample("Motion", baseline)
    except (RuntimeError, OSError, subprocess.TimeoutExpired):
        print("Guest motion measurements unavailable")


def trials(radio, start, passive=True):
    radio.withdraw(OLD)
    radio.withdraw(BAD)
    if passive:
        with service(radio, start, True) as test:
            n = int(test.take(time.monotonic() + 16).split()[1])
            test.process.stdin.close()
            assert test.process.wait(timeout=6) == 0 and n > 0
            assert not any(radio.status(name)["connected"] for name in BUNDLE)
            print("Passive aggregate reports", n)
    with service(radio, start) as test:
        for i, name in enumerate(BUNDLE):
            test.choose(i)
            test.open(i)
            assert all(radio.status(name)[p] for p in ("connected", "encrypted", "subscribed", "bonded"))
            radio.set_battery(name, 20 + i)
            test.wait(lambda: test.device(i)[2] == 20 + i)
        assert test.prompts == 1
        pad(radio, PAD, test)
        print("Three encrypted subscriptions and batteries, first controller layout passed")
        if hasattr(start, "stats"):
            measure(radio, test, start.stats)
        for i, name in enumerate(BUNDLE[:2]):
            radio.press(name)
            test.event(("key", "motion")[i])
            radio.withdraw(name, lost=True)
            test.wait(lambda: test.device(i)[1] == 3)
            radio.advertise(name)
            test.open(i)
            radio.press(name)
            test.event(("key", "motion")[i])
            radio.release(name)
        assert test.prompts == 1
        print("Two new private addresses after lost contact, first fresh input accepted")
        test.send("rename 0 First device")
        test.wait(lambda: test.alias)
        test.close()
    for name in BUNDLE:
        radio.advertise(name)
    with service(radio, start) as test:
        for i in range(3):
            test.open(i)
        assert test.prompts == 0 and test.alias
        test.send("rename 0")
        test.wait(lambda: not test.alias)
        print("All three bonds and owner label resumed after restart")
        radio.withdraw(PAD)
        test.wait(lambda: test.device(2)[1] == 3)
        test.send("remove 2")
        test.wait(lambda: 2 not in test.state)
        radio.advertise(OLD)
        assert radio.status(OLD)["advertising"] and not radio.status(PAD)["advertising"]
        test.choose(2)
        test.open(2)
        pad(radio, OLD, test)
        radio.withdraw(OLD)
        test.wait(lambda: test.device(2)[1] == 3)
        radio.advertise(OLD)
        test.wait(lambda: test.device(2)[1] == 1)
        test.wait(lambda: test.device(2)[1] == 3)
        deadline = time.monotonic() + 3
        while radio.status(OLD)["connected"]:
            if time.monotonic() > deadline:
                raise TimeoutError
            time.sleep(.02)
        radio.advertise(OLD)
        test.wait(lambda: test.device(2)[1] == 4)
        time.sleep(1.5)
        assert radio.status(OLD)["peak_links_per_minute"] == 3
        print("Reordered layout and two explicit losses, no further attempt")
        test.send("remove 2")
        test.wait(lambda: 2 not in test.state)
        radio.advertise(BAD)
        test.choose(0)
        test.wait(lambda: test.issue == 4)
        assert not radio.status(BAD)["subscribed"] and 2 not in test.state
        print("Broken description refused before subscription")
        test.close()


def run(radio, start):
    trials(radio, start)


class Bus:
    """The E5 controller on a private datagram pair, without ARM or USB."""
    def __init__(self):
        self.sock = None
        self.advertising = 0

    def epoch(self):
        return 0

    def take(self, _):
        if self.sock is not None:
            try:
                packet = self.sock.recv(1029)
                if packet[:3] == b"\x01\x03\x0c":
                    raise RuntimeError("Unexpected controller reset")
                if packet[:1] == b"\x01" and packet[2] == 0x20 and packet[1] in (6, 8, 9, 10):
                    self.advertising += 1
                return packet
            except BlockingIOError:
                pass
        return b""

    def send(self, _, packet):
        if self.sock is not None:
            try:
                self.sock.send(packet)
            except ConnectionRefusedError:
                pass
        return True

    def events_read(self):
        return True


def motion_bursts(radio, start):
    """Host-only. The LE fixture uses its own synthetic 4-byte mouse."""
    for name in (*BUNDLE, OLD, BAD):
        if name != MOUSE:
            radio.withdraw(name)

    async def send():
        # Five and ten simulate 60 and 125 Hz arriving at 80 ms intervals.
        # Longer bursts model the USB inbox backing up while Base is busy.
        for size in (5, 10, 16, 32):
            for _ in range(10):
                for _ in range(size):
                    await radio.lab._notify(MOUSE, bytes([0, 1, 0, 0]))
                await asyncio.sleep(.08)

    with service(radio, start) as trial:
        trial.choose(1)
        trial.open(0)
        job = asyncio.run_coroutine_threadsafe(send(), radio.loop)
        reports = travel = 0
        expected = (5 + 10 + 16 + 32) * 10
        deadline = time.monotonic() + 9
        while reports < expected or travel < expected:
            line = trial.take(deadline)
            if line.startswith("count "):
                reports = int(line.split()[1])
            elif line.startswith("motion "):
                travel += sum(abs(int(n)) for n in line.split()[2:])
        job.result(timeout=2)
        assert reports == travel == expected
        print("Encrypted burst delivery, sent and received", expected, reports)
        trial.close()


def local(binary, scenario=None):
    from sim.le_radio import Radio
    radio = Radio((*BUNDLE, OLD, BAD), secure="LEGACY" not in os.environ)
    bus = Bus()
    radio.ready, radio.done = Future(), Future()

    def work():
        try:
            asyncio.run(radio._run(bus))
        except Exception as err:
            radio.done.set_exception(err)
        else:
            radio.done.set_result(None)

    radio.thread = threading.Thread(target=work, daemon=True)
    radio.thread.start()
    radio.ready.result(timeout=15)
    with tempfile.TemporaryDirectory() as cwd, contextlib.ExitStack() as stack:
        def start(passive=False, pipe=None):
            control, parent = socket.socketpair()
            virtual, peer = socket.socketpair(type=socket.SOCK_DGRAM)
            virtual.setblocking(False)
            bus.sock = virtual
            stack.callback(virtual.close)
            with control, peer, parent:
                flags = ["listen"] if passive else []
                fds = ()
                if pipe is not None:
                    flags = ["remote", str(pipe.fileno())]
                    fds = (pipe.fileno(),)
                proc = subprocess.Popen([binary, *flags], cwd=cwd, pass_fds=fds,
                                        stdin=control, stdout=peer, stderr=subprocess.DEVNULL)
                proc.stdin = parent.makefile("wb", buffering=0)
                proc.stdout = parent.makefile("rb", buffering=0)
            return proc
        try:
            if scenario is not None:
                scenario(radio, start, bus)
            elif "BURSTS" in os.environ:
                motion_bursts(radio, start)
            elif "LEGACY" in os.environ:
                radio.withdraw(OLD)
                with service(radio, start) as trial:
                    trial.choose(2)
                    trial.wait(lambda: trial.legacy or trial.issue)
                    assert trial.legacy and not radio.status(PAD)["bonded"]
                    while radio.status(PAD)["connected"]:
                        time.sleep(.02)
                    radio.advertise(PAD)
                    trial.send("confirm")
                    trial.open(0)
                    assert radio.status(PAD)["bonded"]
                    print("Legacy peer required an explicit choice")
                    trial.close()
            else:
                trials(radio, start, "SKIP_LISTEN" not in os.environ)
        finally:
            radio.stop()


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    try:
        local(sys.argv[1])
    except Exception as failure:
        import traceback
        print("Lab stopped", type(failure).__name__,
              [i.lineno for i in traceback.extract_tb(failure.__traceback__) if i.filename == __file__])
        raise SystemExit(1) from None
