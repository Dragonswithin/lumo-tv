# SPDX-License-Identifier: GPL-2.0-or-later
"""fixture.py FILE ADDRESS PIN: put the answers of lumo-phone into the fixture of Lumo Remote's
own LumoTvContractTest, so that this test checks them without a change.

FILE is the fixture in a copy of the app, and PIN the file with the number on the screen. What
that test does not ask a TV for stays as it was: the words for a busy TV and an old number, and
the Bluetooth part.
"""
import http.client
import json
import ssl
import sys
import time
from pathlib import Path

LIVE = "/menu_native/dynamic/tv_settings/devices/"
KEYS = ("right", "ok", "volume", "home")


def main(file, address, screen):
    fixture = json.loads(file.read_text())
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname, context.verify_mode = False, ssl.CERT_NONE
    tv = http.client.HTTPSConnection(address, fixture["port"], timeout=10, context=context)
    headers = {}

    def ask(path, body=None, result="SUCCESS"):
        text = None if body is None else json.dumps(body)
        tv.request("GET" if body is None else "PUT", path, text, headers)
        reply = json.loads(tv.getresponse().read())
        if reply["STATUS"]["RESULT"] != result:
            raise SystemExit(f"{path}: {reply['STATUS']}")
        return reply

    def choose(value):
        number = ask(LIVE + "current_input")["ITEMS"][0]["HASHVAL"]
        body = {"REQUEST": "MODIFY", "HASHVAL": number, "VALUE": value}
        return body, ask(LIVE + "current_input", body)

    phone = fixture["identity"]
    new = {"info": ask("/state/device/deviceinfo"), "power": ask("/state/device/power_mode")}
    ask("/pairing/start", phone)
    new["cancel"] = ask("/pairing/cancel", phone)
    new["challenge"] = ask("/pairing/start", phone)
    while not screen.exists():
        time.sleep(0.02)
    pin = {"RESPONSE_VALUE": screen.read_text()}
    new["paired"] = ask("/pairing/pair", {**phone, **new["challenge"]["ITEM"], **pin})
    headers["AUTH"] = new["paired"]["ITEM"]["AUTH_TOKEN"]
    new["paired"]["ITEM"]["AUTH_TOKEN"] = "<synthetic>"
    new["initial"] = ask(LIVE + "current_inputs")
    new["success"] = choose("hdmi2")[1]
    new["current"] = ask(LIVE + "current_input")
    new["modify"] = choose(fixture["modify"]["VALUE"])[0]
    new["selected"] = ask(LIVE + "current_inputs")
    terms = "/menu_native/dynamic/tv_settings/cast/tos_accepted"
    new["unsupported"] = ask(terms, result="URI_NOT_FOUND")
    for name in KEYS:
        ask("/key_command/", fixture[name])
    # Home is asynchronous. Use the hash of the displayed source, and
    # exercise both of the lists consumed by the phone and automation.
    if any(item["CNAME"] == "lumohub" for item in new["initial"]["ITEMS"][0]["VALUE"]):
        end = time.monotonic() + 3
        while ask(LIVE + "current_input")["ITEMS"][0]["VALUE"] != "Lumo Hub":
            if time.monotonic() > end:
                raise SystemExit("Home never reached the Hub screen")
            time.sleep(0.02)
        assert [item["CNAME"] for item in ask(LIVE + "current_inputs")["ITEMS"][0]["VALUE"]
                if item["SELECTED"]] == ["lumohub"]
        assert sum(item["CNAME"] == "lumohub" for item in ask(LIVE + "name_input")["ITEMS"]) == 1
    choose("hdmi1")
    if not new.keys() <= fixture.keys():
        raise SystemExit("Lumo Remote has another fixture now")
    file.write_text(json.dumps(fixture | new, ensure_ascii=False, indent=1))


main(Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]))
