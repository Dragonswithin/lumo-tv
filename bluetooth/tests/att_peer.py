# SPDX-License-Identifier: GPL-2.0-or-later
"""Virtual HID peripheral discovering its central, with concurrent input."""
import asyncio
import logging
import sys
import threading
import time
import traceback

from bumble import att, gatt
from virtual import BAD, BUNDLE, MOUSE, OLD, local, service

REPORTS = 125


async def discover(conn):
    """Every pass sends actual requests, even if the client has cached GAP."""
    assert conn.encryption
    client = conn.gatt_client

    async def primary(start):
        return await client.send_request(att.ATT_Read_By_Group_Type_Request(
            starting_handle=start, ending_handle=0xffff,
            attribute_group_type=gatt.GATT_PRIMARY_SERVICE_ATTRIBUTE_TYPE))

    reply = await primary(1)
    assert isinstance(reply, att.ATT_Read_By_Group_Type_Response)
    assert reply.length == 6 and len(reply.attribute_data_list) == 6
    (first, last, uuid), = reply.attributes
    assert uuid == b"\x00\x18" and 1 <= first <= last - 2

    # TrouBLE uses FFFF for the final group. In that case explicitly
    # look again after the sole service declaration to exercise the end reply.
    more = last + 1 if last < 0xffff else first + 1
    end = await primary(more)
    assert isinstance(end, att.ATT_Error_Response)
    assert end.request_opcode_in_error == 0x10
    assert end.attribute_handle_in_error == more
    assert end.error_code == att.ATT_ATTRIBUTE_NOT_FOUND_ERROR

    chars = await client.send_request(att.ATT_Read_By_Type_Request(
        starting_handle=first, ending_handle=last,
        attribute_type=gatt.GATT_CHARACTERISTIC_ATTRIBUTE_TYPE))
    assert isinstance(chars, att.ATT_Read_By_Type_Response)
    (declaration, value), = [(h, v) for h, v in chars.attributes if v[3:] == b"\x00\x2a"]
    assert value[0] == 2  # read only
    handle = int.from_bytes(value[1:3], "little")
    assert first < declaration < handle <= last
    assert await client.read_value(handle) == b"Lumo TV"
    assert conn.encryption


async def early(lab, ready):
    encrypted = asyncio.get_running_loop().create_future()

    def connected(conn):
        def changed():
            if conn.encryption and not encrypted.done():
                encrypted.set_result(conn)
        conn.on(conn.EVENT_CONNECTION_ENCRYPTION_CHANGE, changed)
        changed()

    lab.devices[MOUSE].once("connection", connected)
    ready.set()
    conn = await asyncio.wait_for(encrypted, 16)
    assert not lab.status(MOUSE)["subscribed"]
    # Model the peer's ATT deadline with a short virtual test bound.
    # An unanswered request costs the link, even while HID is healthy.
    try:
        await asyncio.wait_for(discover(conn), 3)
    except asyncio.TimeoutError:
        await conn.disconnect()
        print("Peer disconnected after unanswered discovery")
        raise
    return conn


async def stream(lab, conn):
    assert list(lab.devices[MOUSE].connections.values()) == [conn]
    loop = asyncio.get_running_loop()
    first = loop.time()
    pending = None
    try:
        for n in range(REPORTS):
            await asyncio.sleep(max(0, first + n / 125 - loop.time()))
            if n == 16:
                pending = asyncio.create_task(discover(conn))
                await asyncio.sleep(0)
                assert isinstance(conn.gatt_client.pending_request,
                                  att.ATT_Read_By_Group_Type_Request)
            await lab._notify(MOUSE, bytes([0, 1, 0, 0]))
            if n == 17:
                await lab.set_battery(MOUSE, 42)
        assert pending.done()
        await pending
        assert list(lab.devices[MOUSE].connections.values()) == [conn]
    finally:
        if pending is not None:
            pending.cancel()
            await asyncio.gather(pending, return_exceptions=True)


def scenario(radio, start, bus):
    for name in (*BUNDLE, OLD, BAD):
        if name != MOUSE:
            radio.withdraw(name)

    ready = threading.Event()
    job = asyncio.run_coroutine_threadsafe(early(radio.lab, ready), radio.loop)
    assert ready.wait(2)
    with service(radio, start) as trial:
        trial.choose(1)
        conn = job.result(timeout=10)
        trial.open(0)
        assert not trial.issue and trial.device(0)[2] != 42
        print("GAP discovery, end error and read-only name after encryption passed")
        job = asyncio.run_coroutine_threadsafe(stream(radio.lab, conn), radio.loop)
        reports = travel = 0
        deadline = time.monotonic() + 5
        while reports < REPORTS or travel < REPORTS or trial.device(0)[2] != 42:
            if job.done():
                job.result()
            line = trial.take(deadline)
            if line.startswith("count "):
                reports = int(line.split()[1])
            elif line.startswith("motion "):
                _, slot, dx, dy = line.split()
                assert slot == "0" and dy == "0" and int(dx) > 0
                travel += int(dx)
            assert not trial.issue and trial.device(0)[1] == 2
        job.result(timeout=2)
        assert reports == travel == REPORTS
        state = radio.status(MOUSE)
        assert all(state[k] for k in ("encrypted", "subscribed", "bonded", "connected"))
        assert state["peak_links_per_minute"] == 1
        trial.close()
        print("Repeated discovery during input, battery and clean exit passed, reports", reports)


if __name__ == "__main__":
    logging.disable(logging.CRITICAL)
    try:
        if not __debug__:
            raise RuntimeError
        local(sys.argv[1], scenario)
    except Exception as error:
        print("ATT lab stopped", type(error).__name__,
              [i.lineno for i in traceback.extract_tb(error.__traceback__) if i.filename == __file__])
        raise SystemExit(1) from None
