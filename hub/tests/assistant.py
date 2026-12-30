# SPDX-License-Identifier: GPL-2.0-or-later
"""Pair and select the real Hub input with Home Assistant's locked client.
Only the lab base gets a direct connection to model its screen and switch.
"""
import asyncio
import json
import socket
import sys
from pathlib import Path

import aiohttp
from vizaio import DeviceType, Vizio, VizioInvalidInputError, is_app_input
from vizaio.apps import BUNDLED_APPS, BUNDLED_AVAILABILITY

TV = Path(sys.argv[1])
SOURCE = "Lumo Hub"


def base(order, **fields):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(3)
        client.connect(str(TV / "base/socket"))
        client.sendall((json.dumps(dict(order=order, **fields)) + "\n").encode())
        result = {}
        with client.makefile("rb") as lines:
            for raw in lines:
                line = json.loads(raw)
                assert "failed" not in line, order
                if "done" in line:
                    return result.get(order)
                result.update(line)
        raise RuntimeError("lab TV disconnected")


async def wait_for(test):
    for _ in range(200):
        if test():
            return
        await asyncio.sleep(0.025)
    raise TimeoutError("The virtual TV did not reach the expected state")


async def exercise(session):
    await wait_for(lambda: all((TV / path).exists() for path in
                               ("base/socket", "hub/socket", "phone/socket", "phones/certificate.json")))

    def remote(token=None):
        return Vizio("127.0.0.1:7345", device_type=DeviceType.TV, auth_token=token,
                     session=session, timeout=4, apps=BUNDLED_APPS, availability=BUNDLED_AVAILABILITY)

    who = dict(device_id="lab-ha")
    pairing = remote()
    start = await pairing.begin_pair(**who, device_name="Home Assistant")
    await wait_for(lambda: (TV / "pin").is_file())
    token = await pairing.finish_pair(**who, challenge=start, pin=(TV / "pin").read_text())
    tv = remote(token)

    async def selected(source):
        assert await tv.get_current_input() == source
        inputs = await tv.get_inputs()
        assert [i.name for i in inputs if i.is_current] == [source]
        return [i.name for i in inputs]

    names = await selected("HDMI-1")
    assert names == [f"HDMI-{i}" for i in range(1, 6)] + [SOURCE]
    assert not is_app_input(SOURCE)
    await tv.set_input("HDMI-5")
    await tv.set_input(SOURCE)
    await selected(SOURCE)
    assert base("screen")["input"] == {"id": "lumohub", "name": SOURCE, "picture": None, "sound": None}
    await wait_for(lambda: base("screen")["hub"]["focus"] == "store")
    await tv.send_key("DOWN")
    await wait_for(lambda: base("screen")["hub"]["focus"] == "settings")
    await tv.send_key("UP")
    await wait_for(lambda: base("screen")["hub"]["focus"] == "store")
    await tv.send_key("OK")
    await wait_for(lambda: base("screen")["hub"]["page"] == "App Store")
    await tv.send_key("BACK")
    await wait_for(lambda: base("screen")["hub"]["focus"] == "store")
    await tv.send_key("OK")
    await wait_for(lambda: base("screen")["hub"]["page"] == "App Store")
    await tv.send_key("EXIT")
    await wait_for(lambda: base("screen")["hub"]["focus"] == "store")
    await tv.send_key("BACK")
    await selected(SOURCE)
    await tv.set_input("HDMI-5")
    await selected("HDMI-5")
    await tv.set_input(SOURCE)
    await tv.set_input("HDMI-2")
    await selected("HDMI-2")
    print("vizaio paired, selected Lumo Hub, kept Hub on Exit and Back, then selected HDMI.")
    base("set", path="lumo/hub", value="Off")
    assert SOURCE not in await selected("HDMI-2")
    try:
        await tv.set_input(SOURCE)
    except VizioInvalidInputError:
        pass
    else:
        raise AssertionError("A switched-off source was still selectable")
    base("set", path="lumo/hub", value="On")
    await remote(token).set_input(SOURCE)
    await selected(SOURCE)
    print("The optional source disappears and returns without pairing again.")


async def main():
    async with aiohttp.ClientSession() as session:
        await exercise(session)


if __name__ == "__main__":
    asyncio.run(main())
