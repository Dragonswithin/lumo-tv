# SPDX-License-Identifier: GPL-2.0-or-later
"""Android input and scanout inside the disposable sender namespace."""
import json
from pathlib import Path
import select
import socket
import subprocess
import sys
import time


APP = "org.jellyfin.mobile"


def avd():
    folder = Path("avd/mobile.avd")
    folder.mkdir(parents=True)
    Path("avd/mobile.ini").write_text("avd.ini.encoding=UTF-8\npath=/work/avd/mobile.avd\ntarget=android-37\n")
    (folder / "config.ini").write_text("""\
AvdId=mobile
avd.ini.displayname=Lumo sender
image.sysdir.1=system-images/android-37.0/google_apis_ps16k/x86_64/
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=2
hw.ramSize=2048
hw.lcd.width=540
hw.lcd.height=1080
hw.lcd.density=240
hw.mainKeys=no
hw.keyboard=yes
hw.gpu.enabled=yes
hw.gpu.mode=swiftshader
hw.camera.back=none
hw.camera.front=none
hw.audioInput=no
hw.audioOutput=no
hw.gps=no
hw.sdCard=no
disk.dataPartition.size=3G
showDeviceFrame=no
skin.dynamic=yes
skin.name=540x1080
tag.id=google_apis
tag.display=Google APIs
""")


def adb(*args, timeout=6, required=True, data=None):
    reply = subprocess.run(["adb", "-s", "emulator-5554", *args],
                           input=data or b"", capture_output=True, timeout=timeout)
    if reply.returncode and required:
        raise RuntimeError("Android phone control failed")
    return reply.stdout if not reply.returncode else b""


def send(kind, data=b""):
    pipe = sys.stdout.buffer
    pipe.write(f"{kind} {len(data)}\n".encode())
    pipe.write(data)
    pipe.flush()


def launch():
    adb("shell", "am", "start", "-n", APP + "/.MainActivity")


def event(command):
    name, *args = command
    if name in ("tap", "swipe") and len(args) == (2 if name == "tap" else 4):
        if all(type(n) is int and 0 <= n < limit for n, limit in zip(args, (540, 1080) * 2)):
            adb("shell", "input", name, *map(str, args))
            return
    if name == "back":
        adb("shell", "input", "keyevent", "BACK")
    elif name == "address":
        adb("shell", "input", "text", "http://10.0.2.2:8096")
    elif name == "user":
        adb("shell", "input", "text", "Guest")
    elif name == "password" and len(args) == 1 and len(args[0]) == 40 and all(
            x in "0123456789abcdef" for x in args[0]):
        # Only the generated lab viewer. Keep the value off host command lines.
        adb("shell", "-T", data=f"input text {args[0]}\n".encode())
    elif name == "enter":
        adb("shell", "input", "keyevent", "ENTER")
    elif name == "close":
        adb("shell", "am", "force-stop", APP)
        if adb("shell", "pidof", APP, required=False).strip():
            raise RuntimeError("Jellyfin is still running")
        send("closed")
    elif name == "open":
        launch()
    else:
        raise ValueError("Unknown phone control")


def run():
    if socket.if_nameindex() != [(1, "lo")] or Path.cwd() != Path("/work") or not Path("/jellyfin.sock").is_socket():
        raise RuntimeError("Use the private sender launcher")
    avd()
    # The Android display is embedded beside the TV and remote by sender.py.
    subprocess.run(["adb", "start-server"], check=True, capture_output=True, timeout=10)
    with open("device.log", "wb") as log:
        params = dict(stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        link = subprocess.Popen(["socat", "TCP4-LISTEN:8096,bind=127.0.0.1,reuseaddr,fork",
                                 "UNIX-CONNECT:/jellyfin.sock"], **params)
        phone = subprocess.Popen([
            "/sdk/emulator/emulator", "-avd", "mobile", "-port", "5554", "-accel", "on",
            "-no-window", "-no-snapshot", "-no-boot-anim", "-no-audio", "-no-metrics",
            "-gpu", "swiftshader", "-camera-back", "none", "-camera-front", "none",
        ], **params)
        try:
            commands = open(0, "rb", buffering=0, closefd=False)
            deadline = time.monotonic() + 140
            ready = False
            while True:
                if phone.poll() is not None or link.poll() is not None:
                    raise RuntimeError("The Android emulator or private relay stopped")
                if not ready:
                    if time.monotonic() > deadline:
                        raise RuntimeError("The Android emulator failed to start")
                    if adb("shell", "getprop", "sys.boot_completed", required=False).strip() != b"1":
                        time.sleep(0.35)
                        continue
                    adb("shell", "wm", "dismiss-keyguard", required=False)
                    installed = adb("install", "-r", "/jellyfin.apk", timeout=50)
                    if b"Success" not in installed:
                        raise RuntimeError("The release app could not be installed")
                    launch()
                    ready = True
                    send("ready")
                picture = adb("exec-out", "screencap", "-p")
                if picture.startswith(b"\x89PNG"):
                    send("frame", picture)
                if select.select([commands], [], [], 0.16)[0]:
                    line = commands.readline(256)
                    if not line:
                        return
                    event(json.loads(line))
                    send("done")
        finally:
            phone.terminate()
            link.terminate()


if __name__ == "__main__":
    try:
        run()
    except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as exc:
        # Do not copy mobile screen contents, errors or account data into logs.
        sys.exit(str(exc) if isinstance(exc, RuntimeError) else "The isolated sender failed")
