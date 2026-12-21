# SPDX-License-Identifier: GPL-2.0-or-later
"""Three synthetic LE peripherals on an in-memory link. No physical HCI.

Shared by this accessory check and phone_lab.py. Each peripheral keeps its
bond in memory for the life of the process. The TV side uses the same store
unless a caller passes a durable one, as tv_restart.py does for a complete
virtual TV restart. Leaving a device's exit stack powers it off and removes
its controller from the shared link, so a rebuilt device can take the same
address.
"""
import asyncio
import json
import struct
import sys
from contextlib import AsyncExitStack
from dataclasses import dataclass

from bumble import att, controller, device, gatt, hci, keys, link, pairing


@dataclass(frozen=True)
class Fixture:
    name: str
    report_map: bytes
    neutral: bytes
    held: bytes
    match: str


# Original, deliberately small report maps for the three input-only fixtures.
# One report characteristic per service. Its reference supplies report ID 1.
FIXTURES = (
    Fixture("Keyboard", bytes.fromhex(
        "05 01 09 06 A1 01 85 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 "
        "75 08 95 01 81 01 19 00 29 65 15 00 25 65 95 06 81 00 C0"),
        bytes(8), bytes([2, 0, 4, 0, 0, 0, 0, 0]), "key"),
    Fixture("Mouse", bytes.fromhex(
        "05 01 09 02 A1 01 85 01 09 01 A1 00 05 09 19 01 29 03 15 00 25 01 75 01 "
        "95 03 81 02 75 05 95 01 81 01 05 01 09 30 09 31 09 38 15 81 25 7F 75 08 "
        "95 03 81 06 C0 C0"),
        bytes(4), struct.pack("<Bbbb", 1, 12, -7, -1), "pointer"),
    Fixture("Xbox-style pad", bytes.fromhex(
        "05 01 09 05 A1 01 85 01 09 30 09 31 09 33 09 34 15 00 27 FF FF 00 00 75 "
        "10 95 04 81 02 09 32 09 35 26 FF 03 95 02 81 02 09 39 15 01 25 08 75 08 "
        "95 01 81 42 05 09 19 01 29 11 15 00 25 01 75 01 95 11 81 02 75 07 95 01 "
        "81 01 C0"),
        struct.pack("<4H", *([32768]*4)) + bytes(8),
        struct.pack("<6HBHB", 12345, 54321, 0, 65535, 127, 1023, 3, 1, 0), "gamepad"),
)


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


async def virtual_device(air, index, stack, keystore=None):
    # Addresses exist only on this LocalLink. Bond storage dies with the
    # process unless the caller supplies a durable keystore.
    radio = controller.Controller("Lab", link=air,
                                  public_address=f"02:4C:55:4D:4F:{index:02X}")
    stack.callback(air.remove_controller, radio)
    dev = device.Device.with_hci("Lab", hci.Address(f"C0:4C:55:4D:4F:{index:02X}"),
                                 radio, radio)
    dev.keystore = keystore or keys.MemoryKeyStore()
    # Keep the same synthetic static identity for discovery and bonding.
    dev.pairing_config_factory = lambda _: pairing.PairingConfig(
        identity_address_type=pairing.PairingConfig.AddressType.RANDOM)
    await dev.power_on()
    stack.push_async_callback(dev.power_off)
    return dev


def hid_service(fixture):
    prop, perm = gatt.Characteristic.Properties, att.Attribute.Permissions
    read = perm.READABLE | perm.READ_REQUIRES_ENCRYPTION
    ref = gatt.Descriptor(gatt.GATT_REPORT_REFERENCE_DESCRIPTOR, read, b"\x01\x01")
    report = gatt.Characteristic(gatt.GATT_REPORT_CHARACTERISTIC, prop.READ | prop.NOTIFY,
                                 read, fixture.neutral, descriptors=[ref])
    service = gatt.Service(gatt.GATT_HUMAN_INTERFACE_DEVICE_SERVICE, [
        gatt.Characteristic(gatt.GATT_HID_INFORMATION_CHARACTERISTIC, prop.READ,
                            read, b"\x11\x01\x00\x02"),
        gatt.Characteristic(gatt.GATT_REPORT_MAP_CHARACTERISTIC, prop.READ,
                            read, fixture.report_map),
        gatt.Characteristic(gatt.GATT_HID_CONTROL_POINT_CHARACTERISTIC,
                            prop.WRITE_WITHOUT_RESPONSE, perm.WRITEABLE, b"\0"),
        report,
    ])
    return service, report


class Accessory:
    """One input-only peripheral that outlives any single TV connection."""

    def __init__(self, peripheral, fixture, report):
        self.peripheral, self.fixture, self.report = peripheral, fixture, report

    @classmethod
    async def create(cls, air, stack, i, fixture):
        peripheral = await virtual_device(air, i+11, stack)
        service, report = hid_service(fixture)
        peripheral.add_service(service)
        return cls(peripheral, fixture, report)

    async def connect(self, tv, stack, bonded=False):
        """Pair, or with bonded=True resume encryption from both stored bonds.

        The TV disconnects when stack closes. Returns the report sender.
        """
        peripheral, fixture, report = self.peripheral, self.fixture, self.report
        closed = asyncio.Event()

        def connected(conn):
            conn.on("disconnection", lambda _: closed.set())
            peripheral.remove_listener("connection", connected)

        peripheral.on("connection", connected)
        await peripheral.start_advertising()
        connection = await tv.connect(peripheral.random_address)

        async def disconnect():
            if connection in tv.connections.values():
                await connection.disconnect()
            await asyncio.wait_for(closed.wait(), 2)
            check(not peripheral.connections, "Peripheral did not disconnect")

        stack.push_async_callback(disconnect)
        await (connection.encrypt() if bonded else connection.pair())
        check(connection.encryption, "No encrypted test link")
        return await self.subscribe(connection, stack)

    async def subscribe(self, connection, stack):
        peripheral, fixture, report = self.peripheral, self.fixture, self.report
        peer = device.Peer(connection)
        await peer.discover_all()
        hid, = peer.get_services_by_uuid(gatt.GATT_HUMAN_INTERFACE_DEVICE_SERVICE)
        mapping, = hid.get_characteristics_by_uuid(gatt.GATT_REPORT_MAP_CHARACTERISTIC)
        check(await mapping.read_value() == fixture.report_map, "Unexpected HID map")
        source, = hid.get_characteristics_by_uuid(gatt.GATT_REPORT_CHARACTERISTIC)
        ref, = [d for d in source.descriptors if d.type == gatt.GATT_REPORT_REFERENCE_DESCRIPTOR]
        check(await ref.read_value() == b"\x01\x01", "Unexpected report ID/type")
        check(await source.read_value() == fixture.neutral, "Unexpected startup report")
        queue = asyncio.Queue()
        receive = queue.put_nowait
        await peer.subscribe(source, receive)

        async def unsubscribe():
            if connection in connection.device.connections.values():
                await peer.unsubscribe(source, receive)

        stack.push_async_callback(unsubscribe)

        async def send(payload):
            await peripheral.notify_subscribers(report, payload)
            result = await asyncio.wait_for(queue.get(), 2)
            check(queue.empty() and result == payload, "Extra or changed HID notification")
            return result

        return send


async def attach(air, tv, stack, i, fixture):
    accessory = await Accessory.create(air, stack, i, fixture)
    return await accessory.connect(tv, stack)


async def exercise(command):
    air = link.LocalLink()
    async with AsyncExitStack() as stack:
        tv = await virtual_device(air, 10, stack)
        async with AsyncExitStack() as sessions:
            channels = [await attach(air, tv, sessions, i, case)
                        for i, case in enumerate(FIXTURES)]
            check(len(tv.connections) == 3, "Expected all devices connected together")
            app = await asyncio.create_subprocess_exec(*command, stdin=asyncio.subprocess.PIPE,
                                                       stdout=asyncio.subprocess.PIPE)
            try:
                for i, (case, send) in enumerate(zip(FIXTURES, channels, strict=True)):
                    for value, expected in ((case.held, "filtered"), (case.neutral, "filtered"),
                                            (case.held, case.match)):
                        packet = await send(value)
                        row = json.dumps({"device": i, "data": list(packet)}).encode() + b"\n"
                        app.stdin.write(row)
                        await app.stdin.drain()
                        reply = (await app.stdout.readline()).decode().strip()
                        check(reply == expected, "App input mismatch")
                    print(case.name, "paired, notified and received by the test app")
                app.stdin.close()
                check(await app.wait() == 0, "Input consumer failed")
            finally:
                if app.returncode is None:
                    app.kill()
                    await app.wait()
        check(not tv.connections, "Virtual devices left connected")
    print("All three virtual links closed. No input was routed to Home.")


if __name__ == "__main__":
    asyncio.run(asyncio.wait_for(exercise(sys.argv[1:]), 30))
