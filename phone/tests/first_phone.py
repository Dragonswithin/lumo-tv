# SPDX-License-Identifier: GPL-2.0-or-later
"""First use of bare Base, in an empty network namespace with only loopback.

Real Phone Control, its private settings and Base's menu socket. The
virtual hands can read the local digits. No reply or image is recorded.
The Bluetooth part reuses the virtual TV and handset from the Home lab.
"""
import asyncio
import contextlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "home"))
from phone_lab import Cable, Declined, Phone, SERVICE, check, l2cap, link, virtual_device

HOST = "10.0.2.15"
DEST = (HOST, 7345)


class Handset(Phone):
    def attach(self, board):
        self.open = board.connect if self.bluetooth else lambda: socket.create_connection(DEST, 4)

    def start(self):
        info = self.request("/state/device/deviceinfo")["ITEMS"][0]["VALUE"]
        check(info["SETTINGS_ROOT"] == "tv_settings", "Unexpected service")
        self.challenge = self.request("/pairing/start", self.identity)["ITEM"]
        check(self.challenge["CHALLENGE_TYPE"] == 1, "Unexpected challenge")


class Display:
    def __init__(self, child, directory):
        self.child = child
        self.pin = directory / "pin"

    async def press(self, button="look"):
        self.child.stdin.write((button + "\n").encode())
        await self.child.stdin.drain()
        while line := await asyncio.wait_for(self.child.stdout.readline(), 5):
            if line.startswith(b"{"):
                panel = json.loads(line)
                check(panel["input"] == "hdmi1" and panel["volume"] == 20,
                      "A setup key leaked through to the input")
                return panel
        raise AssertionError("Display ended")

    async def wait(self, title, focus=None):
        for _ in range(80):
            page = await self.press()
            if not page["opening"] and page["page"] == title:
                if focus is None or page["focus"] == focus:
                    return
            await asyncio.sleep(0.025)
        raise AssertionError(f"Expected {title} / {focus}, last page {page['page']}")

    async def choose(self, name):
        for _ in range(32):
            if (await self.press())["focus"] == name:
                await self.press("input")
                return
            await self.press("down")
        raise AssertionError(f"Missing row {name}")

    async def code(self):
        check((await self.press())["prompt"], "The TV did not show the prompt")
        return self.pin.read_text()


async def call(method, *args, denied=None, **kw):
    try:
        answer = await asyncio.to_thread(method, *args, **kw)
    except Declined as error:
        if denied is None or str(error) != denied:
            raise
        return
    check(denied is None, "A blocked request succeeded")
    return answer


async def original(display):
    await display.wait("Set Up a Phone", "Wi-Fi")
    check((await display.press("down"))["focus"] == "Bluetooth", "Second connection missing")
    await display.press("input")
    await display.wait("Set Up a Phone", "Bluetooth")
    await display.choose("Pair a Phone")
    await display.wait("Phone Control", "Pair a Phone")
    phone = Handset(None, False)
    await call(phone.start)
    number = await display.code()
    await display.press("input")
    await call(phone.pair, number, denied="BLOCKED")
    await call(phone.start)
    await call(phone.pair, await display.code())
    await call(phone.key, 4, 3)
    await display.wait(None)
    check(not display.pin.exists(), "Old code remained on the display")

    # No further use of this phone to navigate. Start at HDMI with
    # just the three buttons, including Cancel on the confirmation page.
    for key in ("input", "up", "input"):
        await display.press(key)
    await display.wait("Menu")
    await display.choose("System")
    await display.wait("System")
    await display.choose("Set Up a Phone")
    await display.wait("Set Up a Phone")
    await display.choose("Lost Phone")
    await display.wait("Paired Devices", "Lab phone")
    await display.choose("Lab phone")
    await display.wait("Lab phone", "Remove")
    await display.choose("Remove")
    await display.wait("Remove This Device?", "Cancel")
    await display.press("input")
    await display.wait("Lab phone", "Remove")
    await call(phone.request, "/app/current", authorized=True)
    await display.choose("Remove")
    await display.wait("Remove This Device?", "Cancel")
    await display.choose("Remove")
    await display.wait("Paired Devices", "No Devices")
    await call(phone.request, "/app/current", authorized=True, denied="REQUIRES_PAIRING")
    await display.press("up")
    await display.press("input")
    await display.wait("Set Up a Phone")
    await display.choose("Not Now")
    await display.wait(None)
    print("Network pairing and rear-only removal passed, including both cancellations")
    return phone


async def relay(reader, writer):
    # Cable already checks that the virtual LE channel is encrypted.
    # Forward opaque TLS records into the same isolated phone service.
    source, dest = await asyncio.open_connection(*DEST)

    async def pump(source, dest):
        while data := await source.read(8192):
            dest.write(data)
            await dest.drain()

    send = asyncio.create_task(pump(reader, dest))
    try:
        await pump(source, writer)
    finally:
        send.cancel()
        await asyncio.gather(send, return_exceptions=True)
        dest.close()
        writer.close()
        await asyncio.gather(dest.wait_closed(), writer.wait_closed())


async def replacement(display, lost, path):
    air = link.LocalLink()
    async with contextlib.AsyncExitStack() as stack:
        await stack.enter_async_context(await asyncio.start_unix_server(relay, path))
        tv = await virtual_device(air, 10, stack)
        peer = await virtual_device(air, 20, stack)
        mobile = Cable(peer, path)
        service = tv.create_l2cap_server(
            l2cap.LeCreditBasedChannelSpec(mtu=672, mps=128), mobile.incoming)
        stack.callback(service.close)
        beacon = bytes([20, 0x21]) + SERVICE + b"\x01" + service.psm.to_bytes(2, "little")

        async def attach(first):
            await tv.start_advertising(advertising_data=beacon)
            await mobile.discover()
            if first:
                await mobile.peer.pair()
            else:
                await mobile.peer.encrypt()
            check(mobile.peer.encryption, "No protected virtual link")

        page = await display.press("virtual")
        check(page["setup"]["choice"] == "wifi", "First choice missing")
        async def disconnect():
            if mobile.peer is None:
                return
            # The central gets its completion before the virtual TV. Wait
            # for both before reusing the link or powering off its peer.
            connection, = tv.connections.values()
            ended = asyncio.Event()
            connection.once("disconnection", lambda _: ended.set())
            await mobile.drop()
            await asyncio.wait_for(ended.wait(), 2)
            check(not tv.connections and not peer.connections, "Virtual link stayed open")

        await attach(True)
        stack.push_async_callback(disconnect)
        phone = Handset(mobile, True)
        await call(phone.start, denied="BLOCKED")
        await display.press("down")
        page = await display.press("input")
        check(page["setup"]["choice"] == "bluetooth" and page["setup"]["step"] == "connect",
              "No Bluetooth instructions")
        await call(phone.start)
        code = await display.code()
        await display.press("up")
        await call(phone.pair, code, denied="BLOCKED")
        await display.press("down")
        await display.press("input")
        await call(phone.start)
        await call(phone.pair, await display.code())
        check(lost.certificate == phone.certificate, "TV identity changed on replacement")
        await call(phone.request, "/app/current", authorized=True)
        await display.press("paired")
        await disconnect()
        await attach(False)
        await call(phone.reconnect, mobile)
        await call(phone.key, 4, 8)
        await display.wait("Menu")
        await call(phone.key, 4, 3)
        await display.wait(None)
        await call(lost.request, "/app/current", authorized=True, denied="REQUIRES_PAIRING")
        await disconnect()
        check(mobile.channels == 12, "Every virtual request needs its own channel")
        print(f"Replacement passed over {mobile.channels} encrypted virtual LE channels,"
              " with reconnect, unchanged identity and previous key refused")


async def run(programs, folder):
    check(socket.if_nameindex() == [(1, "lo")], "Expected a private network namespace")
    check(os.getpid() == 1, "Use the isolated test launcher")
    subprocess.run(["ip", "link", "set", "lo", "up"], check=True)
    subprocess.run(["ip", "addr", "add", HOST + "/24", "dev", "lo"], check=True)
    folder.mkdir(mode=0o700)
    (folder / "empty-record").write_bytes(bytes(160))
    base = await asyncio.create_subprocess_exec(
        programs / "examples/neighbors", folder, HOST + "/24", "setup",
        stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE)
    service = None
    try:
        display = Display(base, folder)
        await display.wait("Set Up a Phone")
        service = await asyncio.create_subprocess_exec(
            "unshare", "--user", programs / "lumo-phone", "address=" + HOST,
            *(f"{key}={folder / item}" for key, item in (
                ("settings", "settings"), ("run", "phone"), ("base", "base"),
                ("net", "net"), ("record", "empty-record"))))
        for _ in range(200):
            if (folder / "settings/certificate.json").exists():
                break
            check(service.returncode is None, "Phone Control stopped")
            await asyncio.sleep(0.01)
        await asyncio.sleep(0.1)
        lost = await original(display)
        await replacement(display, lost, str(folder / "link"))
    finally:
        for process in (service, base):
            if process and process.returncode is None:
                process.terminate()
                await asyncio.wait_for(process.wait(), 2)


if __name__ == "__main__":
    asyncio.run(run(*map(Path, sys.argv[1:])))
