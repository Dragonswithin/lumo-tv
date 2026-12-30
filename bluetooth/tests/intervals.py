# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise both interval procedures on a synthetic mouse. No real transport."""
import asyncio
import logging
import queue
from struct import pack, unpack_from
import sys
import time

from virtual import BAD, BUNDLE, MOUSE, OLD, local, service


def intervals(radio, start, bus):
    for name in (*BUNDLE, OLD, BAD):
        if name != MOUSE:
            radio.withdraw(name)

    # Retain only preferences and response codes. Simulate the controller
    # completions and peer requests that the E5 peripherals do not generate.
    messages = queue.Queue()
    receive = bus.take
    activity = 0

    def inspect(epoch):
        nonlocal activity
        packet = receive(epoch)
        activity += bool(packet)
        if packet[:3] == b"\x01\x0d\x20":
            messages.put(("initial", *unpack_from("<4H", packet, 17)))
        elif packet[:3] == b"\x01\x13\x20":
            messages.put(("update", *unpack_from("<4H", packet, 6)))
        elif packet[:3] in (b"\x01\x20\x20", b"\x01\x21\x20"):
            bus.send(epoch, b"\x04\x0e\x06\x01" + packet[1:3] + b"\0" + packet[4:6])
            if packet[1] == 0x20:
                messages.put(("allow", *unpack_from("<4H", packet, 6)))
            else:
                messages.put(("refuse", packet[6]))
            return b""
        elif packet[:1] == b"\x02" and packet[7:10] == b"\x05\0\x13":
            handle = unpack_from("<H", packet, 1)[0] & 0xfff
            bus.send(epoch, b"\x04\x13\x05\x01" + pack("<HH", handle, 1))
            messages.put(("signal", packet[10], unpack_from("<H", packet, 13)[0]))
            return b""
        return packet

    def expect(*value):
        assert messages.get(timeout=3) == value

    bus.take = inspect
    with service(radio, start) as trial:
        trial.choose(1)
        trial.open(0)
        expect("initial", 12, 12, 0, 400)
        expect("update", 9, 12, 0, 400)
        air = radio.lab.devices[MOUSE].host.controller.link
        tv = next(c for c in air.controllers if hasattr(c, "transfer"))
        handle = next(iter(tv.le_connections.values())).handle

        def exchange(identifier, params, selected):
            fields = pack("<4H", *params)
            bus.send(0, b"\x02" + pack("<4HBBH", handle | 0x2000, 16, 12, 5,
                                       0x12, identifier, 8) + fields)
            if selected:
                expect("update", *selected)
            expect("signal", identifier, 0 if selected else 1)
            bus.send(0, b"\x04\x3e\x0b\x06" + pack("<H", handle) + fields)
            if selected:
                expect("allow", *selected)
            else:
                expect("refuse", 0x3b)  # Unacceptable Connection Parameters

        # Intervals in 1.25 ms units. Preserve the peer's timeout and latency.
        exchange(67, (12, 24, 44, 400), (12, 24, 44, 400))
        exchange(68, (6, 12, 0, 400), (9, 12, 0, 400))
        exchange(69, (24, 80, 0, 400), (24, 40, 0, 400))
        exchange(70, (24, 80, 44, 450), None)
        exchange(71, (24, 80, 44, 451), (24, 40, 44, 451))
        exchange(72, (9, 24, 45, 400), None)
        exchange(73, (41, 80, 0, 400), None)
        exchange(74, (5, 24, 0, 400), None)
        for identifier in range(75, 85):
            exchange(identifier, (6, 6, 0, 400), None)

        # Repeated refusals must leave this same encrypted link usable,
        # without any request from the worker to negotiate again.
        job = radio.lab._notify(MOUSE, bytes([0, 1, 0, 0]))
        asyncio.run_coroutine_threadsafe(job, radio.loop).result(timeout=2)
        trial.event("motion")
        time.sleep(.15)
        before = activity
        time.sleep(1)
        assert activity == before
        assert radio.status(MOUSE)["subscribed"] and radio.status(MOUSE)["encrypted"]
        assert messages.empty()
        trial.close()
    assert messages.empty()
    print("HID interval overlap, 18 L2CAP and 18 LL replies, delivery and idle passed")


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    try:
        local(sys.argv[1], intervals)
    except Exception as failure:
        import traceback
        print("Interval check stopped", type(failure).__name__,
              [i.lineno for i in traceback.extract_tb(failure.__traceback__) if i.filename == __file__])
        raise SystemExit(1) from None
