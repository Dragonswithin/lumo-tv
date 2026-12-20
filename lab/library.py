# SPDX-License-Identifier: GPL-2.0-or-later
"""Launch the optional, disposable Jellyfin library from the desktop lab."""

from contextlib import suppress
import json
import os
import select
import secrets
import subprocess
import tempfile
from pathlib import Path


class Library:
    def __init__(self, stack, sources, *, scenario=None):
        work = stack.enter_context(tempfile.TemporaryDirectory(prefix="lumo-library.", dir="/var/tmp"))
        self.link = Path(work) / "link"
        self.media = Path(work) / "run" / "media"
        mode = "hd" if scenario == "tracks" else scenario if scenario in {
            "hd", "stream", "transcode", "sender", "uhd", "uhd-long", "uhd-seek"
        } else "tv"
        self.engine = None
        if mode in ("uhd", "uhd-long", "uhd-seek"):
            try:
                from sim import uhd
            except ImportError:
                raise RuntimeError("Update the Lumo TV Emulator checkout for the optional 4K model") from None
            # The seek check plays the 62 Mbps Original, so it needs the
            # 100 Mbps selection limit. The others default to 40 Mbps.
            self.mbps = int(os.getenv("LUMO_UHD_MBPS", "100" if mode == "uhd-seek" else "40"))
            if self.mbps not in (40, 100):
                raise ValueError("Use LUMO_UHD_MBPS=40 or 100 for the virtual HDR player")
            if mode == "uhd-seek" and self.mbps != 100:
                raise ValueError("The seek check plays the Original and needs LUMO_UHD_MBPS=100")
            self.engine = uhd.build()
        print("Preparing generated films and a private Jellyfin server…", flush=True)
        self.server = subprocess.Popen(
            ["bash", "tools/jellyfin.sh", work, sources, mode],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        stack.callback(self.close)
        # Only the simulated phone and its private server know the
        # test password before the user explicitly selects Fill Guest.
        self.guest_password = secrets.token_hex(20)
        self.server.stdin.write(self.guest_password + "\n")
        self.server.stdin.flush()
        timeout = {"stream": 300, "uhd": 300, "uhd-long": 480, "uhd-seek": 300}.get(mode, 150)
        if self.reply(timeout) != "ready" or not (self.link / "server").is_socket():
            raise RuntimeError("Could not prepare the private Jellyfin library")

    def reply(self, timeout):
        channel = self.server.stdout
        if not select.select([channel], [], [], timeout)[0]:
            raise TimeoutError("The private library did not answer")
        return channel.readline().strip()

    def authorize(self, code):
        if len(code) != 6 or not code.isascii() or not code.isdigit():
            return False
        self.server.stdin.write(code + "\n")
        self.server.stdin.flush()
        return self.reply(5) == "approved"

    def progress(self):
        self.server.stdin.write("progress\n")
        self.server.stdin.flush()
        return json.loads(self.reply(5))

    def remote(self, action):
        if action not in ("available", "Blue Hour", "First Light", "Night Flight", "Pause", "Seek",
                          "SeekFar", "SeekLong", "SeekEnd", "Unpause", "Stop", "close"):
            raise ValueError("Unsupported Jellyfin action")
        self.server.stdin.write(f"remote {action}\n")
        self.server.stdin.flush()
        return self.reply(5) == "ok"

    def deliver(self, enabled):
        self.server.stdin.write("resume\n" if enabled else "hold\n")
        self.server.stdin.flush()
        if self.reply(5) != "ok":
            raise RuntimeError("Could not change delivery in the virtual library")

    def close(self):
        self.guest_password = None
        if self.server.stdout.closed:
            return
        with suppress(BrokenPipeError):
            self.server.stdin.close()
        try:
            self.server.wait(timeout=15)
        except subprocess.TimeoutExpired:
            self.server.kill()
            self.server.wait()
        self.server.stdout.close()
