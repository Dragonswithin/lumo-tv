# Lumo TV

**Lumo TV is a free, open-source system for one television, the VIZIO M60-D1.**
It takes the place of the programs that the TV came with: the menu, the
inputs, picture and sound settings, the remote control and the apps. It is
written in Rust, runs on the TV alone and needs no account.

The part that starts the TV is [locked and stays as it is](docs/board.md#never-change),
with its Linux kernel, the drivers and the firmware of the chips. Everything
after that is Lumo.

> **In development.** Lumo is the only system on one TV, the reference TV of
> this project. There is no installer and no download yet. The TV must
> [already have root access](#installation). Other models are untested.

![Lumo Hub with cards for Lumo Player, Scoreboard, App Store and Inputs, and a Settings button](site/lumo-hub.png)

[Website](https://lumotv.org/) · [Lumo Remote for Android](https://lumotv.org/remote/) ·
[What is on the TV now](docs/handoff.md) · [Roadmap](docs/roadmap.md) · [Open issues](docs/issues.md)

## What it does today

"On the TV" means seen or measured on the reference TV. "Simulated" means that
it has only run in an emulated TV or in a lab on a computer. That says little
about the real screen, sound and radios.

| Part | What it does | State |
| --- | --- | --- |
| [Base](base/README.md) | Picture, sound, the HDMI inputs, the menu, standby, network, the small remote and the buttons on the TV. The only part that is required. | On the TV. HDMI-1 and HDMI-5 were right in 4K, and HDMI-5 runs at 1080p 120 Hz with low latency. The other three inputs can be selected but had nothing connected. |
| [Lumo Hub](hub/README.md) | The first screen: apps, inputs and settings as cards, with a small App Store that works offline. | On the TV |
| [Lumo Player](docs/lumo-player.md) | Films, shows, music, audiobooks and photos from your own servers or a USB drive. | See [below](#lumo-player) |
| [Chromecast](docs/alone.md#chromecast) | Google's own receiver as one more input. It isn't part of Lumo, so the owner brings it. | On the TV. The owner has seen films up to 4K at 60 with HDR10 and YouTube up to 1440p at 60. [Some films still show faults.](docs/issues.md#confirmed-failures-and-repairs) |
| [Phones](docs/phone-api.md) | [Lumo Remote](https://lumotv.org/remote/) for Android has the keys of a remote and a touchpad. It also works [without Wi-Fi](docs/roadmap.md#bluetooth), over Bluetooth. | On the TV, over Wi-Fi and over Bluetooth |
| [Home Assistant](docs/roadmap.md#home-assistant) | Its built-in VIZIO integration finds and controls the TV. | Simulated |
| [Bluetooth accessories](docs/bluetooth.md) | Keyboards, mice and controllers. | A test mouse worked on the TV. Keyboards and controllers: simulated |
| [Web Engine](web/README.md) | Opens installed web apps in a browser without tabs, based on WPE WebKit. | On the TV, without video and sound |
| [Lumo Desktop](docs/desktop.md) | A small computer desktop for a keyboard and a mouse. | Simulated |

Everything except the base is an extra that you can turn off or remove.

### Lumo Player

![The first page of a Jellyfin library: Continue Watching, Next Episodes and Recently Added above Films, Shows, Music and Books](site/player-home.png)

| | |
| --- | --- |
| ![A row of film posters, the first one selected](site/player-films.png) | ![A film with Resume, Play from Beginning, Sound, Subtitles and Mark as Watched](site/player-film.png) |
| ![A song with its cover, a bar at 1:24 of 3:41 and the next title](site/player-music.png) | ![Six photos in a folder of a USB drive](site/player-usb-photos.png) |

| Source | State |
| --- | --- |
| Jellyfin | On the TV: libraries, shows, albums and a film to its end. The listening test for music is still open. |
| Immich | On the TV: albums, photos on the whole screen and a short video. Player [still refuses many home videos](docs/changes/player-install.md#checking-thirty-home-videos). |
| Navidrome and other Subsonic servers | Simulated |
| USB drive | The TV recognized a drive and let it go again. Opening files from it: simulated |

### The menu

| | | |
| --- | --- | --- |
| ![System with Network, Phones, Keyboards & Controllers, Apps, Time & Language, Power and About This TV](site/menu-system.png) | ![Phones with Add a Phone, three paired devices and the switches for AI assistants and control without Wi-Fi](site/menu-phones.png) | ![Keyboards & Controllers with Bluetooth on, a keyboard, a mouse and a controller](site/menu-bluetooth.png) |

### Lumo Desktop, simulated so far

![A desktop with a file window, a text editor, icons and an open start menu](site/emulator/desktop.png)

Files, a text editor, a picture viewer and a terminal, drawn by the TV itself.
It opens from a card in Hub and pauses when you leave it. It has run in the
simulated TV only.

The pictures come from Lumo's own programs on a computer. The names, films,
songs, photos and devices in them are made up.

## New on December 29 and 30, 2026

- **HDMI-5** waits up to 60 seconds for a computer to start and answers it while
  the TV shows something else. It is on the TV, but
  [nobody has seen it help there yet](docs/handoff.md).
- **Films filmed upright** are turned by the graphics chip. On the TV, not yet
  looked at there.
- **The menu** has everything about phones on one page and fewer rows under System.
- **Updates** [confirm themselves](docs/alone.md#an-update-from-the-menu) after ten
  minutes of use. If the TV restarts before that, the version before comes back.
- **Large music libraries** [open by letter](docs/lumo-player.md#large-music-libraries).
  Tried with 12,001 albums on a computer.
- **The first pairing of a phone over Bluetooth**, with a code under **Add a
  Phone**, worked once on the TV with the owner's phone. It is **off in public
  builds**. In those a phone pairs over the network with a number.

## Still open

- **An installer** for other owners.
- **Netflix, Disney+ and other subscriptions.** No playback has been verified, and
  a public release waits for it.
- **Some videos.** The TV's decoder gives no picture for H.264 above 1088 rows,
  for example. The [issue list](docs/issues.md) has the details.
- **The menu during a film** isn't yet as smooth as it should be.
- **Bluetooth headphones and speakers.**
- **A security review.** It comes at the end. The kernel is Linux 3.10 from 2013
  and belongs to the locked part.

## Installation

**Your TV must already have root access.** Lumo TV provides no rooting
instructions, tools, links or support, and no recovery of a broken TV.

There is nothing to install yet. [Lumo as the only system](docs/alone.md)
describes how it runs on the reference TV and [the plan for others](docs/install.md)
what an installation will ask for. A USB drive can bring back a Lumo release
as long as the TV's starter still works. It can't repair the starter or the hardware.

## For developers

- [What may change](docs/board.md) and the [change records](docs/changes/README.md),
  with the evidence for each result
- [Building and testing the base](base/README.md) and [Hub](hub/README.md#development-checks)
- [Emulator](https://github.com/Dragonswithin/lumo-tv-emulator), a development tool.
  Lumo itself is only for the TV.
- [Early trials](docs/early-trials.md) beside the original system, and
  [how to repeat them](docs/reproduce.md)

The project distributes no vendor firmware, private dumps or recovery media.

Lumo TV is an independent project. VIZIO doesn't make, endorse or support it.
Original code, documentation and artwork use [GPL-2.0-or-later](LICENSE).
See [attribution](NOTICE.md).
