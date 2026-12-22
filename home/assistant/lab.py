#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Home Assistant's own VIZIO library against Lumo's phone service. No TV.

tools/home.sh starts this file in new user, mount, process and network
namespaces. The loopback address in there is the only network, so the library
cannot reach a real TV, VIZIO or a Home Assistant server.

`HomeAssistant` makes the calls of the built-in VIZIO integration in the same
order (homeassistant/components/vizio with vizaio 0.7.1, read on 2026-12-21).
Home Assistant itself is not installed. `Phone` is a plain client of the same
API. Its owner turns the extra on and off and removes it on the TV's own page,
with the keys of the remote. `Television` starts the service and reports what
the TV does. The checks compare that and not a reply alone.

The main question is the rule in docs/board.md: the TV and the phone must not
notice whether this extra is missing, turned off, broken or removed.

usage: lab.py SERVICE RUNNER PROGRAM
SERVICE is lumo-home-network-lab for this PC. PROGRAM is lumo-assistant for the
TV's processor, and RUNNER is QEMU's user mode, which runs it here.
"""
import asyncio
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import aiohttp
from vizaio import (
    AppConfig, DeviceType, Vizio, VizioAuthError, VizioConnectionError, VizioError,
    VizioInvalidInputError, VizioNotFoundError, VizioUnsupportedError, is_app_input,
)
from vizaio.apps import APP_HOME, BUNDLED_APPS, BUNDLED_AVAILABILITY, find_app_name
from vizaio.discovery import async_is_tv, async_resolve_host

HOST, PORT = "127.0.0.1", 7345
SERIAL, FIRMWARE = "LAB0000001", "0.0.1-lab"
INPUTS = "/menu_native/dynamic/tv_settings/devices/current_inputs"
KEYS = {"home": (4, 15), "down": (3, 0), "right": (3, 7), "ok": (3, 2), "exit": (4, 3)}
# From any screen to the page of the first extra. A key too many does nothing.
PAGE = ("home", "down", "right", "right", "ok", "ok")
# home/src/extra.rs: how long Lumo waits, and how many failures it accepts.
PATIENCE, TRIES = 0.5, 3
# Room for a busy computer.
SLACK = 1.5
# Home Assistant shows the TV as not available, and tries again by itself.
GONE = VizioConnectionError
# It asks the person using it to pair again.
PAIR = VizioAuthError


class Checks:
    def __init__(self):
        self.passed = self.failed = 0

    def __call__(self, name, ok, seen=None):
        self.passed += bool(ok)
        self.failed += not ok
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {seen!r}"), flush=True)


check = Checks()


class Television:
    def __init__(self, service, folder):
        listener = socket.create_server((HOST, PORT))
        self.owner, monitor = socket.socketpair()
        self.owner.settimeout(10)
        self.lines = self.owner.makefile("r")
        self.process = subprocess.Popen([service, folder, SERIAL, FIRMWARE], stdin=listener, stdout=monitor)
        listener.close()
        monitor.close()

    def tell(self, do="look", **values):
        """One command of the owner. Returns what the TV does afterwards."""
        self.owner.sendall(json.dumps({"do": do, **values}).encode() + b"\n")
        return json.loads(self.lines.readline())

    def arrived(self):
        """The keys that Home left to the TV since the last command."""
        return [(key["CODESET"], key["CODE"]) for batch in self.tell()["keys"] for key in batch]

    def close(self):
        self.lines.close()
        self.owner.close()
        return self.process.wait(10)


class Phone:
    """Lumo Remote's requests, without Android."""
    def __init__(self, session, television):
        self.session, self.television = session, television
        self.token = self.known = None

    async def request(self, method, path, body=None, token=True):
        headers = {"AUTH": self.token} if self.token and token else {}
        data = None if body is None else json.dumps(body)
        async with self.session.request(method, f"https://{HOST}:{PORT}{path}", data=data,
                                        headers=headers, ssl=False) as reply:
            return json.loads(await reply.text())

    async def about(self):
        """What the TV tells anyone. Lumo Remote finds it at a new address with this."""
        reply = await self.request("GET", "/state/device/deviceinfo", token=False)
        return reply["ITEMS"][0]["VALUE"]

    async def pair(self):
        who = {"DEVICE_ID": "phone", "DEVICE_NAME": "Lumo Remote"}
        start = await self.request("PUT", "/pairing/start", who)
        pin = self.television.tell()["pin"]
        done = await self.request("PUT", "/pairing/pair", {**who, **start["ITEM"], "RESPONSE_VALUE": pin})
        self.token, self.known = done["ITEM"]["AUTH_TOKEN"], await self.about()

    async def press(self, *names):
        """Keys of the remote, one by one. Returns what the TV shows then."""
        for name in names:
            codeset, code = KEYS[name]
            key = {"CODESET": codeset, "CODE": code, "ACTION": "KEYPRESS"}
            await self.request("PUT", "/key_command/", {"KEYLIST": [key]})
        return self.television.tell()

    async def unchanged(self):
        """The same TV, six inputs, and a Home page that opens and closes."""
        same = await self.about() == self.known
        listed = await self.request("GET", INPUTS)
        opened = (await self.press("home"))["page"]
        closed = (await self.press("exit"))["page"]
        return (same, len(listed["ITEMS"][0]["VALUE"]), opened, closed) == (True, 6, "home", "closed")


async def optional(call):
    """Home Assistant leaves out what a TV does not have, but never a lost permission."""
    try:
        return await call
    except VizioAuthError:
        raise
    except VizioError:
        return None


class HomeAssistant:
    """The calls of its setup form (config_flow.py) and of its updates (coordinator.py)."""
    def __init__(self, session, television):
        self.session, self.television, self.token = session, television, None

    def device(self, token=None):
        # It loads VIZIO's list of apps itself and hands it to the library.
        return Vizio(f"{HOST}:{PORT}", device_type=DeviceType.TV, auth_token=token,
                     session=self.session, timeout=8, apps=BUNDLED_APPS,
                     availability=BUNDLED_AVAILABILITY)

    def restart(self):
        """It keeps one client per TV until it restarts or loads the TV again."""
        self.tv, self.aggregate = self.device(self.token), True

    async def set_up(self, wrong=False):
        """Its form for a new TV, and for one that asks to be paired again."""
        host = await async_resolve_host(HOST, session=self.session)
        if not await async_is_tv(host, session=self.session):
            return "not a TV"
        if await optional(self.device().get_serial_number()) != SERIAL:
            return "cannot connect"
        if self.token and await self.outcome(self.device(self.token).ping_auth()) is None:
            self.restart()
            return "no PIN needed"
        who = {"device_id": "pyvizio"}
        start = await optional(self.device().begin_pair(**who, device_name="Vizio SmartCast"))
        if start is None:
            return "cannot connect"
        pin = self.television.tell()["pin"]
        if wrong:
            other = self.device().finish_pair(**who, challenge=start, pin=f"{(int(pin) + 1) % 10000:04}")
            if await self.outcome(other) is not VizioAuthError:
                return "wrong PIN accepted"
        self.token = await self.device().finish_pair(**who, challenge=start, pin=pin)
        self.restart()
        return "paired"

    async def poll(self):
        """One update as it happens every 30 seconds, and what it then shows."""
        if self.aggregate:
            try:
                state = await self.tv.get_state_extended()
                return {"on": state.power_on}
            except (VizioNotFoundError, VizioUnsupportedError):
                self.aggregate = False
        shown = {"on": await self.tv.get_power_state()}
        audio = await optional(self.tv.get_settings("audio")) or {}
        shown.update({name: audio[name].value for name in ("volume", "mute") if name in audio})
        shown["source"] = await optional(self.tv.get_current_input())
        inputs = await optional(self.tv.get_inputs())
        shown["sources"] = inputs and [item.name for item in inputs]
        if inputs and any(is_app_input(item.name) for item in inputs):
            app = await optional(self.tv.get_current_app_config())
            shown["app"] = find_app_name(app, [APP_HOME, *BUNDLED_APPS], availability=BUNDLED_AVAILABILITY)
        return shown

    async def outcome(self, action=None):
        """The error that Home Assistant would get, or nothing."""
        try:
            await (action or self.poll())
        except VizioError as error:
            return type(error)
        return None

    async def outcomes(self):
        """The same for an update now and for the first one after a restart."""
        now = await self.outcome()
        self.restart()
        return now, await self.outcome()


# Like on any TV without the extra: every input that has a name.
SIMPLE = {"on": True, "mute": "On", "volume": 80, "source": "HDMI-1", "app": None,
          "sources": ["CAST", "HDMI-1", "HDMI-2", "HDMI-3", "HDMI-4", "HDMI-5", "COMP"]}
SHOWN = {**SIMPLE, "sources": ["HDMI-1", "HDMI-4", "HDMI-5", "SmartCast"]}


class Folder:
    """The installed extra, as an installer would write it.

    `exec` in the program file turns the shell into QEMU, so the process that
    Lumo starts and stops is the ARM program itself.
    """
    def __init__(self, path, runner, program):
        self.path = path
        self.command = f'exec "{runner}" -cpu cortex-a9 "{program}"'
        self.about = Path(__file__).with_name("extra.json")

    def program(self, command=None):
        """A new file under the old name, because the old one may still be running."""
        new = self.path / "new"
        new.write_text(f"#!/bin/sh\n{command or self.command}\n")
        new.chmod(0o755)
        new.replace(self.path / json.loads(self.about.read_text())["program"])

    def install(self):
        self.path.mkdir()
        self.program()
        shutil.copyfile(self.about, self.path / self.about.name)


def state(seen):
    """What the page says about the only extra: its name, the choice, whether it works."""
    return next(((row["name"], row["on"], row["works"]) for row in seen["extras"]), None)


def alive(process):
    return process is not None and Path(f"/proc/{process}").exists()


async def without(television, phone, assistant, folder):
    print("The extra is not installed")
    await phone.pair()
    check("a phone pairs and works", await phone.unchanged())
    known = phone.known["SYSTEM_INFO"]
    check("the TV tells anyone its serial number, as the phone needs it",
          known == {"SERIAL_NUMBER": SERIAL, "VERSION": FIRMWARE}, known)
    done = await assistant.set_up(wrong=True)
    check("Home Assistant can pair like a phone. It needs the right PIN from the TV", done == "paired", done)
    shown = await assistant.poll()
    check("it then sees power, volume, mute and every input", shown == SIMPLE, shown)
    await assistant.tv.volume_up()
    keys = television.arrived()
    check("its keys work", keys == [(5, 1)], keys)
    for name, chosen in (("HDMI-5", "hdmi5"), ("HDMI-1", "hdmi1")):
        await assistant.tv.set_input(name)
        check(f"and it switches to {name}", television.tell()["input"] == chosen)
    error = await assistant.outcome(assistant.tv.set_input("HDMI-2"))
    seen = television.tell()
    check("an input that the owner has hidden is refused", error and seen["input"] == "hdmi1", (error, seen["input"]))
    error = await assistant.outcome(assistant.tv.launch_app(APP_HOME.name))
    page = television.tell()["page"]
    check("and so is its SmartCast Home", error and page == "closed", (error, page))
    done = await assistant.set_up()
    check("its setup form accepts the same permission again", done == "no PIN needed", done)
    seen = television.tell()
    check("nothing extra runs, and Home has no page for it", (seen["extras"], seen["process"]) == ([], None), seen)


async def installed(television, phone, assistant, folder):
    print("The extra is installed")
    folder.install()
    shown = await assistant.poll()
    check("without a new PIN, Home Assistant now lists only the inputs that it can choose", shown == SHOWN, shown)
    seen = television.tell()
    check("the owner sees it on the TV", state(seen) == ("Home Assistant", True, True), seen["extras"])
    check("both permissions exist side by side", seen["clients"] == ["phone", "pyvizio"], seen["clients"])
    done = await assistant.set_up()
    check("its setup form accepts the same permission again", done == "no PIN needed", done)
    check("the phone sees the same TV and works", await phone.unchanged())


async def control(television, phone, assistant, folder):
    print("Home Assistant controls the TV")
    tv = assistant.tv
    await tv.set_input("HDMI-5")
    seen, shown = television.tell(), await assistant.poll()
    check("it switches to HDMI-5", (seen["input"], shown["source"]) == ("hdmi5", "HDMI-5"), (seen, shown))
    await tv.set_input("HDMI-1")
    check("and back to HDMI-1", television.tell()["input"] == "hdmi1")
    await tv.set_input("Desk")
    check("an input also answers to the owner's own name", television.tell()["input"] == "hdmi5")
    for name in ("HDMI-2", "HDMI-3"):
        error = await assistant.outcome(tv.set_input(name))
        check(f"{name}, which is hidden or off, is not offered", error is VizioInvalidInputError, error)
    await tv.launch_app(APP_HOME.name)
    check("its SmartCast Home opens Lumo Home", television.tell()["page"] == "home")
    error = await assistant.outcome(tv.launch_app("Netflix"))
    seen = television.tell()
    check("an app that Lumo does not have is refused", error and seen["page"] == "home", (error, seen))
    await tv.launch_app_config(AppConfig("demo", 5, None))
    seen, current = television.tell(), await tv.get_current_app_config()
    check("a Lumo page opens as an app", (seen["page"], current.app_id) == ("guide", "demo"), (seen, current))
    await tv.send_key("EXIT")
    check("Exit closes it", television.tell()["page"] == "closed")
    for name, action, codes in (
            ("on", tv.power_on(), [(11, 1)]), ("off", tv.power_off(), [(11, 0)]),
            ("volume up by two", tv.volume_up(2), [(5, 1), (5, 1)]), ("volume down", tv.volume_down(), [(5, 0)]),
            ("mute while muted", tv.mute(), []), ("unmute", tv.unmute(), [(5, 4)]),
            ("next channel", tv.send_key("CH_UP"), [(8, 1)]), ("previous channel", tv.send_key("CH_DOWN"), [(8, 0)]),
            ("play", tv.send_key("PLAY"), [(2, 3)]), ("pause", tv.send_key("PAUSE"), [(2, 2)])):
        await action
        keys = television.arrived()
        check(f"the TV gets the right key for {name}", keys == codes, keys)
    # Its digits are keys of TVs with a tuner. This one only takes them as typed text.
    codes = {name: tuple(tv.profile.keymap[name]) for name in sorted(tv.available_keys)}
    wanted = [code for code in codes.values() if code[0] != 0]
    for name, code in codes.items():
        if code in wanted:
            await tv.send_key(name)
    sent = television.arrived()
    check(f"the other {len(wanted)} keys of its remote arrive unchanged", sent == wanted, (sent, wanted))
    error = await assistant.outcome(tv.send_key("NUM_1"))
    sent = television.arrived()
    check("a key that this TV does not have is refused", error and not sent, (error, sent))
    await tv.send_text("Hi")
    typed = "".join(chr(code) for codeset, code in television.arrived() if codeset == 0)
    check("typed text arrives", typed == "Hi", typed)
    await tv.set_volume(20)
    shown = await assistant.poll()
    check("a volume number arrives", shown["volume"] == 20, shown)
    await tv.set_volume(SIMPLE["volume"])
    check("the phone sees the same TV and works", await phone.unchanged())


async def off(television, phone, assistant, folder):
    print("The owner turns it off, with the keys of the phone")
    process = television.tell()["process"]
    check("the program was running", alive(process), process)
    seen = await phone.press(*PAGE, "ok")
    check("the page shows that it is off", (seen["page"], state(seen)) == ("extras", ("Home Assistant", False, True)), seen)
    check("it stopped at once", seen["process"] is None and not alive(process), seen)
    await phone.press("exit")
    errors = await assistant.outcomes()
    check("Home Assistant shows the TV as not available, not as off", errors == (GONE, GONE), errors)
    done = await assistant.set_up()
    seen = television.tell()
    check("it cannot pair again, and no PIN appears", (done, seen["pin"]) == ("cannot connect", None), (done, seen))
    check("the phone sees the same TV and works", await phone.unchanged())
    check("the permission is kept and nothing runs",
          (seen["clients"], seen["process"]) == (["phone", "pyvizio"], None), seen)
    await phone.press(*PAGE, "ok", "exit")
    shown = await assistant.poll()
    check("turned on again, it works without a new PIN", shown["sources"] == SHOWN["sources"], shown)
    # Its remote has the same keys. The last one ends its own program.
    await assistant.tv.launch_app(APP_HOME.name)
    for key in ("DOWN", "RIGHT", "RIGHT", "OK", "OK"):
        await assistant.tv.send_key(key)
    error = await assistant.outcome(assistant.tv.send_key("OK"))
    seen = television.tell()
    check("it can even turn itself off, and still gets its answer",
          (error, state(seen), seen["process"]) == (None, ("Home Assistant", False, True), None), (error, seen))
    await phone.press("exit", *PAGE, "ok", "exit")


async def broken(television, phone, assistant, folder):
    print("The program fails")
    # The program starts with the first request.
    await assistant.poll()
    os.kill(television.tell()["process"], signal.SIGKILL)
    errors = await assistant.outcome(), await assistant.outcome()
    check("after a crash one update is lost, and the next one works", errors == (GONE, None), errors)
    os.kill(television.tell()["process"], signal.SIGSTOP)
    # The first try meets a program that hangs. The next ones start a program
    # that never says a word.
    folder.program("exec sleep 60")
    for number in range(1, TRIES + 1):
        began = time.monotonic()
        error = await assistant.outcome()
        waited = time.monotonic() - began
        check(f"failure {number} of {TRIES}: Lumo gives up after half a second",
              error is GONE and PATIENCE <= waited < PATIENCE + SLACK, (error, waited))
        check("the phone sees the same TV and works", await phone.unchanged())
    seen = television.tell()
    check("then the program gets a rest, and the page says that it does not work",
          (state(seen), seen["process"]) == (("Home Assistant", True, False), None), seen)
    began = time.monotonic()
    error = await assistant.outcome()
    check("and nobody waits for it", error is GONE and time.monotonic() - began < PATIENCE, error)
    folder.program()
    await phone.press(*PAGE, "ok", "ok", "ok", "exit")
    error = await assistant.outcome()
    check("repaired, turned off and on again, it works", error is None, error)


async def removed(television, phone, assistant, folder):
    print("The owner removes it, with the keys of the phone")
    television.tell("forget", client="pyvizio")
    errors = await assistant.outcomes()
    check("without its permission, Home Assistant asks to pair again", errors == (PAIR, PAIR), errors)
    done = await assistant.set_up()
    check("that works", done == "paired", done)
    await assistant.poll()
    process = television.tell()["process"]
    check("the program runs again", alive(process), process)
    seen = await phone.press(*PAGE, "down", "ok", "ok")
    check("the TV asks first, and OK alone keeps it",
          (state(seen), alive(process), folder.path.exists()) == (("Home Assistant", True, True), True, True), seen)
    seen = await phone.press("down", "ok", "down", "ok")
    check("its folder, its process and its permission are gone",
          (folder.path.exists(), alive(process), seen["clients"], seen["extras"])
          == (False, False, ["phone"], []), seen)
    check("Home says so and has no page for it any more", (seen["page"], seen["notice"]) == ("home", "removed"), seen)
    await phone.press("exit")
    errors = await assistant.outcomes()
    check("Home Assistant has no access without a new PIN", errors == (PAIR, PAIR), errors)
    check("the phone sees the same TV and works", await phone.unchanged())


async def main(service, folder):
    """Every part begins with what the one before it has left."""
    television = Television(service, folder.path)
    try:
        async with aiohttp.ClientSession() as session:
            phone, assistant = Phone(session, television), HomeAssistant(session, television)
            for part in (without, installed, control, off, broken, removed):
                await part(television, phone, assistant, folder)
        check("the service ran to the end", television.process.poll() is None)
    finally:
        code = television.close()
    check("and ended cleanly", code == 0, code)


if __name__ == "__main__":
    subprocess.run(["ip", "link", "set", "lo", "up"], check=True)
    if [name for _, name in socket.if_nameindex()] != ["lo"]:
        raise SystemExit("This lab needs a network of its own")
    with tempfile.TemporaryDirectory() as scratch:
        asyncio.run(main(sys.argv[1], Folder(Path(scratch) / "assistant", *sys.argv[2:])))
    print(f"{check.passed} passed, {check.failed} failed")
    sys.exit(bool(check.failed))
