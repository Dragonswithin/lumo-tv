# SPDX-License-Identifier: GPL-2.0-or-later
"""The local stdio interface to a permitted Player visit. Separate network and synthetic viewer only."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import select
import socket
import subprocess

from check_helpers import require
from player_service import DOOR, detail, feedback, jellyfin, media, notice, page, player, send, visit

MCP = ["/player", "mcp", "run=/work/run"]


class Client:
    def __init__(self, process):
        self.process = process
        self.serial = 0

    def send(self, method, **params):
        self.serial += 1
        request = {"jsonrpc": "2.0", "id": self.serial, "method": method, "params": params}
        self.process.stdin.write(json.dumps(request).encode() + b"\n")
        self.process.stdin.flush()

    def read(self):
        require(select.select([self.process.stdout], [], [], 12)[0], "Missing stdio reply")
        reply = json.loads(self.process.stdout.readline(131072))
        require(reply["id"] == self.serial, "Wrong request ID")
        return reply["result"]

    def request(self, name, **args):
        self.send("tools/call", name=name, arguments=args)

    def call(self, name, **args):
        self.request(name, **args)
        return self.result()

    def result(self):
        data = self.read()["structuredContent"]
        text = json.dumps(data)
        for private in ("127.0.0.1", "QuickConnect", "AccessToken", "Guest", "/work/"):
            require(private not in text, "Unexpected private information")
        return data

    def change(self, action, item, **args):
        preview = self.call("player_plan", action=action, id=item, **args)
        require(preview["requires_confirmation"], "Plan missing confirmation")
        self.request("player_apply", plan=preview["plan"], confirm=True)
        return preview["plan"]


@contextmanager
def attached(edit):
    with subprocess.Popen(MCP, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
        try:
            client = Client(process)
            client.send("initialize")
            require(client.read()["serverInfo"]["name"] == "lumo-player", "Wrong inspector")
            client.send("tools/list")
            tools = client.read()["tools"]
            require(len(tools) == (7 if edit else 5), "Access level ignored")
            require(client.call("player_status")["can_control"] == edit, "Wrong permissions")
            yield client
        finally:
            process.stdin.close()
            try:
                process.wait(timeout=4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        require(process.returncode == 0, "Inspector refused to close")


def inspect():
    require(subprocess.run(MCP, input=b"", capture_output=True, timeout=3).returncode != 0,
            "Private library exposed by default")
    page("access")
    page("access", "read")
    with attached(False) as read:
        require(page("access")["connections"]["fact"] == "1", "Missing attached count")
        folder = read.call("player_home")["folders"]["items"][0]
        require(read.call("player_list", id=folder["id"])["available"] == 2, "Wrong library")
        item = read.call("player_search", query="Fog")["items"][0]["id"]
        title = read.call("player_title", id=item)
        require(title["item"]["name"] == "Fog", "Wrong title")
        require("error" in read.call("player_plan", id=item, action="start"), "Read-only plan")
        page("access", "control")
        require(read.call("player_status")["error"] == "disconnected", "Permission change kept client")
        return item, title["tracks"][0]["number"]


def run_film(client, door, control, notices, item, track):
    require(client.call("player_plan", action="start", id=item)["error"] == "not_available",
            "An unopened title was playable")
    jellyfin()
    name = detail()
    page(name)
    preview = client.call("player_plan", action="start", id=item)
    stale = preview["plan"]
    require(client.call("player_apply", plan=stale, confirm=False)["error"] == "confirmation_required",
            "Missing confirmation ignored")
    page("home")
    require(client.call("player_apply", plan=stale, confirm=True)["error"] == "stale_plan",
            "An earlier page remained active")
    jellyfin()
    page(name)
    key = client.change("start", item)
    with door.accept()[0] as peer, peer.makefile("rb") as source:
        peer.settimeout(5)
        number, kind, start = media(source)
        require((kind, start) == (1, 0), "Missing first picture")
        feedback(peer, number, 14)
        for _ in range(8):
            if media(source)[1] == 3:
                break
        else:
            raise RuntimeError("Missing video")
        feedback(peer, number, 10)
        feedback(peer, number, 7, 120_000)
        require(client.result()["after"]["playing"]["state"] == "plays", "Start was not verified")
        require(client.call("player_apply", plan=key, confirm=True)["error"] == "no_plan", "Reused plan")
        client.change("subtitles", item, track=track)
        require(client.result()["after"]["playing"]["subtitles"] == track, "Text was not selected")
        client.change("subtitles_off", item)
        require(client.result()["after"]["playing"]["subtitles"] is None, "Text stayed selected")
        client.change("pause", item)
        for _ in range(100):
            if media(source)[1] == 4:
                break
        else:
            raise RuntimeError("Pause did not reach the media socket")
        require(not select.select([client.process.stdout], [], [], .05)[0], "Premature confirmation")
        feedback(peer, number, 11, 200_000)
        require(client.result()["after"]["playing"]["state"] == "paused", "Pause unverified")
        notice(notices, "film", "paused", taken=0)
        client.change("seek", item, position_ms=4500)
        for _ in range(100):
            stream, kind, pts = media(source)
            if kind == 1 and stream != number:
                require(pts == 4_500_000, "Bad jump")
                break
        else:
            raise RuntimeError("No second stream")
        feedback(peer, stream, 10)
        feedback(peer, stream, 11, 4_500_000)
        require(client.result()["after"]["playing"]["position_ms"] == 4500, "Jump unverified")
        old = client.call("player_plan", action="stop", id=item)["plan"]
        send(control, order="play")
        notice(notices, "film", "waits", taken=1)
        require(client.call("player_apply", plan=old, confirm=True)["error"] == "stale_plan",
                "The remote did not invalidate the plan")
        feedback(peer, stream, 7, 4_700_000)
        notice(notices, "film", "plays", taken=1)
        client.change("stop", item)
        require(client.result()["after"]["playing"] is None, "Stop failed")


def run(viewer):
    require(os.getenv("LUMO_TEST_LIBRARY") == "isolated" and Path.cwd() == Path("/work"), "Use the lab")
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as door, player():
        door.bind(DOOR)
        door.listen(1)
        door.settimeout(5)
        with visit() as (control, notices):
            require("address" in jellyfin(), "Missing picker")
            code = page("setup", "address", "127.0.0.1:8096")["code"]["fact"]
            require(len(code) == 6 and code.isascii() and code.isdigit(), "No test code")
            require(viewer.request(f"/QuickConnect/Authorize?code={code}", {}) is True, "Cannot authorize")
            require("refresh" in page() and "search" in jellyfin(), "Missing library")
            item, track = inspect()
            with attached(True) as client:
                run_film(client, door, control, notices, item, track)
                page("access")
                page("access", "off")
                require(client.call("player_status")["error"] == "disconnected", "Off kept connection")
            page("access")
            page("access", "read")
            with attached(False) as client:
                notices.close()
                control.close()
                with visit(9):
                    require("search" in jellyfin(ticket=9), "Unable to open a new visit")
                    require(client.call("player_status")["error"] == "disconnected", "Visit crossed sessions")
                    with attached(False):
                        page("access", ticket=9)
                        page("access", "control", ticket=9)
    # A new service has only the private settings folder in common.
    with player(), visit():
        page()
        with attached(True) as first, attached(True) as second:
            page("access")
            page("access", "off")
            for client in (first, second):
                require(client.call("player_status")["error"] == "disconnected", "Off kept connection")
        require(subprocess.run(MCP, input=b"", capture_output=True, timeout=3).returncode != 0,
                "Off allowed a new connection")
    with player(), visit():
        page()
        require(subprocess.run(MCP, input=b"", capture_output=True, timeout=3).returncode != 0,
                "Off did not survive a service restart")
    print("Player live MCP with disposable Jellyfin passed. Five reads, seven tools with permission.")
    print("Verified plan guards, feedback, remote priority, revocation and saved access across restarts.")
