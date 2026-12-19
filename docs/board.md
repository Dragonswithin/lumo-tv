# M60-D1 development board

This project targets the SX7A profile 488. The runnable code is for a
disposable model. Never use a successful emulated boot, checksum or
fallback as authorization to change a TV. There is no verified physical
installation or recovery path.

## Evidence from one set

The table summarizes selected saved observations. There are no raw
backups, device identifiers, account data or vendor binaries in this
repository. The public [board check](../tools/check_board.py) compares
the compiled device tree to these reference values. It does not query
a TV.

| Source | Observation | Design consequence |
| --- | --- | --- |
| Linux CPU inventory | Four Cortex-A9 r4p1 cores, part 0xc09 | Build a 32-bit ARMv7 hard-float user space. See the [Cortex-A9 manual](https://documentation-service.arm.com/static/5f0370fccafe527e86f5bfb2#page=13). |
| Linux memory map and profile | Banks at 0x00000000, 0x47300000 and 0x98700000 spanning 188, 397 and 633 MiB | Preserve gaps. The 1,218 MiB total excludes reserved regions and cannot identify fitted DRAM capacity. |
| Linux graphics and profile | 226 MiB framebuffer reservation at 0x25700000, then 199 MiB reserved for graphics. The driver reported using 183 MiB for graphics. | Map only two 1920 × 1080 ARGB pages, 16,588,800 bytes. Leave all remaining reserved memory alone. |
| Linux resources | SDHCI at 0xfb00a000 on IRQ 62, Ethernet 61, controller 80, I²C 83 and VBlender 116 | Check those IRQ assignments. Register aliases, clocking and interrupt triggers still need physical evidence. |
| Linux USB inventory | A single Broadcom USB device, 0a5c:0bdc, served Wi-Fi and Bluetooth | Keep the two virtual links separate from the unresolved physical radio. |
| Profile data | Both panel selector values were 0xff | A model default cannot identify the installed panel. |

The [Linux Broadcom ID table](https://github.com/torvalds/linux/blob/v6.12/drivers/net/wireless/broadcom/brcm80211/include/brcm_hw_ids.h#L66)
and [USB driver](https://github.com/torvalds/linux/blob/v6.12/drivers/net/wireless/broadcom/brcm80211/brcmfmac/usb.c#L1452-L1454)
associate this ID with a device already running firmware. That leaves
the cold-start identity, onboard code and availability of an entirely
open radio startup path unresolved. Do not add a vendor file to make
the driver bind.

## Open boot path in the lab

1. The launcher creates a sparse temporary card from scratch. It places
   only the built components in the modeled regions and uses a disposable
   overlay. It accepts no physical disk or captured firmware as input.
2. The modeled reset stub provides 6 KiB for U-Boot SPL. The launcher
   places a marker and fresh random seed in disposable RAM. Missing the
   marker stops SPL before storage access. The marker is an accident
   check and provides no physical safety guarantee.
3. A small board-specific read loads U-Boot proper. SPL uses the upstream
   image header and CRC path. U-Boot uses its standard SDHCI code with
   storage writes disabled. It checks the kernel, tree and ramdisk FIT
   hashes before booting. A failed primary check tries a reserve copy.
   These checks detect corruption. They do not authenticate a publisher.
4. Linux boots a RAM-only root filesystem. The kernel configuration
   excludes block storage, loadable modules, the external firmware loader,
   raw physical memory access, swap and kexec. The board deliberately
   gives the small Rust init narrow named UIO mappings. This grants it
   control of modeled devices and is unsuitable for an unverified board.
5. The C52 program decodes simulated rear contacts and NEC infrared
   frames. The ARM code draws the next page and waits for a modeled
   blender interrupt. The UI sleeps between updates. No GPU driver or
   browser is required.
6. The LAN uses Linux stmmac with two model-specific workarounds for
   the missing receive watchdog and limited transmit descriptor support.
   The phone helper is confined to an unshared network namespace.
   Bluetooth uses Linux LE L2CAP and virtual HCI over a spare modeled
   UART. The lab connects that UART to two [Bumble](https://google.github.io/bumble/)
   controllers on an in-memory link. See [phone setup](remote.md).

## What blocks a physical build

We still need reliable evidence for the reset and memory bring-up
sequence, clocks, pin routing, power sequencing, panel and backlight
limits, radio startup, audio path and the display coprocessors. Driver
registration proves neither electrical wiring nor safe operation.
A user-area backup cannot establish recovery from a failed early boot.

Use existing saved observations, public documentation and model-only
experiments. Keep any future hardware comparison to known non-mutating
reads that do not risk the working TV. Do not probe buses, execute this
guest on the set, test a recovery sequence or modify its boot path.
