# Lumo TV

**Open-source TV software written in Rust for the VIZIO M60-D1.** Lumo TV
replaces SmartCast and keeps the kernel, drivers, chip firmware and locked
bootloader already on the TV. [The base](base/README.md) is built from the ground
up and runs a TV without any of the original programs. **Lumo Home** and other apps
come on top, controlled with [Lumo Remote](https://github.com/Dragonswithin/lumo-remote).

**In development. No TV installer is available yet.** The reference set
runs SmartCast 11.0.120.1-1, group 215. Testing takes place in the
emulator. Compatibility with other models and versions is unverified.

[Installation plans](docs/install.md) · [Test results](docs/changes/home.md) ·
[Roadmap](docs/roadmap.md) · [Lumo Remote for Android](https://lumotv.org/remote/)

![Lumo Home on the emulated TV with HDMI-1 selected, five HDMI inputs, Signal info and Remote guide](site/lumo-home.png)

## How installation will work

**Your TV must already have root access.** Lumo TV will not provide
rooting instructions, tools or support.

[Installing Lumo](base/README.md#beside-the-original) deletes nothing. The TV's own
system stays beside it, and at each start one of the two runs.

1. **Try it.** One command on a computer that can log in on the TV as root brings Lumo
   and starts it once.
2. **Keep it or not.** A second command keeps Lumo. Without it the TV's own system starts
   the next time.
3. **Go back at any time,** from Lumo's menu or from the computer. If Lumo fails to start
   three times in a row, the TV's own system comes back by itself.
4. **Remove it.** Every file of the TV's system is then as it was before.

This works in the emulator and has not been tried on a TV. The bootloader stays locked and
the firmware in place. Lumo TV offers no device recovery. An older
[plan for single apps](docs/install.md) also covers delivery on a USB drive.

## What works in the emulator

| Change | Why | Result |
| --- | --- | --- |
| [The base](base/README.md) | A TV that is built around SmartCast keeps growing around it. | With an empty system partition, three programs of our own give the TV picture, sound, inputs, a menu, standby, network and phone control. |
| [Lumo Home](docs/changes/home.md) | Reach every screen with the phone alone. | Eight existing buttons cover all five HDMI tiles, Signal info and Remote guide. Back restores focus and Exit returns to the input. |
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

All rows after the first run beside the original programs. Nothing in this table is on
a TV yet. The [roadmap](docs/roadmap.md#finish-line) lists what is still open.

## Earlier improvements on one M60-D1

These changes are already installed independently of Lumo Home.

| Change | Why | Measured result |
| --- | --- | --- |
| [Settings](docs/changes/settings.md) | Remove the wait for five slide positions. | Settings appeared at full width on all three recorded openings. Exit and Back restored HDMI-5. |
| [Storage](docs/changes/storage.md) | Avoid starting a sleep process every five seconds. | Four new sleep processes fell to zero over matched 15-second samples. Storage stayed running. |

## Development and evidence

Start with [Home tests](home/README.md) for the app and phone checks.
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
