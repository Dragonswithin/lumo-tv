# SPDX-License-Identifier: GPL-2.0-or-later
"""Virtual Lumo phone, TV and accessories. No host Bluetooth or network socket."""
import asyncio
import contextlib
import json
import os
from pathlib import Path
import socket
import sys
from types import SimpleNamespace

from bumble import l2cap, link

from hid_lab import FIXTURES, attach, check, virtual_device
from lab import CODES, press

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lab"))
from phone import Declined, Phone
from radio import Radio, SERVICE


class Cable(Radio):
    """Reuse the virtual handset's LE discovery, channel and socket code.

    Both HCI controllers are in this asyncio loop. The other lab uses a
    controller in a separate Linux guest, so its UART is unnecessary here.
    """
    def __init__(self, mobile, path):
        self.loop = asyncio.get_running_loop()
        self.phone = mobile
        self.path = path
        self.peer = None
        self.pumps = set()
        self.serving = []
        self.channels = 0
        self.opened = []

    def observe(self, channel):
        closed = asyncio.Event()
        self.opened.append((channel, closed))
        channel.on("close", closed.set)

    async def open_channel(self):
        # A client may issue its next request immediately after reading TLS,
        # before the two controllers have finished closing the previous CoC.
        await self.join()
        channel = await super().open_channel()
        self.observe(channel)
        return channel

    def incoming(self, channel):
        # The client may send bytes before the server coroutine starts.
        self.observe(channel)
        chunks = asyncio.Queue()
        channel.sink = chunks.put_nowait
        channel.on("close", lambda: chunks.put_nowait(None))
        self.serving.append(asyncio.create_task(self.relay(channel, chunks)))

    async def relay(self, channel, chunks):
        check(channel.connection.encryption, "Unencrypted lab channel")
        reader, writer = await asyncio.open_unix_connection(self.path)
        self.channels += 1

        async def to_tv():
            while (data := await chunks.get()) is not None:
                writer.write(data)
                await writer.drain()

        task = asyncio.create_task(to_tv())
        try:
            while data := await reader.read(512):
                channel.write(data)
                await channel.drain()
            if channel.state == channel.State.CONNECTED:
                await channel.disconnect()
        finally:
            task.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await task
            writer.close()
            await writer.wait_closed()

    async def join(self):
        if not self.opened:
            return
        check(len(self.opened) == 2, "Expected one channel with two ends")
        await asyncio.wait_for(asyncio.gather(*self.serving, *self.pumps,
                               *(done.wait() for _, done in self.opened)), 3)
        for channel, _ in self.opened:
            check(channel.state == channel.State.DISCONNECTED, "Incomplete channel shutdown")
            manager = channel.manager
            handle = channel.connection.handle
            check(not manager.channels.get(handle), "Overlapping phone channels")
            # The locked Bumble release removes either the source or the
            # destination lookup per close callback. Finish the second lookup
            # only after normal disconnection removed the first one.
            if manager.le_coc_channels.get(handle, {}).get(channel.destination_cid) is channel:
                manager.on_channel_closed(channel)
            check(not manager.le_coc_channels.get(handle), "Stale channel after disconnect")
        self.serving.clear()
        self.opened.clear()

    async def drop(self):
        await self.join()
        if self.peer:
            await self.peer.disconnect()
        check(not self.phone.connections and self.peer is None, "Lingering mobile link")


class LabServer:
    """Only this simulated display sees the PIN. No secrets in test output."""
    def __init__(self, path, commands, mode):
        self.path, self.commands, self.mode = path, commands, mode
        self.last = None
        self.count = 0

    async def __aenter__(self):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
            listener.bind(self.path)
            listener.listen(1)
            self.monitor, child = socket.socketpair()
            self.monitor.setblocking(False)
            with child:
                self.proc = await asyncio.create_subprocess_exec(
                    *self.commands, "--virtual-" + self.mode, stdin=listener, stdout=child)
        return self

    async def __aexit__(self, *exc):
        self.monitor.close()
        if self.proc.returncode is None:
            self.proc.kill()
        await self.proc.wait()
        os.unlink(self.path)

    async def call(self, function, *args, rows=1, denied=None, final=False, **kwargs):
        loop = asyncio.get_running_loop()

        async def observations():
            for index in range(rows):
                line = bytearray()
                while not line.endswith(b"\n"):
                    block = await loop.sock_recv(self.monitor, 1024)
                    check(block and len(line) + len(block) < 2048, "Missing virtual display")
                    line.extend(block)
                self.last = json.loads(line)
                self.count += 1
                await loop.sock_sendall(self.monitor, b"." if final and index == rows-1 else b"+")

        async def operation():
            try:
                result = await asyncio.to_thread(function, *args, **kwargs)
            except Declined as error:
                check(denied and str(error) == denied, "Unexpected request rejection")
                return None
            check(not denied, "Unexpected acceptance")
            return result
        _, result = await asyncio.wait_for(asyncio.gather(observations(), operation()), 9)
        if final:
            check(await self.proc.wait() == 0, "Lab server did not finish")
        return result

    def page(self, name):
        screen = self.last["screen"]
        check(screen["page"] == name and screen["ready"] == (name != "closed"),
              "Wrong screen after remote input")
        return screen

    def connect(self):
        # A local stand-in for the Wi-Fi byte stream. Never opens TCP.
        stream = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        stream.connect(self.path)
        return stream


class WiredPhone(Phone):
    def attach(self, board):
        self.open = board.radio.connect


async def flow(server, connection, channels, reconnect):
    board = SimpleNamespace(radio=connection)
    phone = Phone(board, True) if channels else WiredPhone(board, False)
    # Inspect the virtual service first, then send a key with no identity.
    await server.call(phone.request, "/state/device/deviceinfo")
    home = press("home")
    await server.call(phone.request, home["path"], home["body"], denied="INVALID_AUTH")
    check(not server.last["paired"], "Unexpected enrollment")
    server.page("closed")
    await server.call(phone.start, rows=2)
    await server.call(phone.cancel)
    check(server.last["pin"] is None, "Stale setup page")
    await server.call(phone.start, rows=2)
    await server.call(phone.pair, server.last["pin"])
    check(server.last["paired"] and server.last["pin"] is None, "Incomplete remote enrollment")
    await server.call(phone.request, "/pairing/start", phone.identity, denied="PAIRING_DENIED")
    # Discovery of a service or knowledge of the API does not grant control.
    await server.call(phone.request, home["path"], home["body"], denied="INVALID_AUTH")
    server.page("closed")
    for key, page in (("home", "home"), ("down", "home"), ("ok", "signal"),
                      ("back", "home"), ("right", "home"), ("ok", "guide"),
                      ("exit", "closed")):
        await server.call(phone.key, *CODES[key])
        snapshot = server.page(page)
        if key == "home":
            for fixture, send in zip(FIXTURES, channels):
                await send(fixture.held)
                await send(fixture.neutral)
            await server.call(phone.request, "/state/device/power_mode", authorized=True)
            check(server.page("home") == snapshot, "Accessory changed the Home selection")
    await reconnect()
    await server.call(phone.reconnect, board)
    check(server.last["paired"], "Lost pairing on a new link")
    # All three subscriptions must still work across a phone reconnect.
    for fixture, send in zip(FIXTURES, channels):
        await send(fixture.held)
        await send(fixture.neutral)
    # HDMI-2 is hidden and HDMI-3 is disabled in this fixture.
    for key, page in (("home", "home"), ("right", "home"), ("ok", "closed")):
        await server.call(phone.key, *CODES[key])
        server.page(page)
    result = await server.call(phone.request, "/menu_native/dynamic/tv_settings/devices/current_input",
                               authorized=True)
    check(result["ITEMS"][0]["VALUE"] == "HDMI-4", "Incorrect current source")
    check(server.page("closed")["input"]["source"] == {"hdmi": 4}, "Unconfirmed HDMI target")
    entry = {"NAME_SPACE": 5, "APP_ID": "demo", "MESSAGE": None}
    await server.call(phone.request, "/app/launch", {"VALUE": entry}, authorized=True)
    server.page("guide")
    await server.call(phone.request, "/app/launch", {"VALUE": dict(entry, MESSAGE="other")},
                      authorized=True, denied="BLOCKED")
    server.page("guide")
    current = await server.call(phone.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] == entry, "Wrong local app on display")
    await server.call(phone.key, *CODES["exit"])
    server.page("closed")
    current = await server.call(phone.request, "/app/current", authorized=True, final=True)
    check(current["ITEM"]["VALUE"] is None, "Stale app after Exit")
    print(server.mode, server.count, "HTTPS requests. Pairing, access checks, apps and reconnect passed.")


async def test(commands):
    path = os.path.join(os.environ["TMPDIR"], "virtual-phone.sock")
    async with LabServer(path, commands, "wifi") as server:
        async def next_stream():
            pass
        await flow(server, server, (), next_stream)

    async with LabServer(path, commands, "bluetooth") as server:
        air = link.LocalLink()
        async with contextlib.AsyncExitStack() as stack:
            tv = await virtual_device(air, 10, stack)
            phone = await virtual_device(air, 20, stack)
            mobile = Cable(phone, path)
            service = tv.create_l2cap_server(
                l2cap.LeCreditBasedChannelSpec(mtu=672, mps=128), mobile.incoming)
            stack.callback(service.close)
            check(0x80 <= service.psm <= 0xff, "Invalid PSM")
            beacon = bytes([20, 0x21]) + SERVICE + b"\x01" + service.psm.to_bytes(2, "little")

            async def connect(first=False):
                if not first:
                    await mobile.drop()
                await tv.start_advertising(advertising_data=beacon)
                await mobile.discover()
                if first:
                    await mobile.peer.pair()
                else:
                    await mobile.peer.encrypt()
                check(mobile.peer.encryption and len(tv.connections) == 4,
                      "Phone and three accessories must coexist")

            async with contextlib.AsyncExitStack() as devices:
                channels = [await attach(air, tv, devices, i, case)
                            for i, case in enumerate(FIXTURES)]
                await connect(first=True)
                devices.push_async_callback(mobile.drop)
                await flow(server, mobile, channels, connect)
                check(server.count == mobile.channels, "Wrong LE channel count")
            check(not tv.connections, "Virtual links left open")
    print("The virtual phone reconnected while all three input devices stayed paired.")


if __name__ == "__main__":
    asyncio.run(asyncio.wait_for(test(sys.argv[1:]), 90))
