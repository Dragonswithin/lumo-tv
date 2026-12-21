# Bluetooth remote stack (bluetooth.remote image)

This inventory covers one packaged voice remote. For the installed
Broadcom driver, system UI, startup settings and Lumo input tests, see
[Bluetooth on Lumo TV](../bluetooth.md).

The `bluetooth.remote.sx7` image (VERSION `4.0.401.0`, built
2020-12-18) is a self-contained Vizio Bluetooth voice-remote stack: an
open-source BlueZ toolchain, a thin Vizio C++ API over it, a small REST
web service, and developer test tools. Unlike the viziondk image (which
ships dual-toolchain builds), every binary in this image carries the same
toolchain stamp — GCC 4.9.2_cos (Chromium OS cross toolchain, gold 1.12),
32-bit ARM hard-float.

This package was inactive in the ordinary-use observation. The directory
`/system/bin/bluetooth` held a six-byte placeholder. Other system paths
contain drivers, service programs and diagnostic tools. The package's own
scripts target multiple TV generations. The SX7 branch selects a Realtek
module whose USB aliases do not match the observed Broadcom device.

## Open-source components

| Component | Version pin |
| --- | --- |
| BlueZ | 5.48 (`bluetoothctl`, `bluetoothd`, `obexd`, `btmon`, `l2ping`, `l2test`, `rctest`, `bccmd`, `hex2hcd`, `libbluetooth.so.3.18.16`) |
| libtinyb | 0.5.1 (the BlueZ D-Bus C++ wrapper) |
| GLib | 2.62 (glib/gobject/gio/gmodule/gthread) |
| dbus | 1.12-era (`libdbus-1.so.3.19.11`, `dbus-daemon`) |
| ncurses / readline / expat / udev / kmod | standard distro-era builds |

The image's own `changelog.txt` records Vizio's release history from
MTK-2.0.8 up to 4.0.401.0 (it mentions a `vizio-log` component, the
removal of SoundHound voice processing, and an `LE_Event_Mask` added for
platform 5695). A leftover `start_soundhound.sh` remains from the removed
feature.

## The Vizio layer

- **`libbtapi.so`** — a C++ `btapi::BTHost` API over tinyb/BlueZ D-Bus:
  adapter status, device list, start/stop pairing, remove device,
  factory reset, connection and battery events, and remote firmware
  update (check version, start, progress callbacks). A complete public
  header (`btapi.h`, 131 lines) ships inside the image, so the API
  contract is fully documented by its owner.
- **Configuration** (`etc/btapi.conf`): auto-pair any device whose name
  contains `KIE` or `XRT260`; report a low-battery notification below 50%.
  `etc/bluetooth/main.conf` advertises the TV as "VIZIO TV", Bluetooth
  class `0x20043C`, discoverable for 300 s, never pairable-timeout.
- **`hidraw_test_msbc`** — the voice daemon. It reads the KIE remote's
  HID raw reports, splits microphone frames from key presses, and writes
  the decoded voice to `/tmp/btvoicefifo`. In the pulled images the only
  consumer of that FIFO is the `manage` control plane (its FIFO-reader
  thread), plus the `rawaudio` dev tool. So the KIE voice pipeline
  terminates in [manage](manage.md), not in this image.
- **Key maps**: `etc/bluetooth/btkeyremap.txt` (mostly-commented RCU
  scancode table documenting app-key codes: VUDU, NETFLIX, PRIME, XUMO,
  HULU, REDBOX, MIC, WatchFree, Setup) and `voice/rcu_kie.keymap` (the
  KIE HID → key map, templated into `/tmp/voice` at start).
- **Dev tools**: `btapi_test` (CLI exercise of BTHost), `blockInput`
  (grabs `/dev/input/event0` exclusively to block local input),
  `evtest_tmp` (patched evtest), `bluemoon` (ncurses BLE explorer).

## REST web service (port 7999)

`rest/lighttpd.conf` runs lighttpd on port 7999 (bind line commented
out, so all interfaces) with mod_fastcgi: requests to `/btrestapi.fcgi`
are proxied to a FastCGI app on `127.0.0.1:8111`. The shipped Postman
collection documents the endpoints:

| Endpoint | Purpose |
| --- | --- |
| `GET /btapi/pairing?optype=getDeviceList` | list paired/discoverable devices |
| `PUT /btapi/pairing` (`optype=startPairing`) | begin pairing |
| `PUT /btapi/pairing` (`optype=stopPairing`) | cancel pairing |
| `PUT /btapi/pairing` (`optype=removeDevice`) | unpair a device |

Two web UIs ship alongside (`rest/btpair` pairing table, `rest/btvoice`
voice-transcript page); both connect to a WebSocket server on port 8081.

**December 21 inventory update.** The configuration names
`btrestapi.fcgi` and `websocket-chat-server`. The saved follow-up
survey did not find either executable across the mounted filesystems
on this set. A configuration entry alone does not establish a usable
service. This says nothing about the radio's ability to support other
profiles with different software.

## Relevance to Lumo

The package describes a voice remote with a microphone and a local
audio path. No running instance of that path was established on the
M60-D1. Keep Lumo phone pairing separate. The TV advertises the Lumo
service to the simulated phone. Keyboard, mouse and gamepad input stays
inside a focused app. See the [Bluetooth labs](../../home/README.md#bluetooth-labs).
