# Stock user-space application survey

For the running Lumo system see [who does each job](responsibilities.md).
This survey is the earlier reference. A program named here need not be
installed or running on Lumo.

Use this inventory to identify the functions each Lumo app must
preserve. The goal is to replace every program here that our own code can
replace. [What may change and when](../board.md) sets the limits and the
[roadmap](../roadmap.md#finish-line) the order. The [input and app
manager](../changes/manager.md) is the first comparison.

This is a survey of the user-space programs that run on the M60-D1
(firmware 11.0.120.1-1 SX7A, product name `dragonfly`). It exists so
that [the service review](../apps.md), the [board notes](../board.md)
and the [remote work](../remote.md) can name what each process actually
does before any change is proposed to it.

Every claim here comes from one of three sources, kept apart on purpose:

- **Static analysis** of the pulled ELF32 ARM binaries (strings and
  Ghidra-decompiled C). Vendor binaries stay in the private research
  checkout; only redacted descriptions are published here.
- **Live read-only observation** of the running TV on 2026-12-20
  (process list, `/proc` command lines, listening sockets, HTTP GETs
  against the TV's own loopback services).
- **Saved measurements**, already recorded in
  [apps.md](../apps.md).

Nothing in this survey authorizes a change on the physical TV. Emulator
or decompiler results never do that on their own
([one change at a time](../changes/README.md) still applies).

## The program inventory

The TV runs these Vizio-built programs. The pages below describe each
one. `mmapp` appears in the key router but was not running at sample
time.

| Program | Role | Page |
| --- | --- | --- |
| `sysapp` | Native Settings interface and control hub | [sysapp.md](sysapp.md) |
| `amapp` | App lifecycle manager and key router | [amapp.md](amapp.md) |
| `manage` | SmartCast manager: Django REST control plane | [manage.md](manage.md) |
| `lighttpd` | Fronts `manage` on 7345/7346 | [manage.md](manage.md) |
| `install_manager` | Downloads, decrypts and installs app images | [install-manager.md](install-manager.md) |
| `storaged` | Application storage sessions | [storaged.md](storaged.md) |
| `plfApp` | Platform control provider (panel, audio, tuner) | [plf-app.md](plf-app.md) |
| `RS232Server` | MCU bridge, virtual keys, BT remote pairing | [rs232-server.md](rs232-server.md) |
| `viziosdkd` | Message broker for the Vizio SDK daemons | [viziosdkd.md](viziosdkd.md) |
| `viziomDNSApp` | mDNS/"Eureka" device discovery | [mdns-app.md](mdns-app.md) |
| `sigma_sntpd` | SNTP time client | [sntpd.md](sntpd.md) |
| `amazonHawaiiServer` | Amazon video player bridge | [amazon-server.md](amazon-server.md) |
| `cast_control_app` | Cast receiver state machine | [cast-control.md](cast-control.md) |
| Cirrent agent suite | Third-party Wi-Fi provisioning | [cirrent.md](cirrent.md) |
| conjure / cobalt | Chromium-based app browsers | [browser-stacks.md](browser-stacks.md) |
| viziondk libs | Shared Vizio IPC middleware | [viziondk-ipc.md](viziondk-ipc.md) |
| bluetooth.remote image | BT voice-remote stack (BlueZ 5.48 + Vizio API); inactive on this TV | [bluetooth-remote.md](bluetooth-remote.md) |
| `/system/chrome` | Google Cast receiver (build 243780), self-updating via Omaha | [cast-receiver.md](cast-receiver.md) |

Supporting programs pulled for reference: `dhcpcd`, `wpa_supplicant`,
`mdnsd`, `iperf`, `lighttpd`. These are standard open-source builds;
they are described in [browser-stacks.md](browser-stacks.md) and the
[board notes](../board.md) where relevant.

## Provenance and version pins

Each pulled program was pinned against its upstream where one exists
(strings, ELF `.comment`/`.auxbase-strip` sections, version headers):

- **conjure** = Chromium 72.0.3626.121 exact, plus a small private
  Vizio patch layer — see [browser-stacks.md](browser-stacks.md).
- **cobalt** = Cobalt 9 by its own name, with a private Sigma Starboard port.
- **lighttpd** = 1.4.35-devel (Vizio build); its embedded build paths
  expose Vizio's internal Hudson CI layout (`DCP_SYS/3rdParty/`
  vendored third-party tree).
- **wpa_supplicant** = v2.6-devel; **dhcpcd** = 5.2.10 (its copyright
  string is the upstream line plus a `v-silicon` suffix absent from the
  upstream 5.2.10 tarball — a vendor build marker); **iperf** = 2.0.5;
  **mdnsd** = Apple mDNSResponder
  (Engineering Build, Dec 2020) under a different name.
- **manage** = frozen Python 2.7 with **Django 1.7.x** (not Django 2:
  `MIDDLEWARE_CLASSES`, `django.core.urlresolvers` and en/1.7 doc links
  pin it; Django 2 does not run on Python 2.7). Not PyInstaller: it
  embeds plain CPython 2.7 marshal code objects, and the full SmartCast
  REST control plane (1113 modules, 252 Vizio, 42k recovered lines) has
  been decompiled. See [manage.md](manage.md).
- The Bluetooth remote image = BlueZ **5.48** + libtinyb 0.5.1 +
  Vizio's `libbtapi` pairing/battery/FW-update API; voice path ends in
  `manage`. Inactive on this sample (`.dummy` stub). See
  [bluetooth-remote.md](bluetooth-remote.md). The comparison left the
  existing radio state alone.
- The native programs include platform-specific code. Several
  toolchain identifiers refer to clang 9.0.0 and GCC 4.9.2_cos.

`data/Demo/apps` additionally retains old-generation app images
(a 2015 conjure image, a 2015 viziondk image) kept for store-demo
mode; the live install set is `data/apps`.

The full evidence matrix lives in the private `lumo-tv-vizio` dump.

## How apps start

Boot hands off through `/system/bin/scripts`:

- `apps_installer.sh` stages app images from
  `https://scfs.vizio.com/app/...` (catalog in
  `/data/apps/manifest.json`, MD5-checked). Each app image is a
  squashfs; the installer keeps `CURRENT`/`PREV`/`NEXT` symlinks under
  `/data/apps/<name>/` and loop-mounts them: `cobalt` →
  `/system/bin/cobalt`, `conjure` → `/system/bin/chromium`,
  `viziondk` → `/system/bin/viziondk`, `cirrent` → `/system/bin/cirrent`.
  Conjure and chromium never run together.
- `amapp -R -C -f /system/misc/ApplicationList.xml -g tvApp` is the
  lifecycle manager. The registry lists 14 top-level `Application`
  entries plus one nested `SubApplication` (`cast_shell` under
  `cast_control_app`) — 15 app names in all: `sysapp`, `mmapp`, `tvapp`,
  `plfApp` (disabled), `cast_control_app`, `cast_receiver`,
  `proximity_pair_service` (disabled), `conjure`, four YouTube variants,
  `am_util`, `hbomax` — and 101 `GHotKey` remote-key routes: 100 route to
  `sysapp`, one (KeyId `0x10005B`) to `mmapp`. Three `SwitchApp`
  entries are marked.
- `DefautGrabAllKeyApp` is `sysapp`: it holds the keyboard at boot.
  `DefaultConfirmTimeOut` is 20 s — the wait for an app to confirm power
  off.
- `amapp_search.sh <name> <path>` resolves and launches registered
  apps; `cast_receiver.sh` launches Google's `cast_cli` with the
  `VIZIOCastDisplay` prefix and the bundled Omaha application ID.
- `StartS3LoggingClient.sh` was changed on the reference TV (a third one beyond
  the two in [apps.md](../apps.md)): it ends with
  `exec /bin/stop S3LoggingClient`, so the logging client never starts.

`/tmp/sysapp`, `/tmp/tvapp` and `/tmp/mmapp` are symlinks to
`/system/bin` binaries.

## How to read the results

The paired phone talks to the SmartCast manager. The native menu
and app manager then handle different parts of a key action. A
successful request and a visible result are separate checks. The
[Exit example](../remote.md#exit-on-the-m60-d1) illustrates the difference.

For storage, count the supervisor separately from its daemon and
attribute short-lived workers to their actual parent. Compare the
same input and software state. See the [before and after readings](../changes/storage.md#physical-process-comparison)
and the [reproduction guide](../reproduce.md).

## Caveats

- Stock binaries carry fake 2008-08-01 timestamps; the `manage` and
  `storaged` builds on this TV already include the December 2026
  service changes, so the decompiled versions reflect those edits, not
  pure Vizio output.
- Ghidra materialized no string literals for `manage`,
  `viziomDNSApp`, `sigma_sntpd`, `RS232Server`, `viziosdkd` and the
  small cirrent binaries; their string evidence comes from raw `strings`
  on the ELF files. Structure came from the decompiler.
- Private dumps (raw binaries, full decompiler output) belong in the
  `lumo-tv-vizio` checkout, not here.
