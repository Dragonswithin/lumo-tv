# SPDX-License-Identifier: GPL-2.0-or-later
"""Offscreen rollback test. Runs only inside the disposable namespace in rollback.sh.

Both sides of the transfer are local. The account is synthetic and unprivileged.
No command takes a device, package, account or target path from a TV owner.
"""
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

from lab import Lab, SIZE, require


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


def prepare_ssh(runner):
    # OpenSSH's stdio mode connects the two ends without any listening socket.
    # Use new keys, a pinned host identity, a single fixed receiver and no agent.
    for name in ("server", "client"):
        run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "test", "-f", name)
    Path("known").write_bytes(b"lumo-lab " + Path("server.pub").read_bytes())
    base = """HostKey /fixture/server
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
"""
    Path("server.conf").write_text(base + "ForceCommand /usr/bin/cat > /fixture/from-ssh\n")
    # A second authenticated session accepts one fixed owner decision.
    # The ARM receivers have no knowledge of app paths or rollback steps.
    for action in ("undo", "keep"):
        Path(f"{action}.conf").write_text(
            base + f"ForceCommand /usr/bin/timeout 5 {runner} -cpu cortex-a9 /checks/lumo-lab-{action}\n")


def client(config, *options):
    return ["ssh", "-F", "/dev/null", "-T", "-o", "BatchMode=yes", "-o",
            "StrictHostKeyChecking=yes", "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none",
            "-o", "GlobalKnownHostsFile=/dev/null", "-o", "UserKnownHostsFile=/fixture/known",
            "-o", f"ProxyCommand=/usr/bin/sshd -ei -f /fixture/{config}.conf",
            "-i", "/fixture/client", *options, "lumotest@lumo-lab"]


def transfer(data, *, to="server", status=0, reuse=None):
    # `reuse` sends the command over a connection that is already open.
    options = ("-S", str(reuse)) if reuse else ()
    result = subprocess.run([*client(to, *options), "receive"],
                            input=data, stdout=subprocess.PIPE, timeout=10)
    require(result.returncode == status and not result.stdout,
            f"Unexpected SSH receiver status {result.returncode}")


def servers():
    """Names of the live SSH server processes in this private namespace."""
    found = set()
    for item in Path("/proc").glob("[0-9]*/stat"):
        with contextlib.suppress(OSError):
            name, rest = item.read_text().split("(", 1)[1].rsplit(") ", 1)
            if name.startswith("sshd") and rest[0] != "Z":  # Skip finished helpers.
                found.add(name)
    return found


@contextlib.contextmanager
def existing_login():
    """The owner's login before a change, left open. Yields its socket and server."""
    path = Path("before-change")
    master = subprocess.Popen(client("keep", "-M", "-N", "-S", str(path)), stdin=subprocess.DEVNULL)
    try:
        until = time.monotonic() + 10
        while not path.exists():
            require(master.poll() is None and time.monotonic() < until, "Owner could not log in")
            time.sleep(0.02)
        # OpenSSH 9.8 and later run each connection in a separate program.
        (server,) = servers()
        yield path, server
        run(*client("keep", "-q", "-S", str(path), "-O", "exit"))
        master.wait(timeout=5)
    finally:
        if master.poll() is None:
            master.kill()
            master.wait()


def changed_now(server):
    """Supervisor's note, written once a change is active. See package/src/login.rs."""
    seconds, hundredths = Path("/proc/uptime").read_text().split()[0].split(".")
    write(Path("login-after"), int(seconds + hundredths).to_bytes(8, "big") + server.encode())


def ssh(source):
    transfer(source.read_bytes())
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


class PresentationTimeout(Refused):
    pass


@contextlib.contextmanager
def time_limit(until):
    """Interrupt a blocked display check inside this single-purpose lab process."""
    def expired(*_):
        raise PresentationTimeout

    if until is None or until <= time.monotonic():
        raise PresentationTimeout
    require(signal.getitimer(signal.ITIMER_REAL) == (0, 0), "Another alarm is active")
    prior = signal.signal(signal.SIGALRM, expired)
    try:
        signal.setitimer(signal.ITIMER_REAL, max(0.000001, until - time.monotonic()))
        yield
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, prior)


class StoppedDisplay(Lab):
    """Leave the pipe open without taking the rest of the first picture."""
    stalled = False

    def read_frame(self, size):
        stream = self.child.stdout
        require(size == SIZE and self.screen["page"] == "home" and not self.screen["ready"],
                "Expected Home's first frame")
        require(len(stream.read(1024)) == 1024 and self.child.poll() is None,
                "Missing the first part of the picture")
        capacity = fcntl.fcntl(stream.fileno(), fcntl.F_GETPIPE_SZ)
        require(capacity + 65536 < size, "A complete frame could fit in the pipe")
        self.stalled = True
        while True:
            signal.pause()


def verify(runner, source):
    """Read once from private staging. Never use a public key from the transfer."""
    maximum = 4 * 1024 * 1024 + 256
    try:
        fd = os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            info = os.fstat(fd)
            if not (stat.S_ISREG(info.st_mode) and info.st_nlink == 1
                    and info.st_uid == os.getuid() and info.st_gid == os.getgid()
                    and stat.S_IMODE(info.st_mode) == 0o600 and 0 < info.st_size <= maximum):
                raise Refused
            with os.fdopen(fd, "rb", closefd=False) as stream:
                data = stream.read(maximum + 1)
        finally:
            os.close(fd)
    except OSError as exc:
        raise Refused from exc
    if len(data) != info.st_size:
        raise Refused
    check = subprocess.run([runner, "-cpu", "cortex-a9", "/checks/lumo-lab-verify"],
                           input=data, capture_output=True, timeout=10)
    if check.returncode == 3 and not check.stdout:
        raise Refused
    require(check.returncode == 0 and check.stdout, "ARM verifier failed")
    return check.stdout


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
        self.deadline = None
        write(self.active, self.reference, 0o755)
        write(self.prefs, self.before)
        write(self.other, b"keep")

    def initial(self):
        return regular(self.active, self.reference, 0o755) and regular(self.prefs, self.before, 0o600)

    def install(self, incoming, *, authorized=True, model="M60-D1", version="11.0.120.1-1",
                group=215, available=None, interrupt=False):
        if available is None:
            available = shutil.disk_usage(self.active.parent).free
        needed = len(self.reference) + len(self.next) + len(self.before) + len(self.after) + 65536
        if not (authorized and (model, version, group) == ("M60-D1", "11.0.120.1-1", 215)
                and available >= needed and self.initial()
                and not any(os.path.lexists(name) for name in (self.marker, self.old, self.saved))):
            raise Refused
        data = verify(self.arm[0], incoming)
        require(data == self.next, "Signed file did not contain the expected ARM program")
        write(self.old, self.active.read_bytes())
        write(self.saved, self.prefs.read_bytes())
        if not self.snapshot_ok() or not self.initial():
            raise Refused
        write(self.marker, b"pending")
        self.deadline = time.monotonic() + 15
        write(self.active, data, 0o755)
        if interrupt:
            os._exit(75)  # Simulate a stopped installer between two file replacements.
        write(self.prefs, self.after)

    def snapshot_ok(self):
        return regular(self.old, self.reference, 0o600) and regular(self.saved, self.before, 0o600)

    def verify_home(self, display=Lab):
        require(regular(self.active, self.next, 0o755), "Unexpected candidate")
        with display(self.arm) as app:
            try:
                with time_limit(self.deadline):
                    app.observe(1)
                    for key, page in (("home", "home"), ("down", "home"), ("ok", "signal"),
                                      ("back", "home"), ("exit", "closed")):
                        require(app.key(key) == page, "Unhealthy candidate")
                    require(len(app.frames) == 4 and not app.history, "Unexpected presentation")
            except PresentationTimeout:
                app.child.kill()
                app.child.wait(timeout=3)
                raise

    def commit(self, *, approved, display=Lab):
        def eligible():
            return (approved and self.deadline is not None and time.monotonic() < self.deadline
                    and regular(self.marker, b"pending", 0o600) and self.snapshot_ok()
                    and regular(self.active, self.next, 0o755) and regular(self.prefs, self.after, 0o600))
        if not eligible():
            raise Refused
        self.verify_home(display)
        if not eligible():
            raise Refused
        write(self.marker, b"accepted")

    def resume(self):
        if any(regular(self.marker, state, 0o600) for state in (b"pending", b"reverting")):
            self.rollback()
            return True
        return False

    def rollback(self, *, interrupt=False):
        # Never ask the failed candidate to restore itself. Allow partial
        # transitions, but never discard a later, independent change.
        if not (any(regular(self.marker, state, 0o600) for state in (b"pending", b"accepted", b"reverting")) and
                self.snapshot_ok() and
                any(regular(self.active, app, 0o755) for app in (self.reference, self.next)) and
                any(regular(self.prefs, p, 0o600) for p in (self.before, self.after))):
            raise Refused
        write(self.marker, b"reverting")
        write(self.active, self.old.read_bytes(), 0o755)
        if interrupt:
            os._exit(76)  # Undo interrupted with the new preferences still present.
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


def checked_undo(role, serial, unchanged):
    """Deliver one request for an independently assigned trial through SSH."""
    number, receipt = Path("active-trial"), Path("owner-undo")
    require(role in ("H", "C") and serial > 1 and not number.exists() and not receipt.exists(),
            "Unexpected owner state")
    other = "C" if role == "H" else "H"
    tag = role.encode() + serial.to_bytes(8, "big")
    record = f"UNDO {role} {serial:016x}\n".encode()
    write(number, tag)
    try:
        for bad in (f"UNDO {role} {serial - 1:016x}\n".encode(),
                    f"UNDO {other} {serial:016x}\n".encode(),
                    record[:-1], record + b"!", b"KEEP" + record[4:]):
            transfer(bad, to="undo", status=3)
            require(not receipt.exists() and unchanged(), "Invalid request affected the trial")
        transfer(record, to="undo")
        require(regular(receipt, record, 0o600), "Owner request was not saved")
        transfer(record, to="undo", status=4)
        require(regular(receipt, record, 0o600) and regular(number, tag, 0o600) and unchanged(),
                "Owner request changed the app or lost its trial")
        return receipt.read_bytes()
    finally:
        number.unlink(missing_ok=True)
        receipt.unlink(missing_ok=True)


def checked_keep(role, serial, before, unchanged):
    """Approve through a login made after the change. The one from before must fail."""
    number, receipt, note = Path("active-trial"), Path("owner-keep"), Path("login-after")
    require(not number.exists() and not receipt.exists() and note.exists(), "Unexpected owner state")
    tag = role.encode() + serial.to_bytes(8, "big")
    record = f"KEEP {role} {serial:016x}\n".encode()
    write(number, tag)
    try:
        transfer(record, to="keep", status=5, reuse=before)
        for bad in (f"KEEP {role} {serial - 1:016x}\n".encode(), record[:-1], record + b"!",
                    b"UNDO" + record[4:]):
            transfer(bad, to="keep", status=3)
        # Undo wins: an approval cannot follow it.
        write(Path("owner-undo"), b"UNDO" + record[4:])
        transfer(record, to="keep", status=4)
        Path("owner-undo").unlink()
        require(not receipt.exists() and unchanged(), "A refused approval affected the trial")
        transfer(record, to="keep")
        require(regular(receipt, record, 0o600), "Owner approval was not saved")
        transfer(record, to="keep", status=4)
        require(regular(receipt, record, 0o600) and unchanged(), "Approval was replaced")
        return True
    finally:
        for name in (number, receipt, note, Path("owner-undo")):
            name.unlink(missing_ok=True)


def request_undo(trial, serial):
    # Run only after the accepted candidate has closed. No phone, Home
    # process, original transfer file or signing key participates.
    def unchanged():
        return regular(trial.marker, b"accepted", 0o600) and regular(trial.active, trial.next, 0o755)

    checked_undo("H", serial, unchanged)
    trial.rollback()
    require(not trial.resume() and regular(trial.marker, b"restored", 0o600),
            "Owner rollback ran more than once")


def control_receipt():
    # One fixed comparison, with a separate supervisor outside this pipe.
    # Only the accepted receipt can cross this boundary.
    trial, receipt, lab = Path("active-trial"), Path("owner-undo"), Path("/fixture")
    write(trial, b"C" + (2).to_bytes(8, "big"))
    try:
        # The receiver also refuses its lab directory once others can enter it.
        lab.chmod(0o710)
        transfer(b"UNDO C 0000000000000002\n", to="undo", status=1)
    finally:
        lab.chmod(0o700)
        trial.unlink(missing_ok=True)
    require(not receipt.exists(), "Receiver accepted a shared directory")
    with existing_login() as (before, server):
        changed_now(server)
        checked_keep("C", 2, before, lambda: True)
    message = checked_undo("C", 2, lambda: True)
    require(message == b"UNDO C 0000000000000002\n", "Unexpected Control receipt")
    return message


def check_route(path, package, runner, original, candidate, serial):
    require(path.read_bytes() == package, "Transfer changed data")
    path.chmod(0o600)

    @contextlib.contextmanager
    def scenario():
        with tempfile.TemporaryDirectory(dir="/fixture") as name:
            yield Trial(Path(name), runner, original, candidate)

    with scenario() as trial:
        for inputs in (dict(authorized=False), dict(model="unknown"), dict(group=0),
                       dict(version="unknown"), dict(available=1)):
            with refused():
                trial.install(path, **inputs)
        other = trial.active.parent / "alternate"
        for damaged in (package[:-1], b"!" + package[1:], package + b"extra",
                        Path("/checks/other.test").read_bytes()):
            write(other, damaged)
            with refused():
                trial.install(other)
        other.unlink()
        other.symlink_to(path.resolve())
        with refused():
            trial.install(other)
        other.unlink()
        other.hardlink_to(path)
        with refused():
            trial.install(other)
        other.unlink()
        for saved in (trial.old, trial.saved):
            write(saved, b"existing backup")
            with refused():
                trial.install(path)
            require(regular(saved, b"existing backup", 0o600), "An existing backup was overwritten")
            saved.unlink()
        require(trial.initial() and not trial.marker.exists(), "Failed preflight changed files")
    with scenario() as trial:
        with existing_login() as (before, server):
            trial.install(path)
            changed_now(server)
            approved = checked_keep("H", serial, before,
                                    lambda: regular(trial.marker, b"pending", 0o600))
        trial.commit(approved=approved)
        require(not trial.resume(), "Accepted change undone without a request")
        with refused():
            trial.install(path)
        request_undo(trial, serial)
    with scenario() as trial:
        trial.install(path)
        # The app exits before presenting anything. The supervisor remains independent.
        failed = subprocess.run([*trial.arm, "--invalid-lab-mode"], capture_output=True, timeout=5)
        require(failed.returncode == 2 and not failed.stdout, "Expected failed startup")
        require(trial.resume(), "Failed launch did not roll back")
    with scenario() as trial:
        trial.install(path)
        screen = StoppedDisplay(trial.arm)
        trial.deadline = time.monotonic() + 2
        try:
            trial.commit(approved=True, display=lambda _: screen)
        except PresentationTimeout:
            require(screen.stalled and screen.child.returncode == -signal.SIGKILL and
                    regular(trial.marker, b"pending", 0o600), "Missing display stall")
        else:
            raise AssertionError("Accepted a partial screen")
        require(trial.resume() and not trial.resume(), "Display stall did not roll back once")
    with scenario() as trial:
        child = os.fork()
        if child == 0:
            try:
                trial.install(path, interrupt=True)
            finally:
                os._exit(1)
        require(os.waitpid(child, 0)[1] == 75 << 8, "Expected interrupted activation")
        require(regular(trial.active, candidate, 0o755) and
                regular(trial.prefs, trial.before, 0o600), "Missing partial transition")
        require(trial.resume() and not trial.resume(), "Expected a single rollback")
    with scenario() as trial:
        trial.install(path)
        trial.verify_home()
        with refused():
            trial.commit(approved=False)
        trial.deadline = time.monotonic() - 1
        with refused():
            trial.commit(approved=True)
        require(trial.resume(), "No timely approval and no rollback")
    with scenario() as trial:
        trial.install(path)
        trial.commit(approved=True)
        child = os.fork()
        if child == 0:
            try:
                trial.rollback(interrupt=True)
            finally:
                os._exit(1)
        require(os.waitpid(child, 0)[1] == 76 << 8, "Expected interrupted undo")
        require(regular(trial.active, original, 0o755) and regular(trial.prefs, trial.after, 0o600),
                "Missing partial undo")
        require(trial.resume() and not trial.resume(), "Partial undo failed to resume once")
    with scenario() as trial:
        trial.install(path)
        write(trial.old, b"incomplete")
        with refused():
            trial.commit(approved=True)
        with refused():
            trial.rollback()
        trial.old.unlink()
        with refused():
            trial.rollback()
        require(regular(trial.active, candidate, 0o755), "Damaged snapshot applied")
    with scenario() as trial:
        trial.install(path)
        write(trial.prefs, b"new owner change")
        with refused():
            trial.commit(approved=True)
        with refused():
            trial.rollback()
        require(regular(trial.prefs, b"new owner change", 0o600), "Independent settings lost")


def main():
    require(Path.cwd() == Path("/fixture") and os.getuid() != 0 and
            Path(__file__).resolve() == Path("/checks/rollback_lab.py") and
            len(sys.argv) >= 2 and sys.argv[2:] in ([], ["--control-receipt"]) and
            sys.argv[1] in ("/usr/bin/qemu-arm", "/usr/bin/qemu-arm-static"),
            "Use make check-home-rollback")
    os.umask(0o077)
    prepare_ssh(sys.argv[1])
    if sys.argv[2:]:
        sys.stdout.buffer.write(control_receipt())
        return
    original = Path("/checks/lumo-manager").read_bytes()
    candidate = Path("/checks/lumo-home").read_bytes()
    package = Path("/checks/home.test").read_bytes()
    source = Path("transfer")
    write(source, package)
    for serial, method in enumerate((usb, ssh), start=2):
        incoming = method(source)
        check_route(incoming, package, sys.argv[1], original, candidate, serial)
        print(method.__name__.upper(), "identical signed payload, ARM verification, startup, owner approval and undo via SSH, failed launch,"
              " stalled display, late approval, interrupted activation, interrupted undo and refusal checks passed.")
    print("Original ARM process answered after all twelve restorations. No physical device used.")


if __name__ == "__main__":
    main()
