#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Checks for Lumo's backup root login in a private lab. No TV, no real login.

tools/home.sh starts this file in new user, mount, process and network namespaces,
where "root" is an unprivileged host user and only loopback exists. Here a
small root directory copies what matters about the TV: root's stock account
line with the shell /bin/false, and a /data that everyone can write. An
OpenSSH server on port 22 stands for the owner's own access. The last part
starts the server from a changed startup script, as the TV would at boot.

usage: lab.py EMULATOR PROGRAMS
EMULATOR is a static qemu-arm. PROGRAMS holds the output of build.sh and the
ARM builds of two programs from home/package: lumo-lab-keep, the approval
receiver, and lumo-lab-start, which adds the startup line to a script.
"""
import os
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

STOCK = "root:x:0:0:UserRoot:/:/bin/false\n"
ACCESS = Path("/system/lumo/access")
SERVER = ACCESS.parent / "lumo-fallback"
KEYS = ACCESS / "authorized_keys"
LAB = Path("/lab")
OWN, BACKUP = 22, 2222
# lumo-lab-keep's directory in the running guest, and its request.
TRIAL = Path("/data/lumochk/owner")
KEEP = "KEEP C 0000000000000002\n"
# A stock-like startup script, then an owner's addition without a last newline.
SCRIPT = b"#!/bin/sh\nrm /data/old/*\n\n\n\n(umask; echo own) >/lab/ran"
KINDS = {"owner": "ed25519", "ecdsa": "ecdsa", "rsa": "rsa", "stranger": "ed25519"}


def run(*command, **options):
    return subprocess.run([str(c) for c in command], capture_output=True, text=True, timeout=30, **options)


def must(*command, **options):
    done = run(*command, **options)
    if done.returncode:
        raise SystemExit(f"Lab setup failed: {command[0]}: {done.stderr}")
    return done.stdout


def enter(emulator, programs):
    """Move into a private root directory with the TV's relevant layout."""
    new = Path("/mnt")
    must("mount", "-t", "tmpfs", "-o", "mode=755", "tmpfs", new)
    for name in ("usr", "proc", "dev", "etc", "run/sshd", "data", "system", "lab"):
        (new / name).mkdir(parents=True)
    for name in ("bin", "lib", "lib64", "sbin"):
        (new / name).symlink_to("usr/" + os.readlink(f"/{name}").split("/")[-1])
    for name in ("usr", "proc"):
        must("mount", "--rbind", f"/{name}", new / name)
    # Terminals of its own. In the host's /dev/pts, root here owns no group.
    (new / "dev/pts").mkdir()
    must("mount", "-t", "devpts", "-o", "newinstance,ptmxmode=0666,mode=620,gid=5", "devpts", new / "dev/pts")
    (new / "dev/ptmx").symlink_to("pts/ptmx")
    # Nobody can delete a mount point, which would hide a program that tries.
    # These links can be deleted, as root can delete the TV's own devices.
    (new / "lab/dev").mkdir()
    for name in ("null", "zero", "random", "urandom", "tty"):
        (new / "lab/dev" / name).touch()
        must("mount", "--bind", f"/dev/{name}", new / "lab/dev" / name)
        (new / "dev" / name).symlink_to(f"/lab/dev/{name}")
    (new / "lab/arm").mkdir()
    for name in ("lumo-fallback", "lumo-hostkey", "lumo-lab-keep", "lumo-lab-start"):
        shutil.copyfile(Path(programs) / name, new / "lab/arm" / name)
        # Linux names an emulated process after the emulator's own file.
        shutil.copyfile(emulator, new / "lab" / name)
        (new / "lab/arm" / name).chmod(0o700)
        (new / "lab" / name).chmod(0o700)
    must("ip", "link", "set", "lo", "up")
    os.chroot(new)
    os.chdir("/")
    must("mount", "-t", "tmpfs", "-o", "mode=755", "tmpfs", "/usr/share/empty.sshd")
    Path("/data").chmod(0o777)
    Path("/etc/passwd").write_text(STOCK + "nobody:x:99:99::/:/bin/false\nsshd:x:74:74::/:/bin/false\n"
                                   "owner:x:0:0::/lab:/bin/sh\n")
    Path("/etc/group").write_text("root:x:0:\ntty:x:5:\n")
    Path("/run/dropbear.pid").write_text("owner\n")


def program(name, *arguments):
    return [f"/lab/{name}", "-cpu", "cortex-a9", f"/lab/arm/{name}", *map(str, arguments)]


def ssh(command, key="owner", port=BACKUP, user="root", extra=(), text=None, stdin=subprocess.DEVNULL):
    source = dict(stdin=stdin) if text is None else dict(input=text)
    return run("ssh", "-F", "none", "-v", "-i", LAB / key, "-p", port, "-o", "IdentitiesOnly=yes",
               "-o", "BatchMode=yes", "-o", f"UserKnownHostsFile={LAB}/known", "-o", "StrictHostKeyChecking=yes",
               "-o", "ConnectTimeout=15", *extra, f"{user}@127.0.0.1", *([command] if command else []), **source)


def ready(port):
    for _ in range(100):
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            return
        except OSError:
            time.sleep(0.1)
    raise SystemExit(f"No server on port {port}")


class Lab:
    def __init__(self):
        for name, kind in KINDS.items():
            must("ssh-keygen", "-q", "-t", kind, "-N", "", "-f", LAB / name)
        must("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", LAB / "own")
        self.good = "".join((LAB / f"{n}.pub").read_text() for n in ("owner", "ecdsa", "rsa"))
        ACCESS.parent.mkdir(mode=0o755)
        ACCESS.mkdir(mode=0o700)
        KEYS.write_text(self.good)
        KEYS.chmod(0o600)
        made = must(*program("lumo-hostkey", "-t", "ed25519", "-f", ACCESS / "host_key"))
        public = next(line for line in made.splitlines() if line.startswith("ssh-ed25519 "))
        (LAB / "known").write_text(f"[127.0.0.1]:{BACKUP} {public}\n127.0.0.1 {(LAB / 'own.pub').read_text()}")
        (LAB / "own.conf").write_text(
            f"Port {OWN}\nListenAddress 127.0.0.1\nHostKey /lab/own\nAuthorizedKeysFile /lab/owner.pub\n"
            "StrictModes no\nPidFile none\nPasswordAuthentication no\nUsePAM no\n")
        self.before = self.owned()
        self.log = (LAB / "log").open("w")
        self.own = subprocess.Popen(["/usr/bin/sshd", "-D", "-e", "-f", "/lab/own.conf"],
                                    stderr=(LAB / "own.log").open("w"))
        self.backup = self.serve(ACCESS / "host_key")
        ready(OWN)
        ready(BACKUP)
        self.passed = self.failed = self.read = 0

    def serve(self, host_key):
        return subprocess.Popen(program("lumo-fallback", "-F", "-p", f"127.0.0.1:{BACKUP}", "-r", host_key,
                                        "-D", ACCESS), stderr=self.log, env={})

    @staticmethod
    def owned():
        """Everything of the owner's that the backup login must not touch."""
        found = {}
        for name in ("/etc/passwd", "/run/dropbear.pid", "/lab/own", "/lab/own.conf", "/lab/owner.pub"):
            info = Path(name).stat()
            found[name] = Path(name).read_bytes(), info.st_mode, info.st_ino, info.st_mtime_ns
        return found

    def check(self, what, good, seen=None):
        log = (LAB / "log").read_text()
        recent, self.read = log[self.read:], len(log)
        if good:
            self.passed += 1
            return
        self.failed += 1
        if isinstance(seen, subprocess.CompletedProcess):
            seen = f"exit {seen.returncode}, {seen.stdout!r}\n" + "\n".join(seen.stderr.splitlines()[-12:])
        print("FAILED:", what, seen, "\nServer log:", recent)

    def refused(self, what, done):
        self.check(what, done.returncode == 255 and "Permission denied (publickey)." in done.stderr, done)

    def logins(self):
        for key in ("owner", "ecdsa", "rsa"):
            done = ssh("id -u; pwd; echo $HOME $SHELL", key)
            self.check(f"{key} key gives root", (done.returncode, done.stdout) ==
                       (0, f"0\n{ACCESS}\n{ACCESS} /bin/sh\n"), done)
        done = ssh(None, extra=("-T",), text="echo $((40+2)); exit 7\n")
        self.check("shell and its exit status", (done.returncode, done.stdout) == (7, "42\n"), done)
        # Dropbear hangs up a terminal once the client's input ends. OpenSSH
        # does not. Hold the input open, as a person at a terminal would.
        reader, writer = os.pipe()
        done = ssh("sleep 0.3; tty", extra=("-tt",), stdin=reader)
        os.close(reader)
        os.close(writer)
        self.check("terminal", done.returncode == 0 and done.stdout.startswith("/dev/pts/"), done)

    def refusals(self):
        self.refused("unknown key", ssh("id", "stranger"))
        self.refused("no method except publickey", ssh("id", extra=("-o", "PreferredAuthentications=none")))
        self.refused("password", ssh("id", extra=("-o", "PubkeyAuthentication=no")))
        for user in ("owner", "sshd", "nobody", "missing"):
            self.refused(f"account {user}", ssh("id", user=user))
        done = ssh("true", extra=("-o", "ExitOnForwardFailure=yes", "-R", f"2300:127.0.0.1:{OWN}"))
        self.check("remote forwarding refused", done.returncode == 255 and "forwarding failed" in done.stderr, done)
        done = ssh(None, extra=("-W", f"127.0.0.1:{OWN}"), text="")
        self.check("local forwarding refused", done.returncode == 255 and "SSH-2.0" not in done.stdout, done)
        done = ssh("sftp", extra=("-s",), text="")
        self.check("file transfer server refused", done.returncode and "subsystem request failed" in done.stderr, done)

    def key_file(self):
        for mode in (0o620, 0o602):
            KEYS.chmod(mode)
            self.refused(f"key file mode {mode:o}", ssh("id"))
        KEYS.chmod(0o600)
        ACCESS.chmod(0o770)
        self.refused("shared key directory", ssh("id"))
        ACCESS.chmod(0o700)
        KEYS.write_text("")
        self.refused("empty key file", ssh("id"))
        KEYS.unlink()
        self.refused("missing key file", ssh("id"))
        KEYS.write_text(self.good)
        KEYS.chmod(0o600)
        done = ssh("id -u")
        self.check("repaired key file, same server", done.stdout == "0\n", done)

    def approval(self):
        """Either server may carry an approval, but only from a new login."""
        def approve(names, extra=(), **login):
            (TRIAL / "login-after").write_bytes(changed + "\n".join(names).encode())
            done = ssh(f"cd {TRIAL} && exec {' '.join(program('lumo-lab-keep'))}", extra=extra, text=KEEP, **login)
            kept = TRIAL / "owner-keep"
            record = kept.read_text() if kept.exists() else None
            kept.unlink(missing_ok=True)
            return done.returncode, record

        own = dict(port=OWN, user="owner")
        # The process that carries a login. A listener can have another name.
        name = ssh("cat /proc/$PPID/comm", **own).stdout.strip()
        backup = ssh("cat /proc/$PPID/comm").stdout.strip()
        self.check("backup login's process name", backup == "lumo-fallback" and name != backup, (name, backup))
        TRIAL.mkdir(mode=0o700, parents=True)
        (TRIAL / "active-trial").write_bytes(b"C" + (2).to_bytes(8, "big"))
        (TRIAL / "login-after").touch()
        for note in TRIAL.iterdir():
            note.chmod(0o600)
        socket_path = LAB / "held"
        held = subprocess.Popen(["ssh", "-F", "none", "-i", "/lab/owner", "-p", str(BACKUP), "-o",
                                 "UserKnownHostsFile=/lab/known", "-M", "-N", "-S", str(socket_path), "root@127.0.0.1"])
        for _ in range(100):
            if socket_path.exists():
                break
            time.sleep(0.1)
        changed = int(Path("/proc/uptime").read_text().split()[0].replace(".", "")).to_bytes(8, "big")
        time.sleep(0.05)
        both = (name, backup)
        self.check("approval over an old backup connection refused",
                   approve(both, ("-S", str(socket_path))) == (5, None))
        self.check("approval from a new backup login", approve(both) == (0, KEEP))
        self.check("approval from a new login to the owner's server", approve(both, **own) == (0, KEEP))
        self.check("backup login refused when it is not named", approve((name,)) == (5, None))
        held.terminate()
        held.wait(10)

    def alongside(self):
        done = ssh("id -u", port=OWN, user="owner")
        self.check("owner's server", done.stdout == "0\n", done)
        self.check("owner's files unchanged", self.owned() == self.before)
        self.own.terminate()
        self.own.wait(10)
        done = ssh("id -u")
        self.check("login with the owner's server stopped", done.stdout == "0\n", done)
        # The two servers are separate, so stopping one leaves its sessions.
        held = subprocess.Popen(["ssh", "-F", "none", "-i", "/lab/owner", "-p", str(BACKUP), "-o",
                                 "UserKnownHostsFile=/lab/known", "-T", "root@127.0.0.1", "echo in; read x; echo $x"],
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        first = held.stdout.readline()
        devices = sorted(os.listdir("/dev"))
        self.backup.terminate()
        self.backup.wait(10)
        left = sorted(os.listdir("/dev"))
        self.check("a stopped server deletes nothing in /dev", left == devices, left)
        rest, _ = held.communicate("out\n", timeout=20)
        self.check("open session outlives the listener", (first, rest) == ("in\n", "out\n"), rest)
        lost = self.serve(ACCESS / "missing")
        self.check("no server without its host key", lost.wait(20) != 0)
        names = sorted(p.name for p in ACCESS.iterdir())
        self.check("nothing else written", names == ["authorized_keys", "host_key", "host_key.pub"] and
                   self.owned() == self.before, names)


    def startup(self):
        """The startup line works, and no fault of the server delays the script."""
        script, wrapper = LAB / "startup", f"#!/bin/sh\nexec {' '.join(program('lumo-fallback'))} \"$@\"\n".encode()

        def change(action, data):
            return subprocess.run(program("lumo-lab-start", action), input=data, capture_output=True, timeout=10)

        changed = change("add", SCRIPT)
        self.check("startup line added", changed.returncode == 0 and len(changed.stdout) > len(SCRIPT), changed)
        self.check("startup line removed exactly", change("remove", changed.stdout).stdout == SCRIPT)
        self.check("second startup line refused", change("add", changed.stdout).returncode == 3)
        script.write_bytes(changed.stdout)
        script.chmod(0o755)
        arm = (LAB / "arm/lumo-fallback").read_bytes()
        faults = {"missing": None, "empty": b"", "cut off": arm[: len(arm) // 2], "a few bytes": arm[:100],
                  "hanging": b"#!/bin/sh\nexec sleep 1000\n", "failing": b"#!/bin/sh\nexit 9\n", "working": wrapper}
        for name, data in faults.items():
            SERVER.unlink(missing_ok=True)
            if data is not None:
                SERVER.write_bytes(data)
                SERVER.chmod(0o755)
            Path("/data/old").mkdir(exist_ok=True)
            Path("/data/old/log").touch()
            (LAB / "ran").unlink(missing_ok=True)
            began = time.monotonic()
            # A login must not inherit this one.
            done = run(script, umask=0)
            seen = done.returncode, (LAB / "ran").read_text(), Path("/data/old/log").exists()
            self.check(f"startup script with a {name} server", seen == (0, "0000\nown\n", False) and
                       time.monotonic() - began < 2 and not done.stderr, (seen, done.stderr))
        ready(BACKUP)
        done = ssh("id -u; umask")
        self.check("login to the server from the startup script", done.stdout == "0\n0022\n", done)


def main():
    enter(*sys.argv[1:])
    lab = Lab()
    for part in (lab.logins, lab.refusals, lab.key_file, lab.approval, lab.alongside, lab.startup):
        part()
    print(f"Backup root login: {lab.passed} checks passed, {lab.failed} failed")
    sys.exit(1 if lab.failed else 0)


if __name__ == "__main__":
    main()
