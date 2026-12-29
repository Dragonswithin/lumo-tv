# SPDX-License-Identifier: GPL-2.0-or-later
"""Only run in the network and file namespace of make check-player-arm."""
import json
import os
from pathlib import Path
import select
import socket
import subprocess

PLAYER = ["/runner", "-cpu", "cortex-a9", "/player"]
RUN = Path("/work/run")
SETTINGS = Path("/work/settings")


def require(good, message):
    if not good:
        raise RuntimeError(message)


def sample():
    calls = []
    for method, params in (("initialize", {}), ("tools/list", {}),
                           ("tools/call", {"name": "player_status", "arguments": {}})):
        calls.append(json.dumps({"jsonrpc": "2.0", "id": len(calls) + 1, "method": method, "params": params}))
    replies = subprocess.check_output(PLAYER + ["mcp"], input="\n".join(calls) + "\n", text=True, timeout=15)
    hello, tools, report = (json.loads(line)["result"] for line in replies.splitlines())
    require(hello["serverInfo"]["name"] == "lumo-player", "Wrong server")
    require(len(tools["tools"]) == 5, "Unexpected sample tools")
    require(report["structuredContent"]["source"] == "sample", "Missing sample result")


def start():
    with subprocess.Popen(PLAYER + [f"settings={SETTINGS}", f"run={RUN}"], stdin=subprocess.DEVNULL,
                          stderr=subprocess.PIPE) as player:
        try:
            require(select.select([player.stderr], [], [], 10)[0], "Player did not start")
            line = player.stderr.readline(256).strip()
            require(line == b"Lumo Player ready", "ARM startup failed " + repr(line))
            for directory in (RUN, SETTINGS):
                require(directory.stat().st_mode & 0o7777 == 0o700, "Wrong privacy mode")
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as probe:
                probe.settimeout(3)
                probe.connect(str(RUN / "socket"))
                probe.sendall(b'{"order":"alive"}\n')
                require(probe.recv(512), "No supervisor response")
            player.terminate()
            require(player.wait(timeout=5) == 0, "Unclean exit")
        finally:
            if player.poll() is None:
                player.kill()
                player.wait()
    require(not (RUN / "socket").exists() and not any(SETTINGS.iterdir()), "Unexpected state on exit")


if __name__ == "__main__":
    require(Path.cwd() == Path("/work") and os.geteuid() != 0, "Run in a private namespace")
    sample()
    start()
    print("Cortex-A9 user-mode test passed. Sample MCP, startup, private folders, health and exit.")
