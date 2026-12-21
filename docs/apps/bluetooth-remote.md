# Bluetooth remote stack (bluetooth.remote image)

The `bluetooth.remote.sx7` image (VERSION `4.0.401.0`, built
2020-12-18) is a self-contained Vizio Bluetooth voice-remote stack: an
open-source BlueZ toolchain, a thin Vizio C++ API over it, a small REST
web service, and developer test tools. Unlike the viziondk image (which
ships dual-toolchain builds), every binary in this image carries the same
toolchain stamp — GCC 4.9.2_cos (Chromium OS cross toolchain, gold 1.12),
32-bit ARM hard-float.

On the reference M60-D1 the stack is **inactive**: `/system/bin/bluetooth`
contains only a 6-byte `.dummy` stub, no Bluetooth daemon runs, and
`/data/bluetooth_data` does not exist. The stack's own scripts target
several TV generations (MTK482/492/5581, 2020, 5691, 5695, SX7), so on
this set it was stubbed out rather than absent from firmware.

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

**Notable gap**: neither `btrestapi.fcgi` nor
`websocket-chat-server` exists in the pulled image, although the configs
and scripts reference them (`start_alsa.sh` launches
`$BTDIR/bin/websocket-chat-server 0.0.0.0 8081`). They must come from
another component at runtime or were stripped from this pull; this is
unresolved. The lighttpd document root is the Chromium OS-style path
`/3rd_rw/bluetooth/rest`, confirming the stack was cut from a
ChromeOS-derived build root.

## Relevance to Lumo

This is the stock path a Bluetooth voice remote (KIE/XRT260 class) would
use: TV advertises as "VIZIO TV", the remote pairs, its mic audio flows
`hidraw_test_msbc` → FIFO → `manage`. Per the project rules, phone
pairing stays exclusive to Lumo's virtual setup and the stock radio is
left alone; this survey adds no change. It documents what the stock stack
would do if it were ever activated, which matters when comparing the
Lumo virtual-phone flow against stock behavior.