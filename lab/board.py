# SPDX-License-Identifier: GPL-2.0-or-later
"""One ephemeral M60-D1. Only newly built open components go into the card."""

import os
import socket
import struct
import tempfile
from time import monotonic

import apps
from radio import Radio
from sound import BASE as MEDIA

from sim import engines, isolated, media, process, profile
from sim import sx7_controller as controller
from sim import sx7a_cables as cables
from sim import sx7a_remote as infrared
from sim import sx7a_signals as signals

WIDTH, HEIGHT = 1920, 1080
PAGE = WIDTH * HEIGHT * 4
OSD = 0x25700000
RX_CODE = 0x0bc00000
RX_REQUEST = 0x05024058
RX_REPLY = 0x094c0030
RX_ENTRY = 0x094c00d8
RX_START = 0xabc00000
MARKER = b"Lumo M60 QEMU v1"
PREFERENCES = MEDIA + 24  # One versioned word, never pairing or login data.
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


def network(stack, products, lan, library):
    control, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    stack.callback(control.close)
    control.settimeout(5)
    with peer:
        cmd, keep = stack.enter_context(isolated.sandbox(
            (products / "m60-phone").read_bytes(),
            {"libslirp.so.0": (products / "libslirp.so.0").read_bytes()},
            [str(lan), str(peer.fileno())],
        ))
        if library is not None:
            # This directory contains just the dedicated Unix socket. The
            # network helper still has no host interface or Internet route.
            pos = cmd.index("--")
            cmd[pos:pos] = ["--ro-bind", str(library.link), "/library"]
        helper = process.launch_isolated(stack, cmd, (*keep, lan, peer.fileno()))
    return control, helper


class Board:
    def __init__(self, stack, products, catalog, scenario="", library=None, preferences=None,
                 pairing=None, installed=None):
        if not hasattr(signals.Monitor, "status"):
            raise SystemExit("Update the Lumo TV Emulator checkout and run make engines there.")
        self.stack = stack
        self.engines = engines.load()
        self.expected = (products / "controller.bin").read_bytes()
        self.receiver = (products / "receiver.bin").read_bytes()
        self.cpu51 = None
        self.display = None
        self.log = ""
        self.trace = bytearray() if scenario in ("uhd-long", "uhd-seek") else None
        self.frame = 0
        self.osd = None
        self.raster_status = (0, 0, 0, 0)
        self.raster = None
        self.decoder = self.uhd = None
        self.cables = cables.Cables()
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
        if library is not None:
            os.pwrite(self.ram, b"JFLB", MEDIA + 16)
            if library.engine:
                from sim import uhd
                self.decoder = uhd.Engine(stack, self.ram, library.engine, library.mbps)
        if preferences is not None:
            if len(preferences) != 4 or os.pwrite(self.ram, preferences, PREFERENCES) != 4:
                raise ValueError("Invalid virtual TV settings")
        if pairing is not None:
            pairing.prepare(self.ram)
        catalog.prepare(self.ram, installed)
        self.io = area("sx7io", process.BUS_MIB)
        self.link = area("sx7mcu", 1)
        self.video = area("sx7video", 1)
        monitor = signals.Monitor
        self.monitor = monitor(area(monitor.NAME, monitor.MIB))
        self.lan = area("sx7lan", 1)
        self.radio = Radio(stack)
        if scenario in ("bluetooth", "focus-bluetooth", "reconnect-bluetooth", "audio", "offline"):
            self.network, self.helper = None, None
        else:
            self.network, self.helper = network(stack, products, self.lan, library)
        args = [
            *process.common(),
            *process.shared("sx7lan", self.lan, 1),
            *process.shared("sx7io", self.io, process.BUS_MIB),
            *process.shared("sx7video", self.video, 1),
            *process.shared(monitor.NAME, self.monitor.fd, monitor.MIB),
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
            stack, cmd, (*keep, self.ram, self.io, self.link, self.video, self.monitor.fd, self.lan, disk, self.radio.port.fileno())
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
        own = "lumo-controller" in self.engines
        if own:
            engine, inputs = "lumo-controller", {"program.bin": self.expected}
            args = ["/inputs/program.bin"]
        else:
            # An older emulator has uCsim, which waits for a word before it runs the program.
            engine, inputs = "ucsim_51", {"rom.hex": controller.intel_hex(self.expected)}
            args = ["-q", "-b", "-R", "1", "-t", "C52", "-S", "out=/dev/stderr,raw", "/inputs/rom.hex"]
        cmd, keep = self.stack.enter_context(isolated.sandbox(self.engines[engine], inputs, args))
        i = cmd.index("--")
        cmd[i:i] = ["--setenv", "LUMO_MCU_FD", str(self.link), "--setenv", "LUMO_PANEL_FD", str(self.io)]
        self.cpu51 = process.launch_isolated(self.stack, cmd, (*keep, self.link, self.io))
        if not own:
            self.cpu51.stdin.write(b"run\n")

    def start_display(self):
        # This guest has no AV program. The display entry alone releases
        # its private engine, after checking what the ARM actually uploaded.
        entry = int.from_bytes(os.pread(self.io, 4, RX_ENTRY), "little")
        if not entry:
            return
        if entry != RX_START or os.pread(self.ram, len(self.receiver), RX_CODE) != self.receiver:
            raise ValueError("The guest uploaded unexpected display code")
        args = [
            *process.common(single_thread=True),
            *process.shared("sx7io", self.io, process.BUS_MIB),
            *process.shared("sx7ram", self.ram, process.RAM_MIB),
            *process.shared("sx7video", self.video, 1),
            "-M", "lumo-display,memory-backend=sx7ram", "-m", f"{process.RAM_MIB}M", "-smp", "1",
        ]
        with isolated.sandbox(self.engines["qemu-system-mipsel"],
                              {"libfdt.so.1": self.engines["libfdt.so.1"]}, args) as (cmd, keep):
            self.display = process.launch_isolated(self.stack, cmd, (*keep, self.ram, self.io, self.video))
        os.set_blocking(self.display.stdout.fileno(), False)

    def preferences(self):
        return os.pread(self.ram, 4, PREFERENCES)

    def installed(self):
        return os.pread(self.ram, apps.STORAGE, apps.STORE)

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
        if self.decoder:
            self.decoder.check()
        data = self.cpu.stdout.read(65536)
        if data:
            if self.trace is not None:
                self.trace.extend(data)
            self.log = (self.log + data.decode(errors="replace").replace("\r", ""))[-131072:]
        if self.cpu.poll() is not None or (self.helper and self.helper.poll() is not None):
            raise RuntimeError("Virtual board or private link stopped")
        if self.cpu51 is None:
            self.start_controller()
        elif self.cpu51.poll() is not None:
            raise RuntimeError("Controller stopped")
        if self.display is None:
            self.start_display()
        else:
            self.display.stdout.read(65536)
            if self.display.poll() is not None:
                raise RuntimeError("Display processor stopped")
        if any(s in self.log for s in ("LUMO fault", "LUMO controller error", "Kernel panic")):
            raise RuntimeError("Guest fault after boot" if self.frame else "Guest failed to start")
        return bool(data)

    def plug(self, port, word, audio):
        self.cables.connect(self.video, cables.packet(port, word))
        self.cables.connect(self.video, cables.audio_packet(port, audio))

    def inputs(self):
        return self.cables.status(self.video, self.io, True, self.link)

    def receiver_idle(self):
        return all(os.pread(self.io, 4, offset) == bytes(4) for offset in (RX_REQUEST, RX_REPLY))

    @property
    def generation(self):
        return self.raster_status[0]

    @property
    def picture(self):
        return self.raster_status[3]

    def planes(self):
        """Select the video surface paired with the last latched overlay."""
        pixels = self.pixels()
        if pixels is not None:
            self.osd = pixels
            if self.decoder:
                self.uhd = self.decoder.scanout((self.frame & 3) - 1)
        status = self.monitor.status()
        previous = self.raster_status
        if status is not None and status != previous:
            generation, key, _, _ = status
            # Drop the old socket immediately on cover or a new lock.
            # Within a lock, a copy straddling two frames is retried
            # next tick without flashing black between good pictures.
            if generation != self.generation:
                self.raster = None
                self.raster_status = (0, 0, 0, 0)
            if not generation:
                self.raster_status = status
            else:
                port, word = (key >> 16) - 1, key & 65535
                data = self.monitor.read(port, word, expected=status)
                if data is not None:
                    self.raster = signals.SOURCES[port][word], data
                    self.raster_status = status
        if pixels is None and previous == self.raster_status:
            return None
        return (self.osd, self.uhd or self.raster) if self.osd is not None else None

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
