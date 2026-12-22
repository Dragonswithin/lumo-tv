# SPDX-License-Identifier: GPL-2.0-or-later
"""Virtual Lumo phone, TV and accessories. No host Bluetooth or network socket."""
import asyncio
import contextlib
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import sys
from types import SimpleNamespace

from bumble import l2cap, link

from hid_lab import FIXTURES, Accessory, attach, check, virtual_device
from lab import CODES, SIZE, WIDTH, press

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lab"))
from phone import Declined, Phone
from radio import Radio, SERVICE
from tv_restart import OwnerKeys, Television

TEST_IDLE_EXPIRY = os.environ.get("LUMO_TEST_PAIRING_TIMEOUT") == "1"
EXPIRY_LIMIT = 100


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
    def __init__(self, path, commands, mode, *, saved=None, expect_refusal=False):
        self.path, self.commands, self.mode = path, commands, mode
        self.saved = saved
        self.expect_refusal = expect_refusal
        self.last = None
        self.count = 0
        self.setup_frames = 0
        self.frames = []
        self.revision = 0
        self.prompt = None

    async def __aenter__(self):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
            listener.bind(self.path)
            listener.listen(1)
            self.monitor, child = socket.socketpair()
            self.monitor.setblocking(False)
            with child:
                self.proc = await asyncio.create_subprocess_exec(
                    *self.commands, "--virtual-" + self.mode,
                    *(["--restart-lab"] if self.saved else []), stdin=listener, stdout=child,
                    stderr=asyncio.subprocess.PIPE if self.expect_refusal else None)
        try:
            self.reader, self.writer = await asyncio.open_unix_connection(sock=self.monitor, limit=2048)
            if self.saved:
                state = self.saved
                self.writer.write(state.key + state.generation.to_bytes(2, "big"))
                await self.writer.drain()
                if self.expect_refusal:
                    prefix = await asyncio.wait_for(self.reader.read(1), 5)
                    check(not prefix and await asyncio.wait_for(self.proc.wait(), 5) == 1,
                          "Started with invalid owner storage")
                    check(b"InvalidData" in await self.proc.stderr.read(),
                          "Service failed for a different reason")
                    return self
                hello = await asyncio.wait_for(self.reader.readexactly(3), 12)
                # After a power cut the service may hold one save the
                # supervisor never recorded. It then reports one more.
                step = 2 if getattr(state, "unrecorded", False) else 1
                check(hello == (state.generation + step).to_bytes(2, "big") + bytes([state.paired]),
                      "Unexpected owner or generation on restart")
                state.generation += step
                state.unrecorded = False
            if not self.saved or not self.saved.paired:
                await asyncio.wait_for(self.choose(), 12)
            return self
        except BaseException:
            await self.__aexit__()
            raise

    async def __aexit__(self, *exc):
        if self.proc.returncode is None:
            self.proc.kill()
        if hasattr(self, "writer"):
            self.writer.close()
        else:
            self.monitor.close()
        await self.proc.wait()
        os.unlink(self.path)

    async def display(self):
        line = await self.reader.readline()
        check(line and len(line) < 2048, "Missing virtual display")
        state = json.loads(line)
        size = state["bytes"]
        check(size in (0, SIZE), "Bad frame size")
        pixels = await self.reader.readexactly(size)
        if pixels:
            if "pending" in state:
                self.frames.append(hashlib.sha256(pixels).digest())
            else:
                self.setup_frames += 1
            check(pixels[3::4].count(255) == WIDTH * 1080, "Frame is incomplete")
        return state, pixels

    async def choose(self, again=False):
        # Only these messages represent the rear buttons. A phone connection
        # cannot supply one. Both options must be visible on the first page.
        other = "wifi" if self.mode == "bluetooth" else "bluetooth"
        if again:
            steps = [(other, b"d")]
        elif self.mode == "bluetooth":
            steps = [("wifi", b"d")]
        else:
            steps = [("wifi", b"u"), ("bluetooth", b"d")]
        steps += [(self.mode, b"i"), (self.mode, b"+")]
        for expected, key in steps:
            state, pixels = await self.display()
            screen = state["setup"]
            step = "connect" if key == b"+" else "choose"
            check(pixels and screen["choice"] == expected and screen["step"] == step
                  and not screen["ready"], "Wrong connection choice")
            if step == "choose":
                for mode, x in (("wifi", 350), ("bluetooth", 1200)):
                    start = (WIDTH * 520 + x) * 4
                    color = b"\xc6\xed\x72\xff" if mode == expected else b"\x38\x2c\x19\xff"
                    check(pixels[start:start + 4] == color, "Lost rear-button selection")
            else:
                check(self.prompt in (None, pixels), "Unexpected change to enrollment prompt")
                self.prompt = pixels
            self.writer.write(key)
            await self.writer.drain()

    async def call(self, function, *args, rows=1, denied=None, final=False, change_link=False,
                   stale_display=False, **kwargs):

        async def observations():
            for index in range(rows):
                self.last, frame = await self.display()
                if "pending" in self.last:
                    screen = self.last["pending"]
                    revision = screen["revision"]
                    check(frame and not denied and not screen["ready"] and
                          revision > self.revision and screen["page"] != "closed",
                          "Unexpected display revision")
                    shown = self.revision if stale_display else revision
                    self.revision = revision
                    self.writer.write(shown.to_bytes(8, "big"))
                    await self.writer.drain()
                    self.last, frame = await self.display()
                    check(not frame and self.last["screen"]["revision"] == revision and
                          self.last["screen"]["ready"] == (not stale_display),
                          "Display receipt mismatch")
                elif stale_display:
                    raise AssertionError("No frame for stale display test")
                step = "complete" if self.last["paired"] else "connect"
                check(self.last["setup"]["step"] == step, "Incorrect enrollment state")
                if self.last["pin"] is not None:
                    check(frame and frame != self.prompt, "Pairing screen missing")
                elif frame:
                    check(frame == self.prompt, "Cancel did not restore enrollment prompt")
                self.count += 1
                last = index == rows - 1
                self.writer.write(b"." if final and last else b"+")
                await self.writer.drain()
                if change_link and last:
                    self.writer.write(b"u")
                    await self.writer.drain()
                    await self.choose(again=True)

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


async def check_meter(server, phone):
    """Read the TV settings of the phone's meter. Refused changes leave them alone."""
    dynamic = "/menu_native/dynamic/tv_settings/audio"
    static = "/menu_native/static/tv_settings/audio"
    await server.call(phone.request, dynamic, denied="REQUIRES_PAIRING")
    definitions = await server.call(phone.request, static, authorized=True)
    meter = await server.call(phone.request, dynamic, authorized=True)
    fixed, live = ({item["CNAME"]: item for item in menu["ITEMS"]} for menu in (definitions, meter))
    check(list(fixed) == list(live), "The two forms of the menu disagree")
    for name, value in {"volume": 80, "mute": "On", "tv_speakers": "Auto", "volume_control_display": "On"}.items():
        check(live[name]["VALUE"] == value and "VALUE" not in fixed[name], "Inconsistent meter")
        leaf = await server.call(phone.request, dynamic + "/" + name, authorized=True)
        check(leaf["ITEMS"] == [live[name]], "Meter and leaf disagree")
    for body, denied in (({"VALUE": 20}, "INVALID_PARAMETER"),
                         ({"REQUEST": "MODIFY", "VALUE": 20, "HASHVAL": 1}, "HASHVAL_ERROR")):
        await server.call(phone.request, dynamic + "/volume", body, authorized=True, denied=denied)


async def replace_owner(server, board, original, entry):
    """Remove a lost phone through the private owner monitor, then enroll anew."""
    before = (server.count, len(server.frames), server.setup_frames)
    path = "/menu_native/dynamic/tv_settings/devices/current_input"
    await server.call(original.request, "/app/launch", {"VALUE": entry}, authorized=True)
    old_screen = server.page("guide")
    leaf = await server.call(original.request, path, authorized=True)
    item = leaf["ITEMS"][0]
    check(item["VALUE"] == "SmartCast", "App source missing before removal")

    # The existing radio link remains connected. Only the local monitor
    # can clear this grant. Reopen the two choices before accepting a phone.
    server.writer.write(b"r")
    await server.writer.drain()
    await asyncio.wait_for(server.choose(), 12)
    await server.call(original.key, *CODES["home"], denied="REQUIRES_PAIRING")
    closed = server.page("closed")
    check(not server.last["paired"] and server.last["pin"] is None and
          closed["revision"] > old_screen["revision"] and closed["input"] == old_screen["input"],
          "Owner removal did not release the previous page in place")

    replacement = type(original)(board, original.bluetooth)
    await server.call(replacement.start, rows=2)
    await server.call(replacement.pair, server.last["pin"])
    check(server.last["paired"] and server.last["pin"] is None and
          original.certificate == replacement.certificate, "Re-enrollment changed the TV identity")
    await server.call(original.reconnect, board, denied="REQUIRES_PAIRING")
    check(server.page("closed") == closed, "Reconnecting the old phone changed the screen")
    current = await server.call(replacement.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] is None, "Replacement inherited an open page")
    await server.call(replacement.request, path, {
        "VALUE": "HDMI-1", "REQUEST": "MODIFY", "HASHVAL": item["HASHVAL"],
    }, authorized=True, denied="BLOCKED")
    readback = await server.call(replacement.request, path, authorized=True)
    fresh = readback["ITEMS"][0]
    check(fresh["VALUE"] == item["VALUE"] and fresh["HASHVAL"] != item["HASHVAL"],
          "The old input version survived removal")
    await server.call(replacement.key, *CODES["home"])
    server.page("home")
    await server.call(replacement.key, *CODES["exit"], final=True)
    server.page("closed")
    changes = (server.count - before[0], len(server.frames) - before[1],
               server.setup_frames - before[2])
    check(changes == (12, 2, 4 if original.bluetooth else 5), "Unexpected re-enrollment traffic")
    print(server.mode, "12 additional HTTPS requests. Owner removal, fresh pairing and input checks passed.")


async def flow(server, connection, channels, reconnect):
    board = SimpleNamespace(radio=connection)
    phone = Phone(board, True) if channels else WiredPhone(board, False)
    # Inspect the virtual service first, then send a key with no identity.
    await server.call(phone.request, "/state/device/deviceinfo")
    home = press("home")
    await server.call(phone.request, home["path"], home["body"], denied="REQUIRES_PAIRING")
    check(not server.last["paired"], "Unexpected enrollment")
    server.page("closed")
    await server.call(phone.start, rows=2, change_link=True)
    await server.call(phone.request, "/state/device/deviceinfo")
    check(server.last["pin"] is None, "Changing the selected link left a challenge active")
    await server.call(phone.start, rows=2)
    await server.call(phone.cancel)
    check(server.last["pin"] is None, "Stale setup page")
    expire = not channels and TEST_IDLE_EXPIRY
    if expire:
        await server.call(phone.start, rows=2)
        started = asyncio.get_running_loop().time()
        state, frame = await asyncio.wait_for(server.display(), EXPIRY_LIMIT)
        elapsed = asyncio.get_running_loop().time() - started
        check(85 < elapsed < EXPIRY_LIMIT and state["pin"] is None and frame == server.prompt,
              "Did not clear pairing digits at the deadline")
        server.writer.write(b"+")
        await server.writer.drain()
        print("Idle code cleared with no phone traffic after", round(elapsed, 2), "seconds.")
    await server.call(phone.start, rows=2)
    await server.call(phone.pair, server.last["pin"])
    check(server.last["paired"] and server.last["pin"] is None, "Incomplete remote enrollment")
    await server.call(phone.request, "/pairing/start", phone.identity, denied="PAIRING_DENIED")
    # Discovery of a service or knowledge of the API does not grant control.
    await server.call(phone.request, home["path"], home["body"], denied="REQUIRES_PAIRING")
    server.page("closed")
    for key, page in (("home", "home"), ("down", "home"), ("ok", "signal"),
                      ("back", "home"), ("right", "home"), ("ok", "guide"),
                      ("exit", "closed")):
        await server.call(phone.key, *CODES[key])
        snapshot = server.page(page)
        if page == "signal":
            check(snapshot["input"].get("video") == {
                "port": 1, "resolution": "1080p", "hz": "120", "range": "SDR"
            }, "Signal info did not match the virtual source")
        if key == "home":
            for fixture, send in zip(FIXTURES, channels):
                await send(fixture.held)
                await send(fixture.neutral)
            await server.call(phone.request, "/state/device/power_mode", authorized=True)
            check(server.page("home") == snapshot, "Accessory changed the Home selection")
            await check_meter(server, phone)
            check(server.page("home") == snapshot, "Audio read changed the Home selection")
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
    # A successful launch with a receipt for an older image cannot prove
    # foreground identity. The pending launch must expire even with no keys.
    launched = asyncio.get_running_loop().time()
    await server.call(phone.request, "/app/launch", {"VALUE": entry}, authorized=True,
                      stale_display=True)
    check(server.last["screen"]["page"] == "guide" and not server.last["screen"]["ready"],
          "Expected an unconfirmed launch")
    current = await server.call(phone.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] is None, "Stale receipt made the app visible")
    server.last, pixels = await asyncio.wait_for(server.display(), 12)
    elapsed = asyncio.get_running_loop().time() - launched
    check(not pixels and server.last["paired"] and 7.9 <= elapsed < 12,
          "Unexpected update on launch timeout")
    server.page("closed")
    server.writer.write(b"+")
    await server.writer.drain()
    await server.call(phone.request, "/app/launch", {"VALUE": entry}, authorized=True)
    server.page("guide")
    await server.call(phone.request, "/app/launch", {"VALUE": dict(entry, MESSAGE="other")},
                      authorized=True, denied="INVALID_PARAMETER")
    server.page("guide")
    current = await server.call(phone.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] == entry, "Wrong local app on display")
    second = dict(entry, APP_ID="signal")
    await server.call(phone.request, "/app/launch", {"VALUE": second}, authorized=True)
    server.page("signal")
    current = await server.call(phone.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] == second, "The previous local app still owns the screen")
    await server.call(phone.key, *CODES["back"])
    server.page("home")
    current = await server.call(phone.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] is None, "Stale app after Back")
    await server.call(phone.key, *CODES["exit"])
    server.page("closed")
    current = await server.call(phone.request, "/app/current", authorized=True)
    check(current["ITEM"]["VALUE"] is None, "Stale app after Exit")
    expected = (10 if channels else 11) + 2 * expire
    check(server.setup_frames == expected, "Unexpected setup redraws")
    check(server.count == 46 + 2 * expire, "Unexpected phone request count")
    check(len(server.frames) == 12 and server.frames[-4] == server.frames[-3]
          and len(set(server.frames[-3:])) == 3,
          "Unexpected Home frames or inconsistent launch retry")
    print(server.mode, len(server.frames), "Home frames. Stale receipt cleared after",
          round(elapsed, 2), "seconds. Retry confirmed.")
    print(server.mode, server.setup_frames, "setup frames. Rear buttons, selection and cancel passed.")
    print(server.mode, server.count, "HTTPS requests. Pairing, access checks, apps and reconnect passed.")
    await replace_owner(server, board, phone, entry)


async def restart_owner(path, commands, mode, mobile=None):
    """Restart the service, retaining only the lab supervisor and virtual links."""
    leaf = "/menu_native/dynamic/tv_settings/devices/current_input"
    encrypted = Path(path).with_name("virtual-owner.state")
    stage = encrypted.with_suffix(".stage")
    check(not encrypted.exists() and not stage.exists(), "Restart directory not empty")
    state = SimpleNamespace(key=os.urandom(32), generation=0, paired=False)
    initial = mobile.channels if mobile else 0
    calls, images = [], []

    @contextlib.asynccontextmanager
    async def boot():
        async with LabServer(path, commands, mode, saved=state) as server:
            yield server, SimpleNamespace(radio=mobile or server)
            check(encrypted.stat().st_mode & 0o7777 == 0o600 and not stage.exists(),
                  "Incomplete restart record")
            calls.append(server.count)
            images.extend(server.frames)
        # Terminate the first three processes at the actual point of interest.
        # No graceful shutdown handler gets a chance to save the last request.
        check(server.proc.returncode == (0 if len(calls) == 4 else -signal.SIGKILL),
              "Unexpected service exit")

    async def pair(server, phone):
        await server.call(phone.start, rows=2)
        await server.call(phone.pair, server.last["pin"])
        check(server.last["paired"] and server.last["pin"] is None, "Owner not paired")
        state.generation += 1
        state.paired = True

    async def reject(record):
        if record is None:
            encrypted.unlink()
        else:
            encrypted.write_bytes(record)
        async with LabServer(path, commands, mode, saved=state, expect_refusal=True):
            pass
        check(not stage.exists() and state.generation == 7, "Invalid state advanced the trial")
        check((encrypted.read_bytes() if encrypted.exists() else None) == record,
              "Invalid state was overwritten")

    try:
        async with boot() as (server, board):
            owner = Phone(board, True) if mobile else WiredPhone(board, False)
            await pair(server, owner)
            before = (await server.call(owner.request, leaf, authorized=True))["ITEMS"][0]
            check(before["VALUE"] == "HDMI-1", "Unexpected restart baseline")
            await server.call(owner.key, *CODES["home"])
            server.page("home")
        previous_owner = encrypted.read_bytes()

        async with boot() as (server, board):
            await server.call(owner.reconnect, board)
            server.page("closed")
            check(server.setup_frames == 0, "Asked the original owner to pair again")
            current = (await server.call(owner.request, leaf, authorized=True))["ITEMS"][0]
            check(current["VALUE"] == before["VALUE"] and current["HASHVAL"] != before["HASHVAL"],
                  "Old input version was issued again")
            await server.call(owner.request, leaf, {
                "VALUE": "HDMI-4", "REQUEST": "MODIFY", "HASHVAL": before["HASHVAL"],
            }, authorized=True, denied="BLOCKED")
            fresh = (await server.call(owner.request, leaf, authorized=True))["ITEMS"][0]
            check(fresh == current, "Old input request changed the source or version")
            await server.call(owner.key, *CODES["home"])
            server.page("home")
            server.writer.write(b"r")
            await server.writer.drain()
            await asyncio.wait_for(server.choose(), 12)
            state.generation += 1
            state.paired = False
            await server.call(owner.key, *CODES["home"], denied="REQUIRES_PAIRING")
            server.page("closed")
            waiting = type(owner)(board, owner.bluetooth)
            await server.call(waiting.start, rows=2)
            previous_code = server.last["pin"]

        async with boot() as (server, board):
            await server.call(owner.reconnect, board, denied="REQUIRES_PAIRING")
            check(not server.last["paired"] and server.last["pin"] is None,
                  "Interrupted enrollment survived")
            waiting.attach(board)
            await server.call(waiting.pair, previous_code, denied="PAIRING_DENIED")
            server.page("closed")
            replacement = type(owner)(board, owner.bluetooth)
            await pair(server, replacement)
            check(owner.certificate == replacement.certificate, "TV identity changed")
            await server.call(replacement.key, *CODES["home"])
            server.page("home")

        async with boot() as (server, board):
            await server.call(owner.reconnect, board, denied="REQUIRES_PAIRING")
            await server.call(replacement.reconnect, board)
            server.page("closed")
            check(server.setup_frames == 0, "Lost replacement owner on restart")
            await server.call(replacement.key, *CODES["home"])
            server.page("home")
            await server.call(replacement.key, *CODES["exit"], final=True)
            server.page("closed")

        check(calls == [5, 8, 6, 4] and state.generation == 7, "Unexpected restart traffic")
        check(len(images) == 4 and len(set(images)) == 1, "Home changed across service restarts")
        check(not mobile or mobile.channels - initial == sum(calls), "Missing mobile channel")
        await reject(encrypted.read_bytes()[:-1])
        await reject(previous_owner)
        await reject(None)
        print(mode, sum(calls), "additional HTTPS requests. Three service restarts, owner changes,"
              " canceled pairing and stale input checks passed. Three invalid starts refused.")
        return images
    finally:
        encrypted.unlink(missing_ok=True)


async def full_restart(path, commands, mode):
    """Start the whole virtual TV three times, the last two from storage alone.

    Only the service's encrypted record, the supervisor's OwnerKeys and, on
    Bluetooth, the TV's durable bonds survive each power cut. The phones and
    accessories are separate devices that keep their own bonds in memory.
    The second boot's generation is deliberately never recorded, so the
    third boot must recover the one unrecorded save.
    """
    leaf = "/menu_native/dynamic/tv_settings/devices/current_input"
    encrypted = Path(path).with_name("virtual-owner.state")
    check(not encrypted.exists(), "Restart directory not empty")
    keys = OwnerKeys(Path(os.environ["TMPDIR"]) / "tv-keys")
    state = SimpleNamespace(key=os.urandom(32), generation=0, paired=False)
    keys.save(state)
    calls, images = [], []
    async with contextlib.AsyncExitStack() as lab:
        mobile = accessories = None
        if mode == "bluetooth":
            air = link.LocalLink()
            mobile = Cable(await virtual_device(air, 20, lab), path)
            accessories = [await Accessory.create(air, lab, i, case)
                           for i, case in enumerate(FIXTURES)]

        @contextlib.asynccontextmanager
        async def boot(first=False, record=True, last=False):
            nonlocal state
            if not first:
                state = keys.load()
                state.unrecorded = not record_last[0]
            async with contextlib.AsyncExitStack() as life:
                tv = None
                if mobile:
                    tv = await life.enter_async_context(
                        Television(air, keys.root / "bonds.json", mobile.incoming))
                    # Every accessory must resume from its bond, never pair again.
                    for accessory in accessories:
                        send = await accessory.connect(tv.device, life, bonded=not first)
                        await send(accessory.fixture.held)
                        await send(accessory.fixture.neutral)
                    await tv.device.start_advertising(advertising_data=tv.beacon)
                    await mobile.discover()
                    await (mobile.peer.pair() if first else mobile.peer.encrypt())
                    check(mobile.peer.encryption and len(tv.device.connections) == 4,
                          "Phone and three accessories must return together")
                async with LabServer(path, commands, mode, saved=state) as server:
                    if record:
                        keys.save(state)
                    record_last[0] = record
                    yield server, SimpleNamespace(radio=mobile or server), tv
                    check(encrypted.stat().st_mode & 0o7777 == 0o600, "Incomplete restart record")
                    calls.append(server.count)
                    images.extend(server.frames)
                    if mobile:
                        await mobile.join()
                # LabServer has killed the service. Now cut the radio.
                # The final Exit ends the last service normally.
                check(server.proc.returncode == (0 if last else -signal.SIGKILL),
                      "Unexpected service exit")
                if tv:
                    await tv.power_cut()

        record_last = [True]

        async def pair(server, phone):
            await server.call(phone.start, rows=2)
            await server.call(phone.pair, server.last["pin"])
            check(server.last["paired"] and server.last["pin"] is None, "Owner not paired")
            state.generation += 1
            state.paired = True
            keys.save(state)

        try:
            async with boot(first=True) as (server, board, tv):
                owner = Phone(board, True) if mobile else WiredPhone(board, False)
                await pair(server, owner)
                before = (await server.call(owner.request, leaf, authorized=True))["ITEMS"][0]
                removed_owner = encrypted.read_bytes()
                server.writer.write(b"r")
                await server.writer.drain()
                await asyncio.wait_for(server.choose(), 12)
                state.generation += 1
                state.paired = False
                keys.save(state)
                replacement = type(owner)(board, owner.bluetooth)
                await pair(server, replacement)
                await server.call(replacement.key, *CODES["home"])
                server.page("home")
                check(not tv or await tv.bonded() == 4, "TV bonds not stored")

            # The supervisor loses this boot's generation in the power cut.
            async with boot(record=False) as (server, board, tv):
                await server.call(replacement.reconnect, board)
                server.page("closed")
                check(server.setup_frames == 0, "Asked the replacement to pair again")
                check(owner.certificate == replacement.certificate, "TV identity changed")
                await server.call(owner.reconnect, board, denied="REQUIRES_PAIRING")
                current = (await server.call(replacement.request, leaf, authorized=True))["ITEMS"][0]
                check(current["VALUE"] == before["VALUE"] and current["HASHVAL"] != before["HASHVAL"],
                      "Old input version was issued again")
                await server.call(replacement.request, leaf, {
                    "VALUE": "HDMI-4", "REQUEST": "MODIFY", "HASHVAL": before["HASHVAL"],
                }, authorized=True, denied="BLOCKED")
                fresh = (await server.call(replacement.request, leaf, authorized=True))["ITEMS"][0]
                check(fresh == current, "Old input request changed the source or version")
                await server.call(replacement.key, *CODES["home"])
                server.page("home")

            async with boot(last=True) as (server, board, tv):
                check(state.generation == keys.load().generation, "Recovered save not recorded")
                await server.call(owner.reconnect, board, denied="REQUIRES_PAIRING")
                await server.call(replacement.reconnect, board)
                server.page("closed")
                check(server.setup_frames == 0, "Lost the replacement after recovery")
                await server.call(replacement.key, *CODES["home"])
                server.page("home")
                await server.call(replacement.key, *CODES["exit"], final=True)
                server.page("closed")

            check(len(images) == 3 and len(set(images)) == 1, "Home changed across TV restarts")
            check(not mobile or mobile.channels == sum(calls), "Missing mobile channel")
            # Replaying the removed owner's record must fail before setup.
            latest = encrypted.read_bytes()
            encrypted.write_bytes(removed_owner)
            async with LabServer(path, commands, mode, saved=keys.load(), expect_refusal=True):
                pass
            check(encrypted.read_bytes() == removed_owner, "Replayed state was overwritten")
            check(latest != removed_owner, "No owner change was saved")
            print(mode, sum(calls), "HTTPS requests over three TV starts, two from storage."
                  + (" Phone and three accessories resumed from stored bonds." if mobile else "")
                  + " One unrecorded save recovered. Removed owner and replayed record refused.")
        finally:
            encrypted.unlink(missing_ok=True)
            for name in ("owner", "bonds.json"):
                (keys.root / name).unlink(missing_ok=True)
            keys.root.rmdir()


async def test(commands):
    path = os.path.join(os.environ["TMPDIR"], "virtual-phone.sock")
    async with LabServer(path, commands, "wifi") as server:
        async def next_stream():
            pass
        await flow(server, server, (), next_stream)
        wifi = server.frames.copy()

    wifi_restart = await restart_owner(path, commands, "wifi")
    await full_restart(path, commands, "wifi")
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
            async with LabServer(path, commands, "bluetooth") as server:
                await flow(server, mobile, channels, connect)
                check(server.frames == wifi, "Bluetooth and Wi-Fi displayed different images")
                check(server.count == mobile.channels, "Wrong LE channel count")
            restarted = await restart_owner(path, commands, "bluetooth", mobile)
            check(restarted == wifi_restart, "Different Home images after restart")
        check(not tv.connections, "Virtual links left open")
    print("The virtual phone reconnected while all three input devices stayed paired.")
    await full_restart(path, commands, "bluetooth")


if __name__ == "__main__":
    # The complete TV restarts take about 25 s more under ARM emulation.
    limit = 120 + (EXPIRY_LIMIT if TEST_IDLE_EXPIRY else 0)
    asyncio.run(asyncio.wait_for(test(sys.argv[1:]), limit))
