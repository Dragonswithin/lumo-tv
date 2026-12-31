# Early trials

What the project tried in December 2026, mostly before Lumo became the only
system on the reference TV. These tables were on the front page. They stay because they show what phones and connected devices
expect. The [README](../README.md) says what works today and the
[handoff](handoff.md) which version is on the TV.

"Guest" means an emulated TV on a computer. A result there says nothing
about the real panel, sound or radios.

## First results of the base, Hub and Web Engine

| Change | Why | Result |
| --- | --- | --- |
| [The base](../base/README.md) | Run the TV independently on its existing hardware. | With an empty system partition, Lumo provides picture, sound, inputs, a menu, standby, network and phone control. |
| [Lumo Hub](changes/hub.md) | Make apps, devices and local tools accessible even when Home on the phone opens another input. | The optional source installs and runs local apps. Exit goes to the first page. Home Assistant Core discovered and selected Hub in the lab. |
| [Web Engine](changes/web.md) | Open installed web apps from their cards. | The ARM guest browsed an isolated Jellyfin library. With its browser origin allowed by a test proxy, Immich Lite opened a photo full-screen. Video and audio are disabled. |

## Earlier compatibility tests

These trials established what the remote and connected devices expect.
The programs used in the trials are separate from the installed base.

| Change | Why | Result |
| --- | --- | --- |
| [Earlier Lumo Home](changes/home.md) | Reach every screen with the phone alone. | Eight existing buttons cover all five HDMI tiles, Signal info and Remote guide. Back restores focus and Exit returns to the input. |
| [Input manager](changes/home.md#direct-hdmi-switching) | Confirm the selected source even when there is no video. | Lumo switched the guest from HDMI-1 to HDMI-5 and back through the TV platform. The banner and fresh input list agreed both ways. |
| [App switching](changes/home.md#switching-between-local-apps) | Keep the remote from showing the previous app as active. | Remote guide switched to Signal info without a second source command. Each page needed its own display confirmation. Back cleared the active app. |
| [Signal info](changes/home.md#disconnect-and-reconnect-on-hdmi-1) | Avoid displaying the last video mode after a cable disconnects. | With the page open, unplugging the virtual HDMI-1 source cleared its timing. Reconnecting restored 1080p120 SDR and the test picture. |
| [API manager](changes/home.md#stock-firmware-guest) | Replace a complete application while retaining the existing controls. | With the original manager absent, the replacement handled navigation and health checks. Settings worked after Home closed. |
| [Settings, keys and apps from the phone](phone-api.md) | A phone does much more than navigate. | All 271 settings read the same as with the original manager, and changing 133 of them had the same result. Keys, power and streaming apps answer the same way too. Each deliberate difference is listed. |
| [One manager](../home/service/README.md) | The TV has one program for phones, pairing and the Home key. Several lab programs could not take its place. | One small program did all of it in the guest without the original. A phone that was paired before Lumo stayed paired, and a new one paired with the PIN on the screen. |
| [Lumo Remote](remote.md#lumo-home-control-contract) | Keep the existing handset API. | Both tested Android releases passed the request and response checks. |
| [Volume and mute](changes/home.md#volume-in-the-stock-guest) | These keys got stuck in the TV's browser as soon as the original manager was absent. | Lumo's manager gets the keys back. All 13 controls match the original manager in the guest, from the infrared remote and from the phone. |
| [Audio meter](changes/home.md#reading-the-audio-meter) | Keep mute and speaker mode distinct. | Both Android clients read a muted level of 80 with speakers set to Auto on a synthetic TV. |
| [First setup](bluetooth.md#first-pairing) | Pair the first phone without an infrared handset. | The virtual rear Volume buttons moved between Wi-Fi and Bluetooth. Input selected the displayed option. A change of connection cleared the pending code. |
| [Bluetooth](bluetooth.md) | Keep primary control on the phone and let apps use accessories. | A virtual phone paired and reconnected alongside a keyboard, mouse and Xbox-style gamepad. Physical radio support remains unverified. |
| [Rollback](install.md#usb-delivery-in-the-running-guest) | Undo an app change even if Home cannot start or freezes. | The running guest read a signed manager from virtual USB, ran Home and restored the original manager in one boot. All twelve separate Home package restorations passed across FAT32 and isolated SSH. |

## Earlier improvements on one M60-D1

These measurements predate the clean installation.

| Change | Why | Measured result |
| --- | --- | --- |
| [Settings](changes/settings.md) | Remove the wait for five slide positions. | Settings appeared at full width on all three recorded openings. Exit and Back restored HDMI-5. |
| [Storage](changes/storage.md) | Avoid starting a sleep process every five seconds. | Four new sleep processes fell to zero over matched 15-second samples. Storage stayed running. |
