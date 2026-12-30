# SPDX-License-Identifier: GPL-2.0-or-later
"""E5 controller and virtual peers only. No hardware, identities or packet logs."""
import asyncio
import contextlib
import logging
from pathlib import Path
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import time
import uuid

from bumble import core, device, hci, l2cap, smp
from hid_lab import virtual_device
from virtual import BAD, BUNDLE, KEY, MOUSE, OLD, local, service

INPUT, PHONE, AWAKE = 1, 2, 4
BEACON = bytes([2, 1, 6, 17, 7]) + uuid.UUID("64b0f7d5-93a2-42e0-90e9-3b7d89898a3a").bytes[::-1]


def until(check, seconds=6):
    end = time.monotonic() + seconds
    while not check():
        if time.monotonic() >= end:
            raise TimeoutError
        time.sleep(.02)


class Stream:
    def __init__(self, sock):
        self.socket = sock
        sock.settimeout(5)

    def write(self, kind, channel=0, payload=b""):
        self.socket.sendall(struct.pack(">cIH", kind, channel, len(payload)) + payload)

    def mode(self, flags):
        self.write(b"M", payload=bytes([flags]))

    def exact(self, size):
        data = b""
        while len(data) < size:
            more = self.socket.recv(size - len(data))
            if not more:
                raise EOFError
            data += more
        return data

    def frame(self, expect, channel=None):
        op, serial, n = struct.unpack(">cIH", self.exact(7))
        assert op == expect and n <= 512 and (channel is None or serial == channel)
        return serial, self.exact(n)


class Mobile:
    def __init__(self, air):
        self.stack = contextlib.AsyncExitStack()
        self.air = air
        self.conn = None

    async def connect(self, addr):
        self.device = await virtual_device(self.air, 45, self.stack)
        self.conn = await self.device.connect(hci.Address(addr[::-1]), timeout=5)
        assert not self.conn.encryption

    async def discovery(self):
        peer = device.Peer(self.conn)
        mtu = await peer.request_mtu(247)
        assert 23 <= mtu <= 247
        assert not await peer.discover_services()
        try:
            await self.conn.pair()
        except core.ProtocolError as reason:
            assert reason.error_namespace == "smp"
            assert reason.error_code == smp.ErrorCode.PAIRING_NOT_SUPPORTED
        else:
            raise AssertionError
        assert not self.conn.encryption and not await peer.discover_services()

    async def open(self):
        self.ch = await self.conn.create_l2cap_channel(
            l2cap.LeCreditBasedChannelSpec(psm=129, mtu=512, mps=128))
        assert 23 <= self.ch.peer_mtu <= 512
        self.inbox = asyncio.Queue()
        self.ch.sink = self.inbox.put_nowait
        self.closed = asyncio.Event()
        self.ch.on("close", self.closed.set)

    async def send(self, data):
        self.ch.write(data)
        await self.ch.drain()

    async def take(self, size):
        data = b""
        while len(data) < size:
            data += await self.inbox.get()
        return data


def exchange(wire, client, call, serial):
    # A new, short-lived localhost certificate trusted only in this lab.
    with tempfile.TemporaryDirectory() as directory:
        cert, key = (str(Path(directory) / name) for name in ("crt", "key"))
        subprocess.run(["openssl", "req", "-new", "-x509", "-nodes", "-newkey",
                        "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-days", "1",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost",
                        "-keyout", key, "-out", cert], check=True, capture_output=True)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        monitor = ssl.create_default_context(cafile=cert)
    incoming, outgoing, reply, result = (ssl.MemoryBIO() for _ in range(4))
    app = monitor.wrap_bio(reply, outgoing, server_hostname="localhost")
    server = context.wrap_bio(incoming, result, server_side=True)

    def move():
        if outgoing.pending:
            data = outgoing.read()
            call(client.send(data))
            n = 0
            while n < len(data):
                _, part = wire.frame(b"D", serial)
                assert part and data[n:n+len(part)] == part
                n += incoming.write(part)
        if result.pending:
            response = result.read()
            for offset in range(0, len(response), 512):
                wire.write(b"D", serial, response[offset:offset+512])
            actual = call(client.take(len(response)))
            assert actual == response
            reply.write(actual)

    ready = set()
    for _ in range(8):
        for endpoint in (app, server):
            try:
                endpoint.do_handshake()
                ready.add(endpoint)
            except ssl.SSLWantReadError:
                pass
            move()
        if len(ready) == 2:
            break
    assert len(ready) == 2 and not client.conn.encryption
    request = bytes(range(256)) * 16
    app.write(request)
    move()
    assert server.read(8192) == request
    server.write(request[::-1])
    move()
    assert app.read(8192) == request[::-1]


def refuse_overlap(bus, tv):
    # Mirrors controllers that accept both parameter settings but reject
    # the second enable. Keep the actual controller active on every other
    # command, including both cancellation acknowledgements.
    take = bus.take
    refused = []

    def check(epoch):
        packet = take(epoch)
        if packet[:1] == b"\x01" and packet[2] == 0x20 and packet[4:5] == b"\x01":
            op = packet[1]
            if ((op == 10 and tv.le_scan_enable)
                    or (op == 12 and tv.le_legacy_advertiser.enabled)):
                refused.append(op)
                bus.send(epoch, bytes([4, 14, 4, 1, op, 32, 12]))
                return b""
        return packet

    bus.take = check
    return refused


def early_request(bus):
    # Model separate USB bulk and interrupt readers. The 21-byte LE event
    # needs two interrupt reads and can finish after the first request.
    send = bus.send
    pending = []
    delivered = []

    def swap(epoch, packet):
        if packet[:5] == bytes([4, 62, 19, 1, 0]) and packet[7] == 1:
            pending.append(packet)
            return True
        if pending and packet[0] == 2:
            delivered.append(True)
            assert send(epoch, packet)
            return send(epoch, pending.pop())
        return send(epoch, packet)

    bus.send = swap
    return delivered


def timing(bus):
    """Timestamp transitions at the virtual USB boundary. No payloads."""
    start = time.monotonic()
    send, take = bus.send, bus.take

    def mark(step):
        print("Link", round(time.monotonic() - start, 3), step)

    def signal(packet, code):
        return (len(packet) >= 13 and packet[0] == 2 and packet[2] & 48 != 16
                and packet[7:9] == bytes((5, 0)) and packet[9] == code)

    def incoming(epoch, packet):
        if packet[:2] == bytes((4, 62)) and packet[3] == 1:
            mark("connected")
        elif packet[:2] == bytes((4, 5)):
            mark("disconnect complete")
        elif signal(packet, 20):
            mark("channel request")
        elif signal(packet, 7):
            mark("channel close reply")
        return send(epoch, packet)

    def outgoing(epoch):
        packet = take(epoch)
        if signal(packet, 21):
            mark("channel answer")
        return packet

    bus.send, bus.take = incoming, outgoing


def limits(air, tv, address, call, wire):
    # Simulate only the service's one bit on the private wire. The
    # integrated guest runs the real five-second TLS and token checks.
    for stage in ("silent", "channel", "tls"):
        began = time.monotonic()
        stranger = Mobile(air)
        try:
            call(stranger.connect(address))
            if stage != "silent":
                call(stranger.open())
                serial, _ = wire.frame(b"O")
                if stage == "tls":
                    exchange(wire, stranger, call, serial)
                else:
                    time.sleep(5)
                wire.write(b"C", serial)
                wire.frame(b"C", serial)
            until(lambda: not tv.le_connections and tv.le_legacy_advertiser.enabled, 9)
        finally:
            call(stranger.stack.aclose())
        phone = Mobile(air)
        try:
            call(phone.connect(address))
            call(phone.open())
            serial, _ = wire.frame(b"O")
            exchange(wire, phone, call, serial)
            wire.write(b"R", serial)
            elapsed = time.monotonic() - began
            assert elapsed < 10
            print(stage, "to recognized phone", round(elapsed, 3), "seconds")
            wire.write(b"C", serial)
            wire.frame(b"C", serial)
            call(phone.closed.wait())
            if stage == "tls":
                until(lambda: not tv.le_connections, 9)
            else:
                call(phone.conn.disconnect())
            until(lambda: not tv.le_connections and tv.le_legacy_advertiser.enabled)
        finally:
            call(phone.stack.aclose())
    until(lambda: tv.le_legacy_advertiser.advertising_interval_min == 400, 32)
    print("Awake beacon 250 ms")


def switches(bus, air, trial, tv, address, call, wire):
    """Phone control goes off between the commands that begin advertising, after a phone has gone."""
    take = bus.take
    armed = threading.Event()

    def outgoing(epoch):
        packet = take(epoch)
        if packet[:3] == bytes([1, 6, 32]) and armed.is_set():
            # The service hears Off before it gets the answer to this command.
            armed.clear()
            wire.mode(AWAKE)
            time.sleep(.01)
        return packet

    bus.take = outgoing
    for i in range(20):
        phone = Mobile(air)
        try:
            call(phone.connect(address))
            call(phone.open())
            serial, _ = wire.frame(b"O")
            armed.set()
            wire.write(b"C", serial)
            wire.frame(b"C", serial)
            until(lambda: not armed.is_set())
        finally:
            call(phone.stack.aclose())
        time.sleep(.03)
        if trial.process.poll() is not None:
            raise AssertionError(f"The service ended at switch {i + 1}")
        assert not tv.le_legacy_advertiser.enabled
        wire.mode(PHONE | AWAKE)
        assert wire.frame(b"A", 0)[1] == address
        assert tv.le_legacy_advertiser.enabled
    print("Off between the advertising commands 20 times, the service goes on")


def reopen(phone, address, call, wire):
    call(phone.connect(address))
    call(phone.open())
    serial, _ = wire.frame(b"O")
    for i in range(200):
        wire.write(b"R", serial)
        # Read a complete answer so recognition cannot be overtaken by
        # the phone closing its end. Never retry a refused open.
        wire.write(b"D", serial, b"x")
        assert call(phone.take(1)) == b"x"
        if i % 2:
            call(phone.ch.disconnect())
        else:
            wire.write(b"C", serial)
            call(phone.closed.wait())
        call(phone.open())
        wire.frame(b"C", serial)
        newer, _ = wire.frame(b"O")
        assert newer == serial + 1
        serial = newer
    print("200 immediate reopens on one link, zero retries or refusals")


def preferences(bus, phone, address, call, wire):
    """Replay a 48.75 ms link with the short 420 ms timeout."""
    send, take = bus.send, bus.take
    handle = None
    requested = []

    def incoming(epoch, packet):
        nonlocal handle
        if packet[:5] == bytes([4, 62, 19, 1, 0]) and packet[7] == 1:
            handle = packet[5:7]
            packet = packet[:15] + struct.pack("<HHH", 39, 0, 42) + packet[21:]
        return send(epoch, packet)

    def outgoing(epoch):
        packet = take(epoch)
        if packet[:3] == bytes([1, 19, 32]) and packet[4:6] == handle:
            requested.append(struct.unpack_from("<4H", packet, 6))
            send(epoch, bytes([4, 15, 4, 12, 1, 19, 32]))
            return b""
        if (len(packet) >= 21 and packet[0] == 2 and packet[2] & 48 != 16
                and packet[7:10] == bytes((5, 0, 18))):
            requested.append(struct.unpack_from("<4H", packet, 13))
            # L2CAP rejection, with the same identifier.
            ident = packet[10]
            h, = struct.unpack("<H", handle)
            send(epoch, b"\x04\x13\x05\x01" + struct.pack("<HH", h, 1))
            send(epoch, b"\x02" + struct.pack("<4HBBHH", h | 0x2000, 10, 6, 5, 19, ident, 2, 1))
            return b""
        return packet

    bus.send, bus.take = incoming, outgoing
    call(phone.connect(address))
    call(phone.discovery())
    call(phone.open())
    serial, _ = wire.frame(b"O")
    exchange(wire, phone, call, serial)
    wire.write(b"R", serial)
    wire.write(b"C", serial)
    wire.frame(b"C", serial)
    call(phone.closed.wait())
    call(phone.conn.disconnect())
    assert requested == [(12, 24, 0, 400)]
    print("One 15–30 ms request, latency 0, timeout 4 s, TLS usable after refusal")


def departures(radio, bus, trial, air, tv, address, call, wire):
    """A phone out of range, with the mouse still in use."""
    trial.choose(1)
    trial.open(0)
    send, take = bus.send, bus.take
    handle = None
    delayed = 0
    asked = 0

    def incoming(epoch, packet):
        nonlocal handle, delayed
        if packet[:5] == bytes([4, 62, 19, 1, 0]) and packet[7] == 1:
            handle = packet[5:7]
            packet = packet[:19] + struct.pack("<H", seconds * 100) + packet[21:]
        elif packet[:4] == bytes([4, 5, 4, 0]) and packet[4:6] == handle:
            delayed += 1
            radio.loop.call_later(seconds, send, epoch, bytes(packet))
            return True
        return send(epoch, packet)

    def outgoing(epoch):
        nonlocal asked
        packet = take(epoch)
        if packet[:3] == bytes([1, 19, 32]) and packet[4:6] == handle:
            # The central keeps its old timeout. A refusal is final.
            asked += 1
            send(epoch, bytes([4, 15, 4, 12, 1, 19, 32]))
            return b""
        if (len(packet) >= 21 and packet[0] == 2 and packet[2] & 48 != 16
                and packet[7:10] == bytes((5, 0, 18))):
            # Keep the original parameters on the signalling path too.
            asked += 1
            return b""
        return packet

    bus.send, bus.take = incoming, outgoing
    done = threading.Event()

    async def moving():
        began = time.monotonic()
        sent = 0
        while not done.is_set():
            await radio.lab._notify(MOUSE, bytes((0, 1, 0, 0)))
            sent += 1
            await asyncio.sleep(max(0, began + sent / 125 - time.monotonic()))
        return sent

    reports = travel = 0

    def collect():
        nonlocal reports, travel
        try:
            while True:
                line = trial.take(time.monotonic() + 2)
                if line.startswith("count "):
                    reports = int(line.split()[1])
                elif line.startswith("motion "):
                    travel += sum(abs(int(n)) for n in line.split()[2:])
        except (TimeoutError, EOFError):
            pass

    reader = threading.Thread(target=collect, daemon=True)
    reader.start()
    job = asyncio.run_coroutine_threadsafe(moving(), radio.loop)
    try:
        for seconds in (5, 20):
            for _ in range(3):
                phone = Mobile(air)
                try:
                    call(phone.connect(address))
                    call(phone.open())
                    serial, _ = wire.frame(b"O")
                    # Exercise refusal before ending the session. A close
                    # racing the feature read can cancel the request itself.
                    until(lambda: asked == delayed + 1, 1)
                    start = time.monotonic()
                    wire.write(b"C", serial)
                    wire.frame(b"C", serial)
                    until(lambda: tv.le_legacy_advertiser.enabled, seconds + 4)
                    elapsed = time.monotonic() - start
                    print("Timeout", seconds, "slot free after", round(elapsed, 3))
                    assert seconds <= elapsed < seconds + 4
                    assert len(tv.le_connections) == 1 and trial.process.poll() is None
                finally:
                    call(phone.stack.aclose())
    finally:
        done.set()
    sent = job.result(timeout=2)
    until(lambda: reports == travel == sent, 2)
    print("Mouse at 125 Hz, sent, received, travel", sent, reports, travel)
    print("Delayed confirmations and timing requests", delayed, asked)
    assert delayed == asked == 6
    reader.join(3)
    assert not reader.is_alive()


def scenario(radio, start, bus):
    def call(task):
        return asyncio.run_coroutine_threadsafe(task, radio.loop).result(timeout=9)

    air = radio.lab.devices[KEY].host.controller.link
    tv = next(c for c in air.controllers if hasattr(c, "transfer"))
    advert = tv.le_legacy_advertiser
    split = sys.argv[2:] in (["--scan-first"], ["--advertise-first"])
    first = sys.argv[2:] == ["--scan-first"]
    if split:
        refused = refuse_overlap(bus, tv)
    radio.withdraw(OLD)
    radio.withdraw(BAD)
    mobile = Mobile(air)
    try:
        with contextlib.ExitStack() as stack:
            left, right = (stack.enter_context(s) for s in socket.socketpair())
            wire = Stream(left)
            trial = stack.enter_context(service(radio, lambda passive: start(passive, right)))
            right.close()
            trial.take(time.monotonic() + 5)
            wire.mode(INPUT | AWAKE)
            time.sleep(.15)
            assert bus.advertising == 0 and not advert.enabled
            if first:
                trial.send("search")
                trial.wait(lambda: trial.search and trial.visible(0) is not None)
            wire.mode(INPUT | PHONE | AWAKE)
            _, address = wire.frame(b"A", 0)
            assert len(address) == 6 and address[0] >> 6 == 3
            assert advert.enabled and advert.advertising_data == BEACON
            assert not advert.scan_response_data and advert.advertising_interval_min == 160
            print("Only the service is advertised, no advertising while off")
            if sys.argv[2:] == ["--limits"]:
                timing(bus)
                limits(air, tv, address, call, wire)
                trial.close()
                return
            if sys.argv[2:] == ["--switches"]:
                switches(bus, air, trial, tv, address, call, wire)
                trial.close()
                return
            if sys.argv[2:] == ["--reopen"]:
                reopen(mobile, address, call, wire)
                trial.close()
                return
            if sys.argv[2:] == ["--preferences"]:
                preferences(bus, mobile, address, call, wire)
                trial.close()
                return
            if sys.argv[2:] == ["--departures"]:
                departures(radio, bus, trial, air, tv, address, call, wire)
                trial.close()
                return
            if split:
                if not first:
                    trial.send("search")
                until(lambda: tv.le_scan_enable and not advert.enabled)
                until(lambda: advert.enabled and not tv.le_scan_enable)
                assert refused == [10 if first else 12]
                trial.wait(lambda: trial.search and trial.visible(0) is not None)
                trial.send("cancel")
                trial.wait(lambda: not trial.search)
                print("Discovery alternates on one controller refusal")
            for i, name in enumerate(BUNDLE):
                try:
                    trial.choose(i)
                except TimeoutError:
                    print("Search timeout. Active links and roles", len(tv.le_connections),
                          tv.le_scan_enable, advert.enabled, trial.search, trial.issue)
                    raise
                trial.open(i)
                assert all(radio.status(name)[s] for s in ("subscribed", "bonded", "encrypted"))
            assert trial.prompts == 1
            until(lambda: advert.enabled)
            if first:
                early = early_request(bus)
            call(mobile.connect(address))
            call(mobile.open())
            serial, _ = wire.frame(b"O")
            assert serial > 0 and len(tv.le_connections) == 4
            assert not first or early == [True]
            assert not advert.enabled and not mobile.conn.encryption
            print("Three encrypted HID links and one unpaired phone channel")
            exchange(wire, mobile, call, serial)
            radio.press(MOUSE)
            trial.event("motion")
            radio.release(MOUSE)
            assert int(trial.event("count").split()[1]) > 0
            if split:
                assert len(refused) == 1
                trial.close()
                assert not advert.enabled and not tv.le_scan_enable
                print("Four simultaneous links after fallback, TLS exchange and clean exit")
                return
            wire.write(b"R", serial)
            wire.write(b"C", serial)
            wire.frame(b"C", serial)
            call(mobile.closed.wait())
            call(mobile.open())
            newer, _ = wire.frame(b"O")
            assert newer > serial
            if split:
                assert len(refused) == 1
                trial.close()
                assert not advert.enabled and not tv.le_scan_enable
                print("Four simultaneous links after fallback, TLS exchange and clean exit")
                return
            wire.write(b"C", serial)
            wire.write(b"R", serial)
            wire.write(b"D", serial, b"stale")
            exchange(wire, mobile, call, newer)
            wire.write(b"R", newer)
            print("Two TLS handshakes, bidirectional records, stale channel ignored")
            call(mobile.discovery())
            print("ATT exchange and empty discovery, SMP Pairing Not Supported")
            time.sleep(61)
            assert not mobile.closed.is_set() and len(tv.le_connections) == 4
            exchange(wire, mobile, call, newer)
            print("Same phone channel and three HID links survived over one minute")
            wire.mode(PHONE | INPUT)
            until(lambda: len(tv.le_connections) == 1 and not tv.le_scan_enable)
            assert all(not radio.status(n)["connected"] for n in BUNDLE)
            exchange(wire, mobile, call, newer)
            wire.mode(AWAKE | PHONE)
            time.sleep(.2)
            assert not tv.le_scan_enable and not mobile.conn.encryption
            wire.mode(AWAKE)
            wire.frame(b"C", newer)
            until(lambda: not tv.le_connections and not advert.enabled)
            print("Asleep or input off, no scan, phone survives sleep and disconnects on off")
            wire.mode(PHONE)
            assert wire.frame(b"A", 0)[1] == address
            until(lambda: advert.enabled and advert.advertising_interval_min == 1600, 33)
            wire.mode(PHONE | AWAKE)
            until(lambda: advert.enabled and advert.advertising_interval_min == 160)
            trial.close()
            assert not advert.enabled and not tv.le_scan_enable
            print("Stable address, slow after 30 seconds, fast after panel change, clean exit")
    finally:
        call(mobile.stack.aclose())


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    try:
        local(sys.argv[1], scenario)
    except Exception as failure:
        import traceback
        print("Lab stopped", type(failure).__name__,
              [i.lineno for i in traceback.extract_tb(failure.__traceback__) if i.filename == __file__])
        raise SystemExit(1) from None
