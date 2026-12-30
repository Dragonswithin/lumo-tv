# SPDX-License-Identifier: GPL-2.0-or-later
"""An optional real Home Assistant Core setup in the isolated lab.

Discover the ephemeral Lumo TV, pair with its own PIN, then use the
media player entity and the remote service. Never open an existing profile.
"""
import asyncio
from importlib.metadata import version
import os
from pathlib import Path

from homeassistant import bootstrap, runner
from homeassistant.const import CONF_ACCESS_TOKEN, CONF_HOST, CONF_NAME, CONF_PIN

from assistant import SOURCE, TV, base, wait_for


def displayed(focus):
    hub = base("screen").get("hub") or {}
    return hub.get("ready") and hub.get("focus") == focus


async def guide_step(key, focus):
    """Use the viewer's remote on the virtual TV before Core is paired."""
    base("press", key=key)
    await wait_for(lambda: displayed(focus))


async def setup_tv(hass):
    flow = hass.config_entries.flow
    for key, focus in (("home", "store"), ("down", "settings"), ("ok", "edit"),
                       ("down", "apps"), ("down", "tvtools"), ("down", "guide"),
                       ("down", "assistant"), ("ok", "phone"), ("down", "add")):
        await guide_step(key, focus)
    assert base("screen")["hub"]["page"] == "Home Assistant"

    def discovered():
        return [f for f in flow.async_progress_by_handler("vizio")
                if f["context"]["source"] == "zeroconf" and f.get("step_id") == "user"]

    async with asyncio.timeout(35):
        while not discovered():
            await asyncio.sleep(0.2)
    first, = discovered()
    assert first.get("step_id") == "user"
    # Use the discovered name and address just as a viewer would. Typing
    # both here would hide a broken or misleading discovery prompt.
    form = await flow.async_configure(first["flow_id"])
    defaults = form["data_schema"]({})
    assert defaults[CONF_NAME] == base("state")["name"] == "Lumo TV"
    assert defaults[CONF_HOST] == "192.0.2.2:7345"
    assert not defaults.get(CONF_ACCESS_TOKEN)
    print("Home Assistant discovered Lumo TV by its network name and address.")
    await guide_step("ok", "pair")
    pair = await flow.async_configure(first["flow_id"], {
        CONF_NAME: defaults[CONF_NAME],
        CONF_HOST: defaults[CONF_HOST],
        CONF_ACCESS_TOKEN: "",
    })
    assert pair.get("step_id") == "pair_tv", pair.get("errors")
    await wait_for(lambda: (TV / "pin").exists())
    screen = base("screen")
    assert screen["pairing"] and not screen["hub"]["ready"]
    assert screen["hub"]["focus"] == "pair"
    pin = await asyncio.to_thread((TV / "pin").read_text)
    ready = await flow.async_configure(pair["flow_id"], {CONF_PIN: pin})
    assert ready.get("step_id") == "pairing_complete", ready.get("errors")
    # The PIN can leave the service before its panel has faded away.
    # Wait for the TV to present the guide before pressing OK again.
    await wait_for(lambda: displayed("pair"))
    assert not base("screen")["pairing"]
    await guide_step("ok", "source")
    await guide_step("exit", "store")
    assert base("screen")["input"]["id"] == "lumohub"
    finish = await flow.async_configure(ready["flow_id"], {})
    assert finish["type"] == "create_entry"
    assert finish["result"].title == "Lumo TV"
    await hass.async_block_till_done()
    print("Home Assistant paired with a fresh on-screen PIN.")
    return finish["result"]


async def use_tv(hass):
    player, = hass.states.async_entity_ids("media_player")
    remote, = hass.states.async_entity_ids("remote")

    def attr(name):
        return hass.states.get(player).attributes.get(name)

    async def refresh(name, offered=True):
        # A service call can finish between polls. Use the same explicit
        # refresh available in Home Assistant, not a write to the entity.
        await hass.services.async_call("homeassistant", "update_entity",
                                       {"entity_id": player}, blocking=True)
        # Core coalesces repeated refreshes. Allow one ordinary poll too.
        async with asyncio.timeout(36):
            while attr("source") != name or (SOURCE in (attr("source_list") or [])) != offered:
                await asyncio.sleep(0.1)

    async def select(name):
        await hass.services.async_call("media_player", "select_source",
                                       {"entity_id": player, "source": name}, blocking=True)
        await refresh(name)
        print("Media player confirmed", name)

    async def key(name, check):
        await hass.services.async_call("remote", "send_command",
                                       {"entity_id": remote, "command": [name]}, blocking=True)
        await wait_for(lambda: (screen := base("screen")).get("hub") and check(screen))

    assert SOURCE in attr("source_list")
    assert attr("source") == SOURCE
    await select("HDMI-5")
    await select(SOURCE)
    assert base("screen")["input"] == {"id": "lumohub", "name": SOURCE, "picture": None, "sound": None}
    assert base("screen")["hub"]["page"] == "Apps and inputs"
    await key("DOWN", lambda s: s["hub"]["focus"] == "settings" and s["hub"]["ready"])
    await key("UP", lambda s: s["hub"]["focus"] == "store" and s["hub"]["ready"])
    await key("OK", lambda s: s["hub"]["page"] == "App Store" and s["hub"]["ready"])
    await key("BACK", lambda s: s["hub"]["focus"] == "store" and s["hub"]["ready"])
    await key("OK", lambda s: s["hub"]["page"] == "App Store" and s["hub"]["ready"])
    await key("EXIT", lambda s: s["hub"]["focus"] == "store" and s["hub"]["ready"])
    await key("BACK", lambda s: s["input"]["id"] == "lumohub" and s["hub"]["focus"] == "store")
    await refresh(SOURCE)
    await select("HDMI-1")
    print("Hub stayed selected across the store, Exit and Back until an explicit HDMI selection.")
    base("set", path="lumo/hub", value="Off")
    await refresh("HDMI-1", offered=False)
    base("set", path="lumo/hub", value="On")
    await refresh("HDMI-1")
    print("Core removed and restored the optional source without a second pairing.")


async def main():
    assert TV == Path(os.environ["HOME"])
    interfaces = Path("/proc/net/dev").read_text().splitlines()[2:]
    assert {line.split(":")[0].strip() for line in interfaces} == {"lo", "lumolab"}
    await wait_for(lambda: all((TV / path).exists() for path in
                               ("base/socket", "hub/socket", "phone/socket", "phones/certificate.json")))
    folder = TV / "core"
    folder.mkdir(mode=0o700)
    (folder / "configuration.yaml").write_text(
        "homeassistant:\n  name: Lab\n  time_zone: UTC\n"
        "http:\n  server_host: 127.0.0.1\nzeroconf:\n"
    )
    print("Home Assistant Core", version("homeassistant"))
    config = runner.RuntimeConfig(config_dir=str(folder), skip_pip=True, log_no_color=True)
    hass = await bootstrap.async_setup_hass(config)
    assert hass is not None
    try:
        await hass.async_start()
        entry = await setup_tv(hass)
        await use_tv(hass)
        assert await hass.config_entries.async_unload(entry.entry_id)
    finally:
        await hass.async_stop(force=True)


if __name__ == "__main__":
    asyncio.run(main(), loop_factory=runner.create_event_loop)
