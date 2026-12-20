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
