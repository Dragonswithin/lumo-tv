# SPDX-License-Identifier: GPL-2.0-or-later
"""Test capture and preview without Qt, hardware or a sound service."""

from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from sound import BASE, BLOCK_BYTES, HEADER, SLOT, SLOTS, STRIDE, Block, Capture, Preview


def pulse(n, level=20):
    return Block(n, n * 10_000, level, (n & 65535).to_bytes(2, "little") * (BLOCK_BYTES // 2))


class Trace(unittest.TestCase):
    def setUp(self):
        self.memory = bytearray(4096 + SLOTS * STRIDE)
        self.capture = Capture(42)
        self.enterContext(patch("sound.os.pread", side_effect=self.read))

    def read(self, fd, size, address):
        self.assertEqual(fd, 42)
        return bytes(self.memory[address - BASE:address - BASE + size])

    def publish(self, epoch, n, *, level=20, running=1, start=0):
        HEADER.pack_into(self.memory, 0, epoch, running, n, start)
        offset = 4096 + (n - 1) % SLOTS * STRIDE
        block = pulse(n, level)
        SLOT.pack_into(self.memory, offset, n, epoch, block.time_us & 0xffffffff, level, block.data,
                       block.time_us >> 32)

    def test_two_hour_seek_does_not_wrap_the_pcm_clock(self):
        n = 2 * 3600 * 100
        self.publish(1, n, start=n - 1)
        self.assertEqual(self.capture.read(), [pulse(n)])
        self.assertEqual(self.capture.lost, 0)

    def test_overrun_restart_and_stop(self):
        for i in range(1, SLOTS + 4):
            self.publish(1, i)
        self.assertEqual(self.capture.read(), [pulse(i) for i in range(4, SLOTS + 4)])
        self.assertEqual(self.capture.lost, 3)
        self.assertEqual(self.capture.read(), [])
        self.publish(2, 1, running=0)
        self.assertEqual(self.capture.read(), [pulse(1)])
        self.assertEqual(self.capture.lost, 0)
        self.assertFalse(self.capture.running)

    def test_retry_torn_slot_and_discard_old_film(self):
        self.publish(1, 1)
        self.memory[4096] = 0
        self.assertEqual(self.capture.read(), [])
        self.publish(1, 1)

        def restart(fd, size, address):
            value = self.read(fd, size, address)
            if size == 8:
                self.publish(2, 1)
            return value

        with patch("sound.os.pread", side_effect=restart):
            self.assertEqual(self.capture.read(), [])
        self.assertFalse(self.capture.running)
        self.assertEqual(self.capture.read(), [pulse(1)])
        self.assertEqual(self.capture.epoch, 2)

    def test_bad_record(self):
        self.publish(1, 1, level=101)
        with self.assertRaises(ValueError):
            self.capture.read()
        self.publish(1, 1, running=2)
        with self.assertRaises(ValueError):
            self.capture.read()

    def test_resume_marks_skipped_prefix_without_reporting_loss(self):
        self.publish(3, 317, start=316)
        self.assertEqual(self.capture.read(), [pulse(317)])
        self.assertEqual((self.capture.cursor, self.capture.lost), (317, 0))
        self.publish(4, 18, start=17)
        self.assertEqual(self.capture.read(), [pulse(18)])


class Listen(unittest.TestCase):
    def setUp(self):
        self.capture = SimpleNamespace(epoch=1, running=True)
        self.preview = Preview()
        self.preview.open = self.fake_output

    def fake_output(self):
        self.preview.sink = Mock()
        self.preview.sink.state.return_value.name = "ActiveState"
        self.preview.stream = Mock()
        self.preview.stream.write.side_effect = len

    def test_partial_writes_and_mute(self):
        blocks = [pulse(i) for i in range(1, 7)]
        self.preview.play(self.capture, blocks)
        self.preview.stream.write.assert_called_once_with(b"".join(b.data for b in blocks))
        self.preview.stream.write.side_effect = lambda data: 400
        self.preview.play(self.capture, [pulse(7)])
        self.assertEqual(self.preview.pending, pulse(7).data[400:])
        sink = self.preview.sink
        self.preview.play(self.capture, [pulse(8, level=0)])
        sink.reset.assert_called_once()
        self.assertFalse(self.preview.pending)
        self.assertIsNone(self.preview.sink)

    def test_skip_stale_audio_and_stop(self):
        blocks = [pulse(i) for i in range(1, 11)]
        self.preview.play(self.capture, blocks)
        self.preview.stream.write.assert_called_once_with(b"".join(b.data for b in blocks[-4:]))
        sink = self.preview.sink
        self.capture.running = False
        self.preview.play(self.capture, blocks)
        sink.reset.assert_called_once()
        self.assertIsNone(self.preview.sink)

    def test_refuse_loud_samples(self):
        with self.assertRaises(ValueError):
            self.preview.play(self.capture, [pulse(5000)])
        self.assertIsNone(self.preview.sink)


if __name__ == "__main__":
    unittest.main()
