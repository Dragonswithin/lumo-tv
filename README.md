# Lumo TV

**Lumo TV is an open-source TV system written in Rust for the M60-D1.**
Its [base](base/README.md) provides the picture, sound, menus, inputs
and remote control. The reference TV runs [Lumo as its only system](docs/alone.md).
The [locked startup components](docs/board.md#never-change), drivers and
chip firmware stay in place.

**In development.** The reference TV runs the base with optional
[Lumo Hub](hub/README.md), [Lumo Player](docs/lumo-player.md) and
[Lumo Web Engine](web/README.md).
No public installer is available yet. Other models and versions are
unverified.

[Lumo as the only system](docs/alone.md) · [Hub tests](docs/changes/hub.md) ·
[Roadmap](docs/roadmap.md) · [Lumo Remote for Android](https://lumotv.org/remote/)

![Lumo Hub showing Lumo Player, Scoreboard, App Store, Inputs and the Settings button.](docs/lumo-hub.png)

Choose **Lumo Hub** in Inputs. The [first page](hub/README.md#the-first-screen)
opens [Lumo Player](docs/lumo-player.md), installed apps, App Store and
Inputs. Left and Right select a card. Press OK to open it or Down for
Settings. **Settings → Favorites** changes the card order. The picture
above comes from the [TV renderer](hub/examples/review.rs) with a sample
Scoreboard installation.

Closing an app returns to its card. To switch to HDMI, select an input.
Home in Lumo Remote can keep its own destination.

## Installation

**Your TV must already have root access.** Lumo TV will not provide
rooting instructions, tools or support.

A [clean installation](docs/alone.md) has one Lumo release after setup
and no second system or backup on the TV. USB restore mode can replace
the Lumo release while its starter still works. It cannot repair the starter
or the hardware.

The [earlier trial arrangement](base/README.md#beside-the-original)
kept the previous system during testing. Its switch back applies only
to TVs that still have that system.

## What works in the emulator

| Change | Why | Result |
| --- | --- | --- |
| [The base](base/README.md) | Run the TV independently on its existing hardware. | With an empty system partition, Lumo provides picture, sound, inputs, a menu, standby, network and phone control. |
| [Lumo Hub](docs/changes/hub.md) | Make apps, devices and local tools accessible even when Home on the phone opens another input. | The optional source installs and runs local apps. Exit goes to the first page. Home Assistant Core discovered and selected Hub in the lab. |
| [Web Engine](docs/changes/web.md) | Open installed web apps from their cards. | The ARM guest browsed an isolated Jellyfin library. With its browser origin allowed by a test proxy, Immich Lite opened a photo full-screen. Video and audio are disabled. |

## Earlier compatibility tests

These trials established what the remote and connected devices expect.
The programs used in the trials are separate from the installed base.

| Change | Why | Result |
| --- | --- | --- |
| [Earlier Lumo Home](docs/changes/home.md) | Reach every screen with the phone alone. | Eight existing buttons cover all five HDMI tiles, Signal info and Remote guide. Back restores focus and Exit returns to the input. |
| [Input manager](docs/changes/home.md#direct-hdmi-switching) | Confirm the selected source even when there is no video. | Lumo switched the guest from HDMI-1 to HDMI-5 and back through the TV platform. The banner and fresh input list agreed both ways. |
| [App switching](docs/changes/home.md#switching-between-local-apps) | Keep the remote from showing the previous app as active. | Remote guide switched to Signal info without a second source command. Each page needed its own display confirmation. Back cleared the active app. |
| [Signal info](docs/changes/home.md#disconnect-and-reconnect-on-hdmi-1) | Avoid displaying the last video mode after a cable disconnects. | With the page open, unplugging the virtual HDMI-1 source cleared its timing. Reconnecting restored 1080p120 SDR and the test picture. |
| [API manager](docs/changes/home.md#stock-firmware-guest) | Replace a complete application while retaining the existing controls. | With the original manager absent, the replacement handled navigation and health checks. Settings worked after Home closed. |
| [Settings, keys and apps from the phone](docs/phone-api.md) | A phone does much more than navigate. | All 271 settings read the same as with the original manager, and changing 133 of them had the same result. Keys, power and streaming apps answer the same way too. Each deliberate difference is listed. |
| [One manager](home/service/README.md) | The TV has one program for phones, pairing and the Home key. Several lab programs could not take its place. | One small program did all of it in the guest without the original. A phone that was paired before Lumo stayed paired, and a new one paired with the PIN on the screen. |
| [Lumo Remote](docs/remote.md#lumo-home-control-contract) | Keep the existing handset API. | Both tested Android releases passed the request and response checks. |
| [Volume and mute](docs/changes/home.md#volume-in-the-stock-guest) | These keys got stuck in the TV's browser as soon as the original manager was absent. | Lumo's manager gets the keys back. All 13 controls match the original manager in the guest, from the infrared remote and from the phone. |
| [Audio meter](docs/changes/home.md#reading-the-audio-meter) | Keep mute and speaker mode distinct. | Both Android clients read a muted level of 80 with speakers set to Auto on a synthetic TV. |
| [First setup](docs/bluetooth.md#first-pairing) | Pair the first phone without an infrared handset. | The virtual rear Volume buttons moved between Wi-Fi and Bluetooth. Input selected the displayed option. A change of connection cleared the pending code. |
| [Bluetooth](docs/bluetooth.md) | Keep primary control on the phone and let apps use accessories. | A virtual phone paired and reconnected alongside a keyboard, mouse and Xbox-style gamepad. Physical radio support remains unverified. |
| [Rollback](docs/install.md#usb-delivery-in-the-running-guest) | Undo an app change even if Home cannot start or freezes. | The running guest read a signed manager from virtual USB, ran Home and restored the original manager in one boot. All twelve separate Home package restorations passed across FAT32 and isolated SSH. |

## Earlier improvements on one M60-D1

These measurements predate the clean installation.

| Change | Why | Measured result |
| --- | --- | --- |
| [Settings](docs/changes/settings.md) | Remove the wait for five slide positions. | Settings appeared at full width on all three recorded openings. Exit and Back restored HDMI-5. |
| [Storage](docs/changes/storage.md) | Avoid starting a sleep process every five seconds. | Four new sleep processes fell to zero over matched 15-second samples. Storage stayed running. |

## Development and evidence

Start with [Hub tests](hub/README.md#development-checks) on the base or
[Home tests](home/README.md) for the earlier app and phone checks.
The [reproduction guide](docs/reproduce.md) covers the earlier changes
and the [change records](docs/changes/README.md) explain each result.
The [limits](docs/board.md), [service inventory](docs/apps.md)
and [handoff](docs/handoff.md) track dependencies, evidence and open work.

The [emulator](https://github.com/Dragonswithin/lumo-tv-emulator) is a
development tool. The project distributes no vendor firmware, private
dumps or recovery media. Earlier model-specific experiments are
independent of the planned installer.

Lumo TV is an independent project. Original code, documentation and
artwork use [GPL-2.0-or-later](LICENSE). See [attribution](NOTICE.md).
