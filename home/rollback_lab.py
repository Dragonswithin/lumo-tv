# SPDX-License-Identifier: GPL-2.0-or-later
"""Offscreen rollback test. Runs only inside the disposable namespace in rollback.sh.

Both sides of the transfer are local. The account is synthetic and unprivileged.
No command takes a device, package, account or target path from a TV owner.
"""
import contextlib
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

from lab import Lab, require


def run(*args, data=None, timeout=10):
    return subprocess.run(args, input=data, stdin=None if data is not None else subprocess.DEVNULL,
                          stdout=subprocess.PIPE, check=True, timeout=timeout).stdout


def usb(source):
    # A regular FAT32 image. No block devices, mounts, startup files or updater.
    image = Path("media.img")
    with image.open("xb") as disk:
        disk.truncate(64 * 1024 * 1024)
    run("mkfs.fat", "-F", "32", image)
    run("mcopy", "-i", image, source, "::LUMO.TST")
    result = Path("from-fat")
    run("mcopy", "-i", image, "::LUMO.TST", result)
    image.unlink()
    return result


def ssh(source):
    # OpenSSH's stdio mode connects the two ends without any listening socket.
    # Use new keys, a pinned host identity, a single fixed receiver and no agent.
    for name in ("server", "client"):
        run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "test", "-f", name)
    Path("known").write_bytes(b"lumo-lab " + Path("server.pub").read_bytes())
    Path("server.conf").write_text("""HostKey /fixture/server
AuthorizedKeysFile /fixture/client.pub
AllowUsers lumotest
DisableForwarding yes
PermitTTY no
PermitRootLogin no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
AuthenticationMethods publickey
LogLevel ERROR
ForceCommand /usr/bin/cat > /fixture/from-ssh
""")
    run("ssh", "-F", "/dev/null", "-T", "-o", "BatchMode=yes", "-o",
        "StrictHostKeyChecking=yes", "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none",
        "-o", "GlobalKnownHostsFile=/dev/null", "-o", "UserKnownHostsFile=/fixture/known",
        "-o", "ProxyCommand=/usr/bin/sshd -ei -f /fixture/server.conf",
        "-i", "/fixture/client", "lumotest@lumo-lab", "receive", data=source.read_bytes())
    return Path("from-ssh")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def write(path, data, mode=0o600):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        out.write(data)
        out.flush()
        os.fchmod(out.fileno(), mode)
        os.fsync(out.fileno())
    os.replace(out.name, path)
    fd = os.open(path.parent, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def regular(path, contents, mode):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return False
    return (stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and
            info.st_uid == os.getuid() and info.st_gid == os.getgid() and
            stat.S_IMODE(info.st_mode) == mode and info.st_size == len(contents) and
            digest(path.read_bytes()) == digest(contents))


class Refused(Exception):
    pass


class Trial:
    """One app, a private preference and an independent guard in scratch."""

    def __init__(self, directory, runner, original, candidate):
        self.active = directory / "app"
        self.prefs = directory / "preferences"
        self.old = directory / "previous"
        self.saved = directory / "saved-preferences"
        self.marker = directory / "state"
        self.other = directory / "unrelated"
        self.before = b'{"port":1}\n'
        self.after = b'{"port":1,"layout":2}\n'
        self.reference, self.next = original, candidate
        self.arm = [runner, "-cpu", "cortex-a9", self.active]
        write(self.active, self.reference, 0o755)
        write(self.prefs, self.before)
        write(self.other, b"keep")

    def initial(self):
        return regular(self.active, self.reference, 0o755) and regular(self.prefs, self.before, 0o600)

    def install(self, incoming, expected, *, authorized=True, version="11.0.120.1-1",
                available=None, interrupt=False):
        # Lab-only trust anchor from the independent build. This is not a release signature.
        if available is None:
            available = shutil.disk_usage(self.active.parent).free
        needed = len(self.reference) + len(self.next) + len(self.before) + len(self.after) + 65536
        if not (authorized and version == "11.0.120.1-1" and available >= needed and self.initial() and
                not os.path.lexists(self.marker) and regular(incoming, expected, 0o600)):
            raise Refused
        data = incoming.read_bytes()
        if data != expected or not data.endswith(self.next):
            raise Refused
        write(self.old, self.active.read_bytes())
        write(self.saved, self.prefs.read_bytes())
        if not self.snapshot_ok() or not self.initial():
            raise Refused
        write(self.marker, b"pending")
        write(self.active, data[-len(self.next):], 0o755)
        if interrupt:
            os._exit(75)  # Simulate a stopped installer between two file replacements.
        write(self.prefs, self.after)

    def snapshot_ok(self):
        return regular(self.old, self.reference, 0o600) and regular(self.saved, self.before, 0o600)

    def verify_home(self):
        require(regular(self.active, self.next, 0o755), "Unexpected candidate")
        with Lab(self.arm) as app:
            app.observe(1)
            for key, page in (("home", "home"), ("down", "home"), ("ok", "signal"),
                              ("back", "home"), ("exit", "closed")):
                require(app.key(key) == page, "Unhealthy candidate")
            require(len(app.frames) == 4 and not app.history, "Unexpected presentation")

    def commit(self):
        require(regular(self.marker, b"pending", 0o600), "No pending trial")
        self.verify_home()
        write(self.marker, b"accepted")

    def resume(self):
        if regular(self.marker, b"pending", 0o600):
            self.rollback()
            return True
        return False

    def rollback(self):
        # Never ask the failed candidate to restore itself. Allow partial
        # transitions, but never discard a later, independent change.
        if not (any(regular(self.marker, state, 0o600) for state in (b"pending", b"accepted")) and
                self.snapshot_ok() and
                any(regular(self.active, app, 0o755) for app in (self.reference, self.next)) and
                any(regular(self.prefs, p, 0o600) for p in (self.before, self.after))):
            raise Refused
        write(self.active, self.old.read_bytes(), 0o755)
        write(self.prefs, self.saved.read_bytes())
        require(self.initial() and regular(self.other, b"keep", 0o600), "Bad restoration")
        query = b'{"op":"observe","seq":1,"view":{"source":{"hdmi":1},"signal":"absent"}}\n'
        reply = json.loads(run(*self.arm, data=query))
        require(reply.get("event") == "observed", "Prior app did not resume")
        write(self.marker, b"restored")


@contextlib.contextmanager
def refused():
    try:
        yield
    except Refused:
        return
    raise AssertionError("Unsafe file transition accepted")


def check_route(path, package, runner, original, candidate):
    require(path.read_bytes() == package, "Transfer changed data")
    path.chmod(0o600)

    @contextlib.contextmanager
    def scenario():
        with tempfile.TemporaryDirectory(dir="/fixture") as name:
            yield Trial(Path(name), runner, original, candidate)

    with scenario() as trial:
        for inputs in (dict(authorized=False), dict(version="unknown"), dict(available=1)):
            with refused():
                trial.install(path, package, **inputs)
        other = trial.active.parent / "alternate"
        for damaged in (package[:-1], b"!" + package[1:]):
            write(other, damaged)
            with refused():
                trial.install(other, package)
        other.unlink()
        other.symlink_to(path.resolve())
        with refused():
            trial.install(other, package)
        require(trial.initial() and not trial.marker.exists(), "Failed preflight changed files")
    with scenario() as trial:
        trial.install(path, package)
        trial.commit()
        require(not trial.resume(), "Accepted change undone without a request")
        with refused():
            trial.install(path, package)
        trial.rollback()
    with scenario() as trial:
        trial.install(path, package)
        # The app exits before presenting anything. The supervisor remains independent.
        failed = subprocess.run([*trial.arm, "--invalid-lab-mode"], capture_output=True, timeout=5)
        require(failed.returncode == 2 and not failed.stdout, "Expected failed startup")
        require(trial.resume(), "Failed launch did not roll back")
    with scenario() as trial:
        child = os.fork()
        if child == 0:
            try:
                trial.install(path, package, interrupt=True)
            finally:
                os._exit(1)
        require(os.waitpid(child, 0)[1] == 75 << 8, "Expected interrupted activation")
        require(regular(trial.active, candidate, 0o755) and
                regular(trial.prefs, trial.before, 0o600), "Missing partial transition")
        require(trial.resume() and not trial.resume(), "Expected a single rollback")
    with scenario() as trial:
        trial.install(path, package)
        write(trial.old, b"incomplete")
        with refused():
            trial.rollback()
        trial.old.unlink()
        with refused():
            trial.rollback()
        require(regular(trial.active, candidate, 0o755), "Damaged snapshot applied")
    with scenario() as trial:
        trial.install(path, package)
        write(trial.prefs, b"new owner change")
        with refused():
            trial.rollback()
        require(regular(trial.prefs, b"new owner change", 0o600), "Independent settings lost")


def main():
    require(Path.cwd() == Path("/fixture") and os.getuid() != 0 and
            Path(__file__).resolve() == Path("/checks/rollback_lab.py") and
            len(sys.argv) == 2 and sys.argv[1] in ("/usr/bin/qemu-arm", "/usr/bin/qemu-arm-static"),
            "Use make check-home-rollback")
    os.umask(0o077)
    original = Path("/checks/lumo-manager").read_bytes()
    candidate = Path("/checks/lumo-home").read_bytes()
    # A private test envelope. No vendor bytes or previous program in the payload.
    header = {"test": "Lumo Home", "model": "M60-D1", "group": 215, "version": "11.0.120.1-1",
              "bytes": len(candidate), "payload": digest(candidate), "previous": digest(original)}
    package = json.dumps(header, sort_keys=True).encode() + b"\n" + candidate
    source = Path("transfer")
    write(source, package)
    for method in (usb, ssh):
        incoming = method(source)
        check_route(incoming, package, sys.argv[1], original, candidate)
        print(method.__name__.upper(), "identical payload, startup, manual rollback, failed launch,"
              " interrupted activation and refusal checks passed.")
    print("Original ARM process answered after all six restorations. No physical device used.")


if __name__ == "__main__":
    main()
