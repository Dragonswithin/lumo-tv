#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Home Assistant's own VIZIO library against Lumo's phone service. No TV.

tools/home.sh starts this file in new user, mount, process and network
namespaces. The loopback address in there is the only network, so the library
cannot reach a real TV, VIZIO or a Home Assistant server.

`HomeAssistant` makes the calls of the built-in VIZIO integration in the same
order (homeassistant/components/vizio with vizaio 0.7.1, read on 2026-12-21).
Home Assistant itself is not installed. `Phone` is a plain client of the same
API. `Television` starts the service and stands for the owner in front of the TV.
It reports what the TV does. The checks compare that and not a reply alone.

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
INPUTS, KEYS = "/menu_native/dynamic/tv_settings/devices/current_inputs", "/key_command/"
HOME = {"KEYLIST": [{"CODESET": 4, "CODE": 15, "ACTION": "KEYPRESS"}]}
EXIT = {"KEYLIST": [{"CODESET": 4, "CODE": 3, "ACTION": "KEYPRESS"}]}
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
        """The keys that reached the TV itself since the last command."""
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

    async def unchanged(self):
        """The same TV, six inputs, and a Home page that opens and closes."""
        same = await self.about() == self.known
        listed = await self.request("GET", INPUTS)
        await self.request("PUT", KEYS, HOME)
        opened = self.television.tell()["page"]
        await self.request("PUT", KEYS, EXIT)
        closed = self.television.tell()["page"]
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


# Like on any TV without the extra: power, sound and the current input.
SIMPLE = {"on": True, "mute": "On", "volume": 80, "source": "HDMI-1", "sources": None}
SHOWN = {**SIMPLE, "sources": ["HDMI-1", "HDMI-4", "HDMI-5", "SmartCast"], "app": "_NO_APP_RUNNING"}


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
    check("it then sees power, volume, mute and the current input", shown == SIMPLE, shown)
    await assistant.tv.volume_up()
    keys = television.arrived()
    check("and its keys work", keys == [(5, 1)], keys)
    error = await assistant.outcome(assistant.tv.set_input("HDMI-5"))
    seen = television.tell()
    check("but it cannot choose an input", error and seen["input"] == "hdmi1", (error, seen["input"]))
    error = await assistant.outcome(assistant.tv.launch_app(APP_HOME.name))
    page = television.tell()["page"]
    check("or open its SmartCast Home", error and page == "closed", (error, page))
    done = await assistant.set_up()
    check("and its setup form needs a new PIN although it is paired", done == "paired", done)
    seen = television.tell()
    check("nothing extra runs", seen["extra"] == {"name": None, "available": False, "process": None}, seen)


async def installed(television, phone, assistant, folder):
    print("The extra is installed")
    folder.install()
    shown = await assistant.poll()
    check("without a new PIN, Home Assistant now lists the inputs", shown == SHOWN, shown)
    seen = television.tell()
    check("the owner sees what it is called", seen["extra"]["name"] == "Home Assistant", seen["extra"])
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
    names = sorted(tv.available_keys)
    for name in names:
        await tv.send_key(name)
    sent, wanted = television.arrived(), [tuple(tv.profile.keymap[name]) for name in names]
    check(f"all {len(wanted)} keys of its remote arrive unchanged", sent == wanted, (sent, wanted))
    await tv.send_text("Hi")
    typed = "".join(chr(code) for codeset, code in television.arrived() if codeset == 0)
    check("typed text arrives", typed == "Hi", typed)
    error = await assistant.outcome(tv.set_volume(20))
    check("still open: a volume number is refused and not reported as done", error, error)
    check("the phone sees the same TV and works", await phone.unchanged())


async def off(television, phone, assistant, folder):
    print("The owner turns it off")
    process = television.tell()["extra"]["process"]
    check("the program was running", alive(process), process)
    seen = television.tell("turn", on=False)
    check("it stops at once", seen["extra"]["process"] is None and not alive(process), seen["extra"])
    errors = await assistant.outcomes()
    check("Home Assistant shows the TV as not available, not as off", errors == (GONE, GONE), errors)
    done = await assistant.set_up()
    seen = television.tell()
    check("it cannot pair again, and no PIN appears", (done, seen["pin"]) == ("cannot connect", None), (done, seen))
    check("the phone sees the same TV and works", await phone.unchanged())
    check("the permission is kept and nothing runs",
          (seen["clients"], seen["extra"]["process"]) == (["phone", "pyvizio"], None), seen)
    television.tell("turn", on=True)
    shown = await assistant.poll()
    check("turned on again, it works without a new PIN", shown["sources"] == SHOWN["sources"], shown)


async def broken(television, phone, assistant, folder):
    print("The program fails")
    os.kill(television.tell()["extra"]["process"], signal.SIGKILL)
    errors = await assistant.outcome(), await assistant.outcome()
    check("after a crash one update is lost, and the next one works", errors == (GONE, None), errors)
    os.kill(television.tell()["extra"]["process"], signal.SIGSTOP)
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
    seen = television.tell()["extra"]
    check("then the program gets a rest", (seen["available"], seen["process"]) == (False, None), seen)
    began = time.monotonic()
    error = await assistant.outcome()
    check("and nobody waits for it", error is GONE and time.monotonic() - began < PATIENCE, error)
    folder.program()
    television.tell("turn", on=True)
    error = await assistant.outcome()
    check("repaired and turned on, it works again", error is None, error)


async def removed(television, phone, assistant, folder):
    print("The owner removes it")
    television.tell("forget", client="pyvizio")
    errors = await assistant.outcomes()
    check("without its permission, Home Assistant asks to pair again", errors == (PAIR, PAIR), errors)
    done = await assistant.set_up()
    check("that works", done == "paired", done)
    await assistant.poll()
    await phone.request("PUT", KEYS, HOME)
    process = television.tell()["extra"]["process"]
    check("the program runs again", alive(process), process)
    seen = television.tell("remove")
    check("its folder, its process and its permission are gone",
          (folder.path.exists(), alive(process), seen["clients"], seen["extra"]["name"])
          == (False, False, ["phone"], None), seen)
    check("the page that the phone had opened stays open", seen["page"] == "home", seen["page"])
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
