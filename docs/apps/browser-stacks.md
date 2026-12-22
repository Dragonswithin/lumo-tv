# Browser stacks and standard components

The TV's web/app rendering runs on two Chromium-derived stacks, plus a
set of standard open-source daemons. Both stacks were version-pinned and
diffed against their upstream sources (see the private research note in
lumo-tv-vizio); what follows is the redacted summary.

## conjure — the Chromium app browser

- Installed as an encrypted app image from
  `https://scfs.vizio.com/app/0/1/11.0.120.1-1/conjure.SX7A-4.6.419.12.img.enc`
  (MD5-checked by [install_manager](install-manager.md)), loop-mounted
  at `/system/bin/chromium` (loop1).
- It is a full Chromium distribution: `chrome-sandbox`,
  `chromecast_locales/*.pak`, `assets/cast_shell.pak`. Its `ReleaseApp.sh`
  copies `cast_shell` → `chromium` and symlinks `chromium` → `semaphore`
  — the browser binary is a Chromium **cast_shell** build.
- **Version-pinned to Chromium 72.0.3626.121** (exact upstream tag; the
  launcher sets `sigma.browser.version` to the same value, and the user
  agent reads `VIZIO SmartCast(Conjure/SX7A-4.6.419.12 FW/11.0.120.1-1
  Model/M60-D1)`).
- **Vizio's source patch surface is exactly 19 files.** Diffing every
  `src/` build path embedded in the binary (2,920 unique) against upstream
  chromium-72 leaves 19 genuinely private files: 18 under
  `chromecast/internal/` (application manager, multitab manager, cast-key
  client/server/socket, platform client, video mode/resolution policy) and
  one `content/browser/vizio_connection/vizio_connection_service.cc`.
  Upstream chromium-72 has 1,115 files under `chromecast/` but none under
  `chromecast/internal/` — that tree is Vizio's private shell layer on top
  of the open cast shell. Everything else differing from upstream is DEPS
  vendoring/layout (webrtc, skia, boringssl, v8, …), not Vizio code.
- Vizio-only browser surface: a `VizioConnectionService` mojom interface
  exposed to web content as `navigator.vizioConnection` with an
  `onviziodata` event (`VizioDataEvent`). The stock SystemUI app consumes
  it (see below). The binary also embeds the filenames
  `tvclient.vizio.com.crt`/`.key` next to a "Dummy cert" string — the
  client-cert pair the launcher points at via `CLIENT_CERT_PATH`.
- `app_types_config.json` points the shell at
  `http://127.0.0.1:12345/scfs/system-ui-app/index.html` — the
  **system UI app is served from the local 12345 lighttpd** (see below).
- `conjure.sh` is one launcher for three Vizio platform generations
  (SX7AB/55XX/569X, detected by mount-marker files). Notable flags:
  `--no-sandbox`, `--vsync-interval=59.94`, a 100 MB disk cache, and
  remote debugging on port 9555 **only** when
  `/data/conjure_enable_remote_debugging` exists (absent on this TV).
  `conjure_transition.sh` carries app credentials over from the previous
  browser generation by copying `Local Storage` from `/data/chrome` to
  `/data/chromium` once.
- Conjure and chromium (the registry's separate `chromium` entry,
  `UNINSTALL: true` in the manifest) never run together.

### conjure private layers

The 19 private files are not the whole Vizio surface. Four more layers sit
on top of the open cast shell:

- **Five private `libchromium_*_1.0.so` extension libs** ship beside the
  binary — separate Sigma hardware-abstraction builds (no Vizio build paths,
  symbol-rich C++): `avsettings` (`chromecast::AvSettingsSigma`: HDCP, audio,
  Dolby, HDR, screen geometry), `graphics` (`chromecast::CastEglPlatform`),
  `media` (`chromecast::media::*Sigma` decoder/pipeline classes plus
  PlayReady getters), `platform` (`chromecast::ChromiumPlatform`, an
  `AMClient_*` C ABI and a `PlatformNotifier`) and `sys_info`
  (`chromecast::SigmaSysInfo`: model, serial, board, GL strings). All five
  link Vizio's platform daemon libraries (`libDslSysClient`, `libtplf*Client`,
  `libam`, `libdirectfb`, `libarmorgate`, `librmchannel`, `libgbus`,
  `libllad`, `libfusiondale`, `libCodecUtil`, `libplayready2tee`,
  `liboemcrypto_libtee`) — the bridge from Chromium to the Sigma media SoC.
- **The `navigator.vizioConnection` JS contract.** Generated V8 module
  bindings (`gen/third_party/blink/renderer/bindings/modules/v8/
  v8_vizio_connection.cc`) expose `vizioConnection` as a KeepAlive-wrapped
  attribute on both `Navigator` and `WorkerNavigator`. The system UI's
  voice-input manager subscribes with
  `navigator.vizioConnection.onviziodata = handler` and treats the event's
  `data` as a JSON string whose `payload` carries `wcId` and
  `vizioAccountSessionId` — native voice/web-component launch events flow
  this way into the UI. The interface is browser-process-only (it is absent
  from the renderer's mojom manifest overlay), so content reaches the TV
  service exclusively through this one attribute.
- **Remote-key injection (`cast_key`)** uses anonymous
  `socketpair(AF_UNIX, SOCK_SEQPACKET/SOCK_STREAM)` pairs — no named socket
  path exists in the binary — with a `CastKeyServerThread` and a
  `keys_config.json` mapping remote buttons to DFB keycodes/keysymbols and
  UI keycodes.
- **Legacy platform bridges retained in the image:** `libplatform_media.so`
  keeps an Amazon-style resource-arbitration socket listener
  (`/tmp/chromium_amazon.socket`, ACQUIRED/RELEASED messages — Fire-TV
  lineage code); the FairPlay path is a trio — `libFPS.so` (Apple FairPlay
  client SDK: `FPSCreateMovieSession`, `FPSGenerateChallengeWithVersionList`,
  …), `libfps.so` (an ARM-Org TEE bridge that loads the `xtask_fps.aload`
  secure-world task) and `libfps_tee.so` (TEE-side playback gate).
- `assets/cast_shell.pak` is a version-5 DataPack variant (12-byte header,
  then 6-byte index entries `(u16 id, u32 offset)`); its 1152 ids verify
  against the pack's `.info` CSV. The pack holds stock cast_shell UI
  resources — the Vizio JS glue lives in the compiled bindings, not the pak.

### Remote keys

The app manager [amapp](amapp.md) gives volume, mute, Input, Info, the
microphone key and two more to the browser before any other program. An
invisible page of the stock software, the system UI, may react to them.
The browser hands back every key that this page has not asked for. Only
then does the [TV interface](sysapp.md) get it and change the volume.

Two files decide what the browser does. It reads each one again as soon
as it changes.

| File | Meaning | Written by the [original manager](manage.md) |
| --- | --- | --- |
| `/tmp/system_ui.dat` | Where the page is | At every start |
| `/data/tv/save/scpl.capabilities.json` | What this TV can do. `CONJURE_SYSTEM_UI` turns the page on or off. | At every start and after a change of its settings |

| Page | What happens to a volume key |
| --- | --- |
| On and running | The page may use it. Otherwise it goes back at once. |
| On but not running | The browser starts the page and keeps the key until the page is ready. |
| On, but the first file is missing | There is no page to start. The key never comes back. |
| Off, or the second file is missing | It goes back at once. |

The guest showed the second and third case and the page turned off. The
others were read in the program.

The page saved from this TV asks for keys only while it shows something,
and then for the arrows, OK, Back and the digits. An overlay that belongs
to an app may ask for more. Volume, mute, Input and Info normally come
back unused.

A program that replaces the original manager therefore has to supply the
page or turn it off. [Lumo turns it off](../../home/src/browser.rs) and
changes nothing else in that file, because sysapp reads other entries of
it. The [volume comparison](../changes/home.md#volume-in-the-stock-guest)
shows both cases.

**What is missing without the page.** Its messages over the picture: the
network is lost or back, a Bluetooth remote pairs, runs low or needs an
update, and the answers to voice requests. The overlays of a few apps
belong to it, too. sysapp draws the volume bar and the input list itself.

## cobalt — the second browser stack

- Its own app image, loop-mounted at `/system/bin/cobalt` (loop0).
  Contents: the `cobalt` binary, `cobalt.sh` launcher, `content/data`,
  `ReleaseApp.sh`.
- **Era-pinned to Google Cobalt 21.lts.5 (2021-08-18):** 85 of the 93
  `cobalt/` source paths embedded in the binary match the 21.lts.5 tree;
  the rest are stale 19-era names Vizio kept. Two consequences: TV cobalt
  runs **SpiderMonkey (mozjs)**, not V8 — its tree keeps the pre-19.lts.1
  `script/mozjs/` path that upstream later renamed — and its Starboard
  platform port is Vizio's private Sigma Designs fork, which was never
  published upstream.
- `cobalt.sh` sets `COBALT_SYSTEM_BRAND=VIZIO`, PlayReady paths
  (`/protected/netflix/playready/`, `/tmp/cobalt/playready/nvram/`),
  `COBALT_HOME_PATH=/data/cobalt`, then launches
  `/system/bin/cobalt/cobalt` per app name: `*kids` →
  `youtube.com/tv_kids`, `*tvlive` → `youtube.com/tv/upg`,
  `*tv` → `youtube.com/tv`, `*qual` → aQual test page with CSP
  disabled. It symlinks `/tmp/$APP_NAME` → the cobalt binary and reads
  per-app URLs from `/tmp/${APP_NAME}_url` and
  `/data/cobalt_ext_flag`.
- The four YouTube variants in the [amapp registry](index.md)
  (`youtubetv`, `youtubetv live`, `youtubekids`, `youtubequal`) map
  onto these cobalt.sh cases.

## Local assets and the browser supervisor

A local service provides the television's store demo and app assets.
The system also contains a versioned set of browser bundles. Record
which assets are present before comparing first use and repeat launch.
A package on disk and an active foreground application are different
observations.

The process manager supervises browser processes. The system also
includes separate networking, name resolution, address assignment,
discovery and time services. The native [Settings panel](sysapp.md)
can open while browsers stay resident. The panel change leaves those
processes alone.

Device configuration can contain service credentials and customer
data. Keep it out of shared logs, examples and screenshots.

## Helper binaries in the conjure image

- `fling` — "Fling tools for Chromium", the cast_shell launcher helper
  (`-b/--background`, `-c/--force-reload`, `-f/--no-focus`). amapp carries
  a loopback `http://127.0.0.1:8008/apps/Fling` string; no 8008 listener
  was observed.
- `dumpstate` — an Android-style dumpstate port: dumps `/proc` trees and
  keeps watchdog-reset dumps at `/data/watchdog/log/dumpstate.log`.
- `keys_config.json` — the stock DFB keycode ↔ UI keycode map; the
  reference for [lumo-remote](../../AGENTS.md) key parity.

## Bluetooth remote image

The pulled app images include `bluetooth.remote.sx7`, containing the
BlueZ-style toolchain (`bluetoothctl`, `bccmd`, `btattach`, `bluemoon`,
`blockInput`, `btapi_test`). No bluetooth processes were running at
sample time. This image is the stock BT remote plumbing — relevant to
[AGENTS.md](../../AGENTS.md)'s rule that Bluetooth phone pairing stays
exclusive to Lumo TV's virtual setup and the stock radio stays
untouched.

## Why it matters for Lumo

The app launcher, page runtime and player have different jobs. Record
which application opened, whether it reached a visible page and whether
playback started. The [playback guide](../playback.md) keeps those
observations separate. Both [December 20 changes](../reproduce.md)
leave the browsers and their content alone.
