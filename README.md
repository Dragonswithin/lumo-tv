# Lumo TV

**Light and Charm** guide this open-source firmware for the VIZIO M60-D1.
Start with the three buttons on the TV and a phone. There is no cloud
account, infrared handset or trip through a settings menu.

![Lumo TV showing Wi-Fi and Bluetooth, the rear controls and the virtual phone](docs/setup.png)

**Virtual board only. Do not install on a physical TV.** An emulator can
help with first-pass development and quick checks. It cannot establish
physical compatibility or recovery. See the [project rules](AGENTS.md).

## Pair from the first screen

1. Press **Volume +** or **Volume −** on the rear of the TV to move
   between **Wi-Fi** and **Bluetooth**. Neither changes audio during
   setup. Press **Input** to select. Press it again to go back.
2. On the virtual phone, choose the same method and tap **Add a TV**.
3. Enter the four digits on the TV and tap **Pair**. Use the arrows
   and OK to choose an input. Menu opens About Lumo.

Lost the phone? Hold Input for about two seconds to reopen setup.
Hold it again to keep the existing pairing. A replacement takes over
only after a successful PIN exchange.

Bluetooth phone pairing is **exclusive to Lumo TV**. The TV advertises
a dedicated Bluetooth LE service and the phone connects without a
Wi-Fi network. The Wi-Fi option uses the local network API. The lab
models that network with an isolated wired interface. Both use TLS.
The [connection contract](docs/remote.md) is shared with the separate
[Lumo Remote](https://github.com/Dragonswithin/lumo-remote) project.
The virtual phone is the tested client. No physical phone or TV connects
to this private lab.

## Try the open build

Follow the [build guide](docs/build.md) for the host requirements and
[Lumo TV Emulator](https://github.com/Dragonswithin/lumo-tv-emulator)
engines. From this directory, run the following commands.

~~~sh
make fetch
make build
make run
~~~

The ARMv7 guest boots through U-Boot SPL, U-Boot and Linux on four
modeled Cortex-A9 cores. A static Rust init draws the interface, handles
the controls and serves the phone. The small C52 program reads the
virtual rear buttons and infrared receiver. The build needs no stock
image, proprietary driver or TV dump.

This is early work. Input and volume selection are state changes.
Video playback, sound output, persistent pairing and the physical
board's radio, panel and cold-start sequence remain unverified or
unfinished. The [board notes](docs/board.md) distinguish saved
observations from software models.

## Why Lumo

| Language or use | Meaning |
| --- | --- |
| Esperanto | Light |
| Finnish | Charm, the ability to delight, persuade, or inspire admiration |
| Lumo TV | Light and Charm |

**Light** means a clear focus from across the room and a short path to
the picture. **Charm** means warm artwork, friendly instructions and a
small response to each press. A screen at rest should stay still.

Original code, documentation and artwork use
[GPL-2.0-or-later](LICENSE). See [licensing and attribution](NOTICE.md)
for upstream components.
