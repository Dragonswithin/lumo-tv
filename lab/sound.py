# SPDX-License-Identifier: GPL-2.0-or-later
"""Read the open guest's PCM trace. Only an explicit click enables listening."""

from array import array
from dataclasses import dataclass
import os
import struct

BASE = 0x0BC02000
HEADER = struct.Struct("<IIII")  # epoch, running, past last block, first block after a seek
SLOT = struct.Struct("<IIII1920sI")  # sequence, epoch, us low, level, 480 pairs, us high
SLOTS = 64
STRIDE = 2048
BLOCKS = 3 * 3600 * 100
BLOCK_BYTES = 1920
QUEUE_BYTES = 8 * BLOCK_BYTES


@dataclass(frozen=True)
class Block:
    sequence: int
    time_us: int
    level: int
    data: bytes


class Capture:
    """Single reader. Never write into guest RAM or slow down a producer."""

    def __init__(self, ram):
        self.ram = ram
        self.epoch = self.cursor = self.lost = 0
        self.running = False

    def read(self):
        epoch, running, end, start = HEADER.unpack(os.pread(self.ram, HEADER.size, BASE))
        if not epoch:
            self.running = False
            return []
        if end > BLOCKS or running > 1:
            raise ValueError("Invalid clip audio report")
        if epoch != self.epoch:
            if start > end:
                return []
            self.epoch, self.cursor, self.lost = epoch, start, 0
        self.running = running == 1
        if end - self.cursor > SLOTS:
            self.lost += end - self.cursor - SLOTS
            self.cursor = end - SLOTS
        blocks = []
        while self.cursor < end:
            offset = BASE + 4096 + self.cursor % SLOTS * STRIDE
            raw = os.pread(self.ram, SLOT.size, offset)
            seq, tag, low, level, data, high = SLOT.unpack(raw)
            if seq != self.cursor + 1 or tag != epoch or raw[:8] != os.pread(self.ram, 8, offset):
                break  # torn slot or playback restarted, retry on the next tick
            if level > 100:
                raise ValueError("Invalid clip level")
            blocks.append(Block(seq, (high << 32) | low, level, data))
            self.cursor = seq
        # The guest may have stopped or started a new film during the copy.
        after, running, tail, _ = HEADER.unpack(os.pread(self.ram, HEADER.size, BASE))
        self.running = running == 1
        if after != epoch or tail < end:
            self.running = False
            return []
        return blocks


class Preview:
    """Short, bounded push queue. A slow desktop skips stale sound."""

    def __init__(self):
        self.sink = self.stream = None
        self.epoch = 0
        self.pending = bytearray()

    def close(self):
        if self.sink is not None:
            self.sink.reset()
            self.sink.deleteLater()
        self.sink = self.stream = None
        self.pending.clear()

    def open(self):
        from PySide6.QtMultimedia import QAudioFormat, QAudioSink, QMediaDevices

        fmt = QAudioFormat()
        fmt.setSampleRate(48000)
        fmt.setChannelCount(2)
        fmt.setSampleFormat(QAudioFormat.SampleFormat.Int16)
        device = QMediaDevices.defaultAudioOutput()
        if device.isNull() or not device.isFormatSupported(fmt):
            raise RuntimeError("Select a desktop output that supports 48 kHz stereo.")
        self.sink = QAudioSink(device, fmt)
        self.sink.setBufferSize(QUEUE_BYTES)
        self.stream = self.sink.start()
        if self.stream is None:
            raise RuntimeError("Could not start the desktop audio output.")

    def play(self, capture, blocks):
        if self.epoch != capture.epoch or not capture.running:
            self.close()
            self.epoch = capture.epoch
        if not capture.running:
            return
        if len(self.pending) + len(blocks) * BLOCK_BYTES > QUEUE_BYTES:
            self.close()
            blocks = blocks[-4:]
        for block in blocks:
            if not block.level:
                self.close()
                continue
            samples = array("h", block.data)
            if max(samples) > 4096 or min(samples) < -4096:
                raise ValueError("Clip exceeds the lab audio limit.")
            self.pending.extend(block.data)
        if not self.pending:
            return
        if self.sink is None:
            self.open()
        written = self.stream.write(bytes(self.pending))
        if written < 0 or self.sink.state().name == "StoppedState":
            raise RuntimeError("Check the desktop audio output.")
        del self.pending[:written]
