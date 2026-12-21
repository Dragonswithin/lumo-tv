# SPDX-License-Identifier: GPL-2.0-or-later
"""Storage and radio pieces for a complete virtual TV restart in phone_lab.py.

A service restart (phone_lab.restart_owner) keeps the lab supervisor and the
virtual TV radio alive, so the wrapping key, generation and Bluetooth bonds
stay in memory. A complete restart loses all three. This module supplies
what must survive one, kept apart from the phone service's own directory:

* `OwnerKeys` is the supervisor's storage for the wrapping key, the
  generation it last recorded and whether an owner is paired. The service
  never opens it; it receives the key over its monitor stream as before.
  The supervisor writes it after each change it observes. A power cut can
  land between the service's save and this write, which is the one-ahead
  case home/phone/src/saved.rs accepts.
* `DurableKeyStore` keeps the TV's Bumble bonds in a file that is synced
  on every update. The lab checks that all four bonds are stored before
  the first power cut, so the phone and the accessories can resume
  encryption after the radio comes back.
* `Television` is one power cycle of the virtual TV radio. `power_cut`
  drops every TV link and removes the controller from the shared link. The
  in-memory link has no supervision timeout, so peers see an ordinary
  disconnection instead of a timeout.

Both stores live under a private 0700 directory in the run's TMPDIR, are
written atomically with fsync and are deleted with that directory. In the
lab they share the service's account; on a TV they would need a separate
owner. Nothing here touches a physical radio or the network.
"""
import contextlib
import json
import os
from pathlib import Path
from types import SimpleNamespace

from bumble import keys, l2cap

from hid_lab import check, virtual_device
from radio import SERVICE

KEY_SIZE = 32
RECORD = KEY_SIZE + 2 + 1  # key, big-endian generation, paired flag


def durable_write(path, data):
    """Replace path with data, mode 0600, surviving a power cut once returned."""
    temp = path.with_name(path.name + ".tmp")
    fd = os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        check(os.write(fd, data) == len(data), "Short storage write")
        os.fsync(fd)
    finally:
        os.close(fd)
    os.replace(temp, path)
    directory = os.open(path.parent, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)


def private(path):
    info = path.lstat()
    check(path.is_file() and not path.is_symlink() and info.st_nlink == 1
          and info.st_mode & 0o7777 == 0o600, "Unexpected TV storage file")
    return path.read_bytes()


class OwnerKeys:
    """Supervisor storage that the phone service never opens."""

    def __init__(self, root):
        self.root = Path(root)
        self.root.mkdir(mode=0o700)
        self.path = self.root / "owner"

    def save(self, state):
        data = state.key + state.generation.to_bytes(2, "big") + bytes([state.paired])
        check(len(data) == RECORD, "Invalid owner key state")
        durable_write(self.path, data)

    def load(self):
        data = private(self.path)
        check(len(data) == RECORD and data[-1] in (0, 1), "Damaged owner key storage")
        return SimpleNamespace(key=data[:KEY_SIZE],
                               generation=int.from_bytes(data[KEY_SIZE:-1], "big"),
                               paired=bool(data[-1]))


class DurableKeyStore(keys.JsonKeyStore):
    """Bumble's JSON bond file with a synced, exclusive, 0600 replacement."""

    async def save(self, db):
        durable_write(self.filename, json.dumps(db, sort_keys=True).encode())

    async def load(self):
        if self.filename.exists():
            private(self.filename)
        return await super().load()


class Television:
    """One power cycle of the virtual TV radio, with durable bonds."""

    def __init__(self, air, bonds, incoming):
        self.air, self.bonds, self.incoming = air, bonds, incoming

    async def __aenter__(self):
        self.stack = contextlib.AsyncExitStack()
        await self.stack.__aenter__()
        self.device = await virtual_device(self.air, 10, self.stack,
                                           DurableKeyStore("lumo-tv", str(self.bonds)))
        server = self.device.create_l2cap_server(
            l2cap.LeCreditBasedChannelSpec(mtu=672, mps=128), self.incoming)
        self.stack.callback(server.close)
        check(0x80 <= server.psm <= 0xff, "Invalid PSM")
        self.beacon = bytes([20, 0x21]) + SERVICE + b"\x01" + server.psm.to_bytes(2, "little")
        return self

    async def bonded(self):
        return len(await self.device.keystore.get_all())

    async def power_cut(self):
        for connection in list(self.device.connections.values()):
            await connection.disconnect()
        await self.stack.aclose()
        check(not self.device.connections, "TV links survived the power cut")

    async def __aexit__(self, *exc):
        await self.stack.aclose()
