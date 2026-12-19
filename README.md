# Lumo TV

**Light and Charm** guide our open-source firmware for the Vizio M60-D1.

| Language or use | Meaning |
| --- | --- |
| Esperanto | Light |
| Finnish | Charm, the ability to delight, persuade, or inspire admiration |
| Lumo TV | Light and Charm |

**Light** means you can see the focus from the couch, reach a favorite
input in a few presses and get straight to the picture. **Charm** means
warm artwork, helpful words and a small response to each press. A screen
at rest should stay still.

## Start with your phone

[Lumo Remote](https://github.com/Dragonswithin/lumo-remote) is the first
setup path. You should be able to connect from the opening screen without
an infrared remote, a cloud account or a trip through a settings menu.
We are developing the local pairing flow on an isolated virtual network.
Physical buttons and infrared are additional controls.

## Development status

The first target is the SX7A profile 488. We reuse U-Boot, a small Linux
kernel and upstream drivers where they fit. Rust handles the interface,
device controls and phone service. The goal is an entirely open system
with no vendor firmware or proprietary drivers in the build.

**Experimental. Do not install on a TV.** The
[Lumo TV Emulator](https://github.com/Dragonswithin/lumo-tv-emulator)
is for first-pass development and quick checks only. A virtual boot cannot
establish how the physical board powers up, configures memory, drives its
panel or recovers from failure. There is no supported hardware installation
path. Read the [testing rules](AGENTS.md) before contributing.

Original work is licensed under [GPL-2.0-or-later](LICENSE).
[Licensing and attribution](NOTICE.md) covers upstream components.
