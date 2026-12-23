#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Checks for the starter in a private lab. No TV and no stock file.

tools/home.sh starts this file in new user, mount, process and network
namespaces, where "root" is an unprivileged host user. A small root directory
has a /data and a /tmp of its own. A made-up script stands for the TV's
startup script. It gets the starter's line from the public filter and then
runs as the TV would run it, with good, missing and faulty programs.

A TV restart is an empty /tmp and new processes. Whether a mark on a real card
survives a power cut is a question for the running guest, not for this lab.

usage: lab.py EMULATOR PROGRAMS
EMULATOR is a static qemu-arm. PROGRAMS holds the ARM builds of lumo-starter
and of the examples `line` and `standin`. A build for this PC could mislead,
because its C library starts an unknown file as a script.
"""
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

SCRIPT = b"""#!/bin/sh
export ROOT=/system/stock
echo $$ > /lab/pid
exec $ROOT/bin/manage serve mode=x
"""
STARTER = Path("/system/lumo/lumo-starter")
LUMO = Path("/system/lumo/lumo-manager")
HOLD = Path("/data/lumo-manager.hold")
RAN = Path("/tmp/lumo-manager.ran")
START, REPORT, ACT = Path("/lab/start.sh"), Path("/lab/report"), Path("/lab/act")
LIMIT = 60


def must(*command):
    subprocess.run([str(c) for c in command], check=True, timeout=30)


def program(name, *arguments, called=None):
    return ["/lab/qemu", "-cpu", "cortex-a9", "-0", called or name, f"/lab/bin/{name}", *arguments]


def write(path, data, mode=0o755):
    path.unlink(missing_ok=True)
    path.write_bytes(data)
    path.chmod(mode)


def wrapper(name, called):
    """A script that turns into one of the programs without changing its process."""
    return f"#!/bin/sh\nexec {' '.join(program(name, called=called))} \"$@\"\n".encode()


def enter(emulator, programs):
    new = Path("/mnt")
    must("mount", "-t", "tmpfs", "-o", "mode=755", "tmpfs", new)
    for name in ("usr", "proc", "dev", "data", "tmp", "lab/bin", "system/lumo", "system/stock/bin"):
        (new / name).mkdir(parents=True)
    for name in ("bin", "lib", "lib64"):
        (new / name).symlink_to("usr/" + os.readlink(f"/{name}").split("/")[-1])
    for name in ("usr", "proc"):
        must("mount", "--rbind", f"/{name}", new / name)
    (new / "dev/null").touch()
    must("mount", "--bind", "/dev/null", new / "dev/null")
    files = {"qemu": emulator, **{f"bin/{name}": Path(programs) / name for name in ("lumo-starter", "line", "standin")}}
    for name, source in files.items():
        shutil.copyfile(source, new / "lab" / name)
        (new / "lab" / name).chmod(0o700)
    os.chroot(new)
    os.chdir("/")


def ignore():
    """A parent's own signal settings must not switch the limit off."""
    signal.signal(signal.SIGALRM, signal.SIG_IGN)
    signal.pthread_sigmask(signal.SIG_BLOCK, [signal.SIGALRM])


class Lab:
    def __init__(self):
        self.passed = self.failed = 0
        self.running = []
        self.reset()

    def check(self, what, good, seen=None):
        self.passed += bool(good)
        self.failed += not good
        if not good:
            print("FAILED:", what, seen)

    def restart(self):
        """The TV loses its programs and its memory, but not its card."""
        for child in self.running:
            child.kill()
            child.wait()
        self.running = []
        subprocess.run(["umount", "/tmp"], stderr=subprocess.DEVNULL)
        must("mount", "-t", "tmpfs", "tmpfs", "/tmp")

    def reset(self, card=("-t", "tmpfs", "tmpfs")):
        """A TV with working programs and, unless it is None, a new card."""
        self.restart()
        subprocess.run(["umount", "/data"], stderr=subprocess.DEVNULL)
        if card:
            must("mount", *card, "/data")
        write(STARTER, wrapper("lumo-starter", STARTER.name))
        write(LUMO, wrapper("standin", LUMO.name))
        write(Path("/system/stock/bin/manage"), wrapper("standin", "manage"))
        ACT.write_text("confirm")

    def start(self, **options):
        """Run the script like the TV. Returns who took its place, and how it ended."""
        REPORT.write_text("")
        reader, writer = os.pipe()
        child = subprocess.Popen([START], stdin=reader, stderr=subprocess.PIPE, text=True, **options)
        os.close(reader)
        os.close(writer)
        until = time.monotonic() + 20
        while child.poll() is None and "ready" not in REPORT.read_text() and time.monotonic() < until:
            time.sleep(0.02)
        if child.poll() is None:
            self.running.append(child)
            if ACT.read_text() == "hang" and REPORT.read_text().startswith("lumo"):
                try:
                    child.wait(5)
                except subprocess.TimeoutExpired:
                    print("Still running after its limit:", REPORT.read_text())
        seen = [line.split(" ", 4) for line in REPORT.read_text().splitlines() if line != "ready"]
        for name, left, pid, stdin, arguments in seen:
            same = (pid == Path("/lab/pid").read_text().strip() == str(child.pid) and "pipe:" in stdin
                    and arguments == '["serve", "mode=x"]')
            limited = LIMIT - 20 < int(left) <= LIMIT if name == "lumo" else left == "0"
            self.check("same process, input and arguments, and the right limit", same and limited, seen)
        return " ".join(row[0] for row in seen), child.returncode

    def expect(self, what, wanted, held, **options):
        seen = self.start(**options), HOLD.exists()
        self.check(what, seen == ((*wanted,) if isinstance(wanted, tuple) else (wanted, None), held), seen)

    def line(self):
        def change(action, data):
            return subprocess.run(program("line", action, "manager"), input=data, capture_output=True, timeout=10)

        changed = change("add", SCRIPT)
        self.check("line added", changed.returncode == 0 and changed.stdout.count(b"\n") == SCRIPT.count(b"\n") + 1)
        self.check("line removed exactly", change("remove", changed.stdout).stdout == SCRIPT)
        self.check("second line refused", change("add", changed.stdout).returncode == 3)
        write(START, changed.stdout)

    def works(self):
        for _ in range(3):
            self.expect("a working program starts with every restart", "lumo", False)
            self.restart()
        self.expect("a working program", "lumo", False)
        self.expect("the stock program after a working one ended", "stock", False)
        self.expect("the stock program for the rest of this run", "stock", False)
        self.restart()
        self.expect("Lumo again after the restart", "lumo", False)

    def fails(self):
        ACT.write_text("end")
        self.expect("a program that ends at once", ("lumo", 9), True)
        self.expect("the stock program right after it", "stock", True)
        for _ in range(2):
            self.restart()
            self.expect("the stock program after a restart", "stock", True)
        HOLD.unlink()
        self.restart()
        ACT.write_text("confirm")
        self.expect("Lumo again once the owner allows it", "lumo", False)
        self.reset()
        ACT.write_text("hang")
        self.expect("a program that hangs is ended", ("lumo", -signal.SIGALRM), True, preexec_fn=ignore)
        self.expect("the stock program after a hang", "stock", True)
        self.restart()
        self.expect("no second try after a hang", "stock", True)
        self.reset()
        ACT.write_text("stay")
        self.expect("a power cut before the program works", "lumo", True)
        self.restart()
        self.expect("the second try after the power cut", "lumo", True)
        for _ in range(2):
            self.restart()
            self.expect("the stock program after a second power cut", "stock", True)
        HOLD.unlink()
        self.restart()
        self.expect("a power cut once more", "lumo", True)
        self.restart()
        ACT.write_text("confirm")
        self.expect("a second try that works", "lumo", False)
        self.restart()
        self.expect("a start after that like any other", "lumo", False)
        self.reset()
        HOLD.write_text("stock\n")
        self.expect("the owner holds Lumo back", "stock", True)
        self.reset()
        write(LUMO, LUMO.read_bytes().replace(b"exec", f"echo stock > {HOLD}\nexec".encode(), 1))
        self.expect("the owner decides while a program starts", "lumo", True)
        self.restart()
        self.expect("that decision outlasts the working program", "stock", True)

    def damaged(self):
        whole = (Path("/lab/bin") / STARTER.name).read_bytes()
        broken = {"missing": None, "empty": b"", "cut off": whole[: len(whole) // 2], "a few bytes": whole[:100],
                  "failing": b"#!/bin/sh\nexit 9\n"}
        for name, data in broken.items():
            self.reset()
            STARTER.unlink() if data is None else write(STARTER, data)
            self.expect(f"{name} starter", "stock", False)
        self.reset()
        STARTER.chmod(0o644)
        self.expect("starter without permission to run", "stock", False)
        for name, data, held in (("missing", None, False), ("empty", b"", True),
                                 ("damaged", b"\x7fELF" + bytes(99), True)):
            self.reset()
            LUMO.unlink() if data is None else write(LUMO, data)
            self.expect(f"{name} program", "stock", held)
        self.reset()
        LUMO.chmod(0o644)
        self.expect("program without permission to run", "stock", False)

    def card(self):
        self.reset(card=None)
        self.expect("no card", "stock", False)
        self.check("nothing written without a card", not RAN.exists() and not os.listdir("/data"))
        self.reset(card=("-t", "tmpfs", "-o", "ro", "tmpfs"))
        self.expect("a card that is read-only", "stock", False)
        self.reset(card=("-t", "tmpfs", "-o", "nr_inodes=1", "tmpfs"))
        self.expect("a full card", "stock", False)


def main():
    enter(*sys.argv[1:])
    lab = Lab()
    for part in (lab.line, lab.works, lab.fails, lab.damaged, lab.card):
        lab.reset()
        part()
    lab.restart()
    print(f"Starter: {lab.passed} checks passed, {lab.failed} failed")
    sys.exit(1 if lab.failed else 0)


if __name__ == "__main__":
    main()
