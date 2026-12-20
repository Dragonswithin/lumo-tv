# SPDX-License-Identifier: GPL-2.0-or-later
"""Window-scoped, anonymous storage for one opted-in virtual restart."""

import os

from sound import BASE

KEEP_PHONE = "phone"
KEY = BASE + 64
SLOT = BASE + 256
KEY_SIZE = 32
RECORD_SIZE = 4 + 1024  # commit word and the opaque envelope in m60/init/pairing.rs


def transfer(source, dest, size, start, end):
    """Copy only the reserved offsets between the two anonymous RAM files."""
    while size:
        copied = os.copy_file_range(source, dest, size, start, end)
        if not copied:
            raise OSError("Incomplete virtual phone storage transfer")
        start += copied
        end += copied
        size -= copied


class PairingStore:
    def __init__(self, stack):
        # Neither descriptor is inherited by an emulator or phone process.
        self.key = os.memfd_create("lumo-window-key", os.MFD_CLOEXEC)
        stack.callback(os.close, self.key)
        self.record = os.memfd_create("lumo-retained-phone", os.MFD_CLOEXEC)
        stack.callback(os.close, self.record)
        self.reset()

    def reset(self):
        self.available = False
        os.ftruncate(self.record, 0)
        if os.pwrite(self.key, os.urandom(KEY_SIZE), 0) != KEY_SIZE:
            raise OSError("Virtual phone storage unavailable")

    def keep(self, ram):
        try:
            transfer(ram, self.record, RECORD_SIZE, SLOT, 0)
        except OSError:
            # A failed copy leaves no restore request for the next boot.
            self.reset()

    def prepare(self, ram):
        try:
            transfer(self.key, ram, KEY_SIZE, 0, KEY)
        except OSError:
            # Storage is optional. Never let the guest use a partial key,
            # and never carry the failed restore into a later boot.
            self.available = False
            os.ftruncate(self.record, 0)
            if os.pwrite(ram, bytes(KEY_SIZE), KEY) != KEY_SIZE:
                raise OSError("Could not clear incomplete virtual phone key") from None
            return
        self.available = True
        if os.fstat(self.record).st_size:
            try:
                transfer(self.record, ram, RECORD_SIZE, 0, SLOT)
            except OSError:
                # Boot unpaired even if the commit marker arrived before
                # the rest of the record. Never retry on a later restart.
                if os.pwrite(ram, bytes(4), SLOT) != 4:
                    raise OSError("Could not invalidate incomplete pairing") from None
            finally:
                os.ftruncate(self.record, 0)
