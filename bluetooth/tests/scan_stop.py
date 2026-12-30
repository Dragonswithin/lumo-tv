# SPDX-License-Identifier: GPL-2.0-or-later
"""E5 scan stops with virtual.py's host bridge. Add --measure for the old worker."""
import argparse
from functools import partial
import logging
import time
import traceback
from struct import unpack_from

from virtual import MOUSE, local, service


def exercise(radio, start, bus, *, delay, reports=0, disallowed=False,
             passive=False, measure=False):
    # Keep the controller's state changes. Delay only the command
    # completions returning from the controller to the worker.
    read, write = bus.take, bus.send
    settings = None
    off, answers, zeros = [], [], []
    armed = fresh = False
    enabled = []
    sent = 0

    def read_command(epoch):
        nonlocal settings
        packet = read(epoch)
        if packet[:3] == b"\x01\x0b\x20":
            settings = unpack_from("<BHH", packet, 4)
        if armed and packet[:5] == b"\x01\x0c\x20\x02\0":
            off.append(time.monotonic())
        return packet

    def reply(epoch, packet):
        nonlocal sent
        # LE Set Scan Enable returns the same opcode for both On and Off.
        if packet[:3] != b"\x04\x0e\x04" or packet[4:6] != b"\x0c\x20":
            return write(epoch, packet)

        def deliver(times):
            times.append(time.monotonic())
            write(epoch, packet)

        if fresh:
            # A previous Off must not count as confirmation of a new On.
            radio.loop.call_later(.1, deliver, enabled)
            return True
        if not armed or not off:
            return write(epoch, packet)
        if len(off) == 1:
            # Valid, anonymous LE advertising reports already in flight.
            adv = bytes([4, 62, 12, 2, 1, 0, 0, *([0] * 6), 0, 200])
            for _ in range(reports):
                assert write(epoch, adv)
                sent += 1
        if delay is not None:
            if disallowed:
                packet = packet[:-1] + bytes([12])
            # Deliver the original late answer, then the retry's answer.
            when = off[0] + delay + .05 * (len(off) - 1)
            radio.loop.call_later(max(0, when - time.monotonic()), deliver, answers)
        return True

    bus.take, bus.send = read_command, reply
    with service(radio, start) as trial:
        if passive:
            trial.choose(1)
            trial.open(0)
            radio.withdraw(MOUSE, lost=True)
        else:
            trial.send("search")
        due = time.monotonic() + 6
        while trial.take(due) != ("listen 250" if passive else "listen 750"):
            pass
        assert settings == ((0, 192, 48) if passive else (1, 192, 144))
        # HCI's interval and window ticks are 625 us. Stop Search is
        # Cancel on the wire. Removing the only bond ends passive scanning.
        armed = True
        begin = time.monotonic()
        trial.send("remove 0" if passive else "cancel")
        end = begin + (4.9 if delay is None else delay + .45)
        eof = None
        while True:
            try:
                if trial.take(end) == "listen 0":
                    zeros.append(time.monotonic())
            except TimeoutError:
                break
            except EOFError:
                eof = time.monotonic()
                trial.process.wait(timeout=1)
                if delay is not None:
                    time.sleep(max(0, end - time.monotonic()))
                break
        exit_code = trial.process.poll()
        armed = False

        def ms(stamps):
            return [round(1000 * (t - begin)) for t in stamps]

        print("passive 30/120" if passive else "active 90/120",
              "disallowed" if disallowed else "delay", delay, "reports", sent,
              "ms off", ms(off), "reply attempts", ms(answers), "listen0", ms(zeros),
              "eof", ms([eof] if eof else []), "exit", exit_code, flush=True)
        assert sent == reports and off and len(answers) == (0 if delay is None else len(off))
        if not measure:
            assert len(off) == (2 if delay is None or delay > 2 else 1)
            if len(off) == 2:
                assert 1.95 <= off[1] - off[0] <= 2.4
            if delay is None:
                assert not zeros and eof and exit_code == 1
                assert 1.95 <= eof - off[1] <= 2.4
            else:
                assert len(zeros) == 1 and answers[0] <= zeros[0]
                assert eof is None and exit_code is None
        if exit_code is None:
            if delay is not None and delay > 2:
                fresh = True
                trial.send("search")
                assert trial.event("listen") == "listen 750"
                assert len(enabled) == 1 and enabled[0] <= time.monotonic()
                fresh = False
                trial.wait(lambda: trial.search and trial.visible(1) is not None, 4)
                trial.send("cancel")
                assert trial.event("listen") == "listen 0"
                print("Fresh search confirmed after late answers")
            trial.close()


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("bridge")
    args.add_argument("--measure", action="store_true")
    options = args.parse_args()
    try:
        for case in [dict(delay=1.9), dict(delay=2.5), dict(delay=None),
                     dict(delay=.2, reports=30), dict(delay=.1, disallowed=True),
                     dict(delay=1.9, passive=True)]:
            local(options.bridge, partial(exercise, measure=options.measure, **case))
    except Exception as error:
        print("Scan stop check stopped", type(error).__name__,
              [i.lineno for i in traceback.extract_tb(error.__traceback__) if i.filename == __file__])
        raise SystemExit(1) from None
