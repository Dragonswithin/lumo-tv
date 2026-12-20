# SPDX-License-Identifier: GPL-2.0-or-later
"""Check a compiled tree against the M60-D1 profile 488 reference values."""
import subprocess
import sys


def check(tree):
    def get(node, prop, fmt="x"):
        return subprocess.check_output(
            ["fdtget", "-t", fmt, tree, "/" + node, prop], text=True
        ).strip()

    def cells(node, prop="reg"):
        return tuple(int(value, 16) for value in get(node, prop).split())

    def require(ok, label):
        if not ok:
            raise ValueError(f"Unexpected M60-D1 {label}")

    require(get("", "compatible", "s") == "lumo,m60-d1-sim lumo,sim-sx7", "target")
    banks = (0, 0xbc00000, 0x47300000, 0x18d00000, 0x98700000, 0x27900000)
    require(cells("memory@0") == banks, "RAM ranges")
    for i in range(4):
        node = f"cpus/cpu@{i}"
        require(cells(node) == (i,) and get(node, "compatible", "s") == "arm,cortex-a9", "CPU")
    require(cells("mmc@fb00a000") == (0xfb00a000, 256), "SDHCI resource")
    # IRQ registrations agree with the saved inventory. Apart from SDHCI,
    # these CPU address aliases and interrupt trigger modes are model choices.
    for node, irq in (
        ("ethernet@f5030000", 61), ("mmc@fb00a000", 62), ("display@f9500000", 116),
        ("controller@f5000000", 80), ("i2c@f502d000", 83),
    ):
        kind, number, _sense = cells(node, "interrupts")
        require(kind == 0 and number + 32 == irq, f"IRQ for {node}")
    regs = cells("display@f9500000")
    base, size = regs[-2:]
    require(len(regs) == 8 and base == 0x25700000 and size == 2 * 1920 * 1080 * 4, "OSD pages")
    require(size <= 226 << 20 and all(base + size <= start or base >= start + count
            for start, count in zip(banks[::2], banks[1::2])), "framebuffer reservation")
    mailbox = cells("receiver@f5024000")
    require(mailbox == (0xf5024000, 4096, 0xf94c0000, 4096, 0x0bc00000, 8192)
            and cells("receiver@f5024000", "interrupts") == (0, 13, 4), "virtual receiver")
    start, count = mailbox[-2:]
    require(all(start + count <= lo or start >= lo + size
                for lo, size in zip(banks[::2], banks[1::2])), "receiver RAM outside Linux")
    pcm, length = cells("media@bc02000")
    require(get("media@bc02000", "linux,uio-name", "s") == "virtual-media"
            and pcm == start + count and length == 4096 + 64 * 2048
            and pcm + length <= base and all(pcm + length <= lo or pcm >= lo + size
                for lo, size in zip(banks[::2], banks[1::2])), "isolated PCM capture")
    apps, length_apps = cells("apps@bd00000")
    require(get("apps@bd00000", "linux,uio-name", "s") == "virtual-apps"
            and (apps, length_apps) == (0x0bd00000, 4 << 20)
            and pcm + length <= apps and apps + length_apps <= base
            and all(apps + length_apps <= lo or apps >= lo + size
                    for lo, size in zip(banks[::2], banks[1::2])), "disposable app storage")
    uhd, queue = cells("uhd@c100000")
    require(get("uhd@c100000", "linux,uio-name", "s") == "virtual-uhd"
            and (uhd, queue) == (0x0c100000, 4096 + 8 * (2 << 20))
            and apps + length_apps <= uhd and uhd + queue <= base
            and all(uhd + queue <= lo or uhd >= lo + size
                    for lo, size in zip(banks[::2], banks[1::2])), "virtual UHD packet queue")
    print("Compiled tree matches the selected CPU, memory, storage, framebuffer and IRQ references.")


if __name__ == "__main__":
    check(sys.argv[1])
