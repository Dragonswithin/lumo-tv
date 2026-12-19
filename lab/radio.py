# SPDX-License-Identifier: GPL-2.0-or-later
"""Two software LE controllers on one in-memory Bumble link. No host HCI."""

import asyncio
import socket
import threading
import uuid
from concurrent.futures import Future

from bumble import controller, device, hci, keys, l2cap, link
from bumble.transport.common import PacketParser

SERVICE = uuid.UUID("11ff7c4e-f298-4797-8ef8-142ae9576cd3").bytes[::-1]


def service(data):
    while data:
        length = data[0]
        if length < 1 or length >= len(data):
            return None
        field = data[1:1 + length]
        if length == 20 and field[:18] == b"\x21" + SERVICE + b"\x01":
            psm = int.from_bytes(field[18:], "little")
            if 0x80 <= psm <= 0xff:
                return psm
        data = data[length + 1:]
    return None


class Radio:
    def __init__(self, stack):
        self.uart, self.port = socket.socketpair()
        stack.callback(self.port.close)
        self.ready = Future()
        self.pumps = set()
        self.peer = None
        self.worker = threading.Thread(target=self.run, daemon=True)
        self.worker.start()
        stack.callback(self.worker.join, 3)
        self.ready.result(5)
        stack.callback(self.loop.call_soon_threadsafe, self.stop.set)

    def run(self):
        try:
            asyncio.run(self.serve())
        except Exception as exc:
            if not self.ready.done():
                self.ready.set_exception(exc)
            else:
                raise

    def on_packet(self, packet):
        self.writer.write(packet)

    async def serve(self):
        self.loop = asyncio.get_running_loop()
        self.stop = asyncio.Event()
        reader, self.writer = await asyncio.open_connection(sock=self.uart)
        air = link.LocalLink()
        tv = controller.Controller("Lumo TV", host_sink=self, link=air, public_address="02:4C:55:4D:4F:02")
        # LocalLink labels outbound LE ACL frames with random_address.
        # This virtual controller advertises only its public address.
        tv.random_address = tv.public_address
        parser = PacketParser(tv)
        mobile = controller.Controller("Phone", link=air, public_address="02:4C:55:4D:4F:03")
        self.phone = device.Device.with_hci("Lumo Remote", hci.Address("C0:4C:55:4D:4F:03"), mobile, mobile)
        self.phone.keystore = keys.MemoryKeyStore()
        await self.phone.power_on()
        self.ready.set_result(True)

        async def receive():
            while data := await reader.read(4096):
                parser.feed_data(data)

        task = asyncio.create_task(receive())
        try:
            await self.stop.wait()
        finally:
            task.cancel()
            self.writer.close()
            await asyncio.gather(task, return_exceptions=True)

    async def discover(self):
        found = self.loop.create_future()

        def report(advert):
            psm = service(advert.data_bytes)
            if psm is not None and advert.is_connectable and not found.done():
                found.set_result((advert.address, psm))

        self.phone.on("advertisement", report)
        try:
            await self.phone.start_scanning(active=False)
            address, self.psm = await asyncio.wait_for(found, 5)
        finally:
            self.phone.remove_listener("advertisement", report)
            await self.phone.stop_scanning()
        self.peer = await self.phone.connect(address, timeout=5)
        self.peer.on("disconnection", self.disconnected)

    def disconnected(self, _reason):
        self.peer = None

    async def open_channel(self):
        if self.peer is None:
            await self.discover()
        return await self.peer.create_l2cap_channel(l2cap.LeCreditBasedChannelSpec(psm=self.psm, mtu=672, mps=128))

    def call(self, coroutine, timeout=12):
        result = asyncio.run_coroutine_threadsafe(coroutine, self.loop)
        try:
            return result.result(timeout)
        except BaseException:
            result.cancel()
            raise

    async def bridge(self, remote):
        channel = await self.open_channel()
        reader, writer = await asyncio.open_connection(sock=remote)
        channel.sink = writer.write
        closed = asyncio.Event()

        def finish():
            closed.set()
            writer.close()

        channel.on("close", finish)

        async def pump():
            try:
                while data := await reader.read(4096):
                    if channel.state != channel.State.CONNECTED:
                        break
                    channel.write(data)
                    await channel.drain()
            finally:
                # The TV closes each HTTP/1.1 connection after close_notify.
                # Let its L2CAP close handshake finish before asking again.
                writer.close()
                try:
                    await asyncio.wait_for(closed.wait(), 1)
                except TimeoutError:
                    if channel.state == channel.State.CONNECTED:
                        await asyncio.wait_for(channel.disconnect(), 2)

        task = asyncio.create_task(pump())
        self.pumps.add(task)
        task.add_done_callback(self.pumps.discard)

    def connect(self):
        # socketpair adapts the SSL client's byte stream to LE SDUs. Both
        # sockets are AF_UNIX. All TV traffic still crosses the LE link.
        local, remote = socket.socketpair()
        try:
            self.call(self.bridge(remote))
        except BaseException:
            local.close()
            remote.close()
            raise
        return local
