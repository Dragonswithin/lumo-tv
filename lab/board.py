# SPDX-License-Identifier: GPL-2.0-or-later
"""One ephemeral M60-D1. Only newly built open components go into the card."""

import os
import socket
import struct
import tempfile
from time import monotonic

from radio import Radio

from sim import engines, isolated, media, process, profile
from sim import sx7_controller as controller
from sim import sx7a_remote as infrared

WIDTH, HEIGHT = 1920, 1080
PAGE = WIDTH * HEIGHT * 4
OSD = 0x25700000
MARKER = b"Lumo M60 QEMU v1"
CONTACTS = {
    "Volume +": controller.KEY_VOLUME_UP,
    "Volume -": controller.KEY_VOLUME_DOWN,
    "Input": controller.KEY_INPUT,
}


def card(stack, products, scenario):
    scratch = stack.enter_context(tempfile.TemporaryDirectory(prefix="lumo-tv.", dir="/var/tmp"))
    image = stack.enter_context(tempfile.TemporaryFile(dir=scratch))  # noqa: SIM115
    fd = image.fileno()
    os.ftruncate(fd, profile.M60_D1.card_bytes)

    def component(filename, limit):
        path = products / filename
        if not path.is_file() or not 0 < path.stat().st_size <= limit:
            raise ValueError(f"Missing or oversized {filename}")
        return path.read_bytes()

    def place(offset, data):
        if os.pwrite(fd, data, offset) != len(data):
            raise OSError("Incomplete disposable card")

    place(0, component("u-boot-spl.bin", 6144))
    # The CPU model concatenates boot1, boot2, RPMB and user areas.
    user = 9216
    place((user + 14336) * 512, component("u-boot.img", 512 * 1024))
    fit = component("m60.itb", 0x3000 * 512)
    broken = bytearray(fit)
    broken[9000] ^= 0x20
    place((user + 620544) * 512, broken if scenario in {"fallback", "corrupt"} else fit)
    place((user + 522240) * 512, broken if scenario == "corrupt" else fit)
    return fd


def network(stack, products, lan):
    control, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    stack.callback(control.close)
    control.settimeout(5)
    with peer:
        cmd, keep = stack.enter_context(isolated.sandbox(
            (products / "m60-phone").read_bytes(),
            {"libslirp.so.0": (products / "libslirp.so.0").read_bytes()},
            [str(lan), str(peer.fileno())],
        ))
        helper = process.launch_isolated(stack, cmd, (*keep, lan, peer.fileno()))
    return control, helper


class Board:
    def __init__(self, stack, products, scenario=""):
        self.stack = stack
        self.engines = engines.load()
        self.expected = (products / "controller.bin").read_bytes()
        self.cpu51 = None
        self.log = ""
        self.frame = 0
        self.release = 0
        self.held = None
        self.available = 0

        def area(name, mib):
            return stack.enter_context(media.trial_disk(name, mib * profile.MIB))

        disk = card(stack, products, scenario)
        self.ram = area("sx7ram", process.RAM_MIB)
        if scenario != "unmarked":
            os.pwrite(self.ram, MARKER, 0x1000)
        os.pwrite(self.ram, os.urandom(64), 0x1010)
        self.io = area("sx7io", process.BUS_MIB)
        self.link = area("sx7mcu", 1)
        self.video = area("sx7video", 1)
        self.lan = area("sx7lan", 1)
        self.radio = Radio(stack)
        if scenario == "bluetooth":
            self.network, self.helper = None, None
        else:
            self.network, self.helper = network(stack, products, self.lan)
        args = [
            *process.common(),
            *process.shared("sx7lan", self.lan, 1),
            *process.shared("sx7io", self.io, process.BUS_MIB),
            *process.shared("sx7video", self.video, 1),
            *process.shared("sx7mcu", self.link, 1),
            *process.shared("sx7ram", self.ram, process.RAM_MIB),
            "-M", "lumo-sx7,memory-backend=sx7ram", "-m", f"{process.RAM_MIB}M",
            "-cpu", "cortex-a9,midr=0x414fc091", "-smp", "4",
            "-drive", f"if=sd,format=raw,snapshot=on,file=/proc/self/fd/{disk}",
            "-chardev", f"socket,id=early,fd={self.radio.port.fileno()}",
            "-serial", "chardev:early", "-serial", "stdio",
        ]
        cmd, keep = stack.enter_context(isolated.sandbox(
            self.engines["qemu-system-arm"], {"libfdt.so.1": self.engines["libfdt.so.1"]}, args,
        ))
        self.started = monotonic()
        self.cpu = process.launch_isolated(
            stack, cmd, (*keep, self.ram, self.io, self.link, self.video, self.lan, disk, self.radio.port.fileno())
        )
        self.radio.port.close()
        os.set_blocking(self.cpu.stdout.fileno(), False)

    def start_controller(self):
        header = controller.HEADER
        ready, count, *_ = header.unpack(os.pread(self.link, header.size, 0))
        if not ready:
            return
        if count != len(self.expected) or os.pread(self.link, count, header.size) != self.expected:
            raise ValueError("The guest uploaded unexpected controller code")
        cmd, keep = self.stack.enter_context(isolated.sandbox(
            self.engines["ucsim_51"], {"rom.hex": controller.intel_hex(self.expected)},
            ["-q", "-b", "-R", "1", "-t", "C52", "-S", "out=/dev/stderr,raw", "/inputs/rom.hex"],
        ))
        i = cmd.index("--")
        cmd[i:i] = ["--setenv", "LUMO_MCU_FD", str(self.link), "--setenv", "LUMO_PANEL_FD", str(self.io)]
        self.cpu51 = process.launch_isolated(self.stack, cmd, (*keep, self.link, self.io))
        self.cpu51.stdin.write(b"run\n")

    def press(self, button):
        if not self.cpu51 or self.held or monotonic() < self.available:
            return False
        controller.keypad(self.link, CONTACTS[button])
        self.held = button
        self.minimum = monotonic() + 0.14
        self.release = monotonic() + 8
        return True

    def lift(self, button):
        if button == self.held:
            self.release = max(monotonic(), self.minimum)

    def ir(self, key):
        return infrared.send_frame(self.link, infrared.KEYS[key])

    def tick(self):
        if self.release and monotonic() >= self.release:
            controller.keypad(self.link, 0)
            self.release = 0
            self.held = None
            self.available = monotonic() + 0.14
        data = self.cpu.stdout.read(65536)
        if data:
            self.log = (self.log + data.decode(errors="replace").replace("\r", ""))[-131072:]
        if self.cpu.poll() is not None or (self.helper and self.helper.poll() is not None):
            raise RuntimeError("Virtual board or private link stopped")
        if self.cpu51 is None:
            self.start_controller()
        elif self.cpu51.poll() is not None:
            raise RuntimeError("Controller stopped")
        if any(s in self.log for s in ("LUMO fault", "LUMO controller error", "Kernel panic")):
            raise RuntimeError("Guest failed to start")
        return bool(data)

    def pixels(self):
        # Use only the page the emulated blender has actually latched.
        def status():
            return struct.unpack("=I", os.pread(self.video, 4, 0))[0]

        word = status()
        slot = word & 3
        if word == self.frame or slot not in (1, 2):
            return None
        data = os.pread(self.ram, PAGE, OSD + (slot - 1) * PAGE)
        if status() != word or len(data) != PAGE:
            return None
        self.frame = word
        return data
