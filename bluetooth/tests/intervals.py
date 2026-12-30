# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise both interval procedures on a synthetic mouse. No real transport."""
import logging
import queue
from struct import pack, unpack_from
import sys

from virtual import BAD, BUNDLE, MOUSE, OLD, local, service


def intervals(radio, start, bus):
    for name in (*BUNDLE, OLD, BAD):
        if name != MOUSE:
            radio.withdraw(name)

    # Retain only preferences and response codes. Simulate the controller
    # completions and peer requests that the E5 peripherals do not generate.
    messages = queue.Queue()
    receive = bus.take

    def inspect(epoch):
        packet = receive(epoch)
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

        for identifier, params, accept in (
            (67, (12, 24, 44, 400), True),
            (68, (6, 6, 0, 400), False),
            (69, (9, 40, 44, 450), False),
            (70, (9, 40, 44, 451), True),
            (71, (9, 24, 45, 400), False),
        ):
            fields = pack("<4H", *params)
            bus.send(0, b"\x02" + pack("<4HBBH", handle | 0x2000, 16, 12, 5,
                                       0x12, identifier, 8) + fields)
            if accept:
                expect("update", *params)
            expect("signal", identifier, 0 if accept else 1)
            bus.send(0, b"\x04\x3e\x0b\x06" + pack("<H", handle) + fields)
            if accept:
                expect("allow", *params)
            else:
                expect("refuse", 0x3b)  # Unacceptable Connection Parameters
        trial.close()
    assert messages.empty()
    print("HID initial interval, preference, five L2CAP and five LL replies passed")


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    try:
        local(sys.argv[1], intervals)
    except Exception as failure:
        import traceback
        print("Interval check stopped", type(failure).__name__,
              [i.lineno for i in traceback.extract_tb(failure.__traceback__) if i.filename == __file__])
        raise SystemExit(1) from None
