# SPDX-License-Identifier: GPL-2.0-or-later
"""Exercise the anonymous store with synthetic byte patterns only."""

import os
import unittest
from contextlib import ExitStack

from pairing import KEY, KEY_SIZE, RECORD_SIZE, SLOT, PairingStore


class Retention(unittest.TestCase):
    def setUp(self):
        self.stack = self.enterContext(ExitStack())
        self.store = PairingStore(self.stack)
        self.sample = bytes([0x35]) * RECORD_SIZE

    def empty(self):
        fd = os.memfd_create("virtual-control-page", os.MFD_CLOEXEC)
        self.stack.callback(os.close, fd)
        os.ftruncate(fd, SLOT + RECORD_SIZE + 4)
        return fd

    def test_one_explicit_transfer_copies_only_reserved_bytes_once(self):
        first, second, third = self.empty(), self.empty(), self.empty()
        self.store.prepare(first)
        os.pwrite(first, b"left" + self.sample + b"next", SLOT - 4)
        self.store.keep(first)
        self.store.prepare(second)
        self.assertEqual(os.pread(second, RECORD_SIZE + 8, SLOT - 4), bytes(4) + self.sample + bytes(4))
        self.store.prepare(third)
        self.assertEqual(os.pread(third, RECORD_SIZE, SLOT), bytes(RECORD_SIZE))
        self.assertFalse(os.get_inheritable(self.store.key) or os.get_inheritable(self.store.record))
        self.stack.close()
        for fd in (self.store.key, self.store.record):
            with self.assertRaises(OSError):
                os.fstat(fd)

    def test_new_window_and_reset_start_empty(self):
        first = self.empty()
        os.pwrite(first, self.sample, SLOT)
        self.store.keep(first)
        other = PairingStore(self.stack)
        second = self.empty()
        other.prepare(second)
        self.assertEqual(os.pread(second, RECORD_SIZE, SLOT), bytes(RECORD_SIZE))
        self.store.reset()
        self.store.prepare(second)
        self.assertEqual(os.fstat(self.store.record).st_size, 0)
        self.assertEqual(os.pread(second, RECORD_SIZE, SLOT), bytes(RECORD_SIZE))

    def test_incomplete_transfer_is_discarded(self):
        first = self.empty()
        os.ftruncate(first, SLOT + 4)
        os.pwrite(first, self.sample[:4], SLOT)
        self.store.keep(first)
        self.assertEqual(os.fstat(self.store.record).st_size, 0)
        os.pwrite(self.store.record, self.sample[:4], 0)
        second = self.empty()
        self.store.prepare(second)
        self.assertEqual(os.pread(second, 4, SLOT), bytes(4))
        self.assertEqual(os.fstat(self.store.record).st_size, 0)

    def test_partial_key_disables_retention_for_this_boot(self):
        first, second, third = self.empty(), self.empty(), self.empty()
        self.store.prepare(first)
        self.assertTrue(self.store.available)
        os.pwrite(first, self.sample, SLOT)
        self.store.keep(first)
        os.ftruncate(self.store.key, KEY_SIZE // 2)
        self.store.prepare(second)
        self.assertFalse(self.store.available)
        self.assertEqual(os.pread(second, KEY_SIZE, KEY), bytes(KEY_SIZE))
        self.assertEqual(os.pread(second, RECORD_SIZE, SLOT), bytes(RECORD_SIZE))
        self.assertEqual(os.fstat(self.store.record).st_size, 0)
        self.store.reset()
        self.store.prepare(third)
        self.assertTrue(self.store.available)
        self.assertEqual(os.pread(third, RECORD_SIZE, SLOT), bytes(RECORD_SIZE))


if __name__ == "__main__":
    unittest.main()
