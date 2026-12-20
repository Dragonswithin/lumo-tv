# sysapp — native Settings interface and control hub

`sysapp` is the largest Vizio program on the M60-D1: 8,758 functions in
the Ghidra sweep. It draws the [native Settings menu](../apps.md), holds the keyboard at boot
(`DefautGrabAllKeyApp` in the [registry](index.md)), and mediates
between the remote, the browser stacks and the platform daemons.

## Shape

- DirectFB/Fusion UI: the process holds `/dev/shm/fusion.*` shared
  memory segments, `/dev/hidtv2dge` input devices and
  `/tmp/TRIEventQueue.<pid>` event queues. It renders with the bundled
  Roboto fonts (`/system/res/sysapp/FntRoboto*.ttf`).
- No TCP listener of its own; control arrives through the Fusion IPC
  brokered by `viziosdkd` and through the amapp key routes.
- Threads seen in the saved CPU samples: `APPBGThread` (the busy one —
  ~76% of sysapp's CPU in the December 19 sample) and `UIUpdateThread`.

## Function families (from the decompiled symbol names)

- `APP_CFG_*` — settings persistence: per-picture-mode PQ info
  (`RestoreDefaultPPQInfo`, EDR/HLG/HDR/SigmaHDR variants), home
  settings indexes, OOBE control/skip state, scan mode, ULI owner
  registration, store-demo indicator.
- `APP_CEC_*` — HDMI-CEC menu control: menu language, open/close state,
  source-based language selection.
- `APP_ACR_*` — audio control/retrieval settings.
- `APP_BT_StartPairing`, `APP_CEC_*` — Bluetooth and CEC entry points.
- `AmApp_RequestActivityStateWithURL` / `AMClient_*` — client side of
  the app-activity protocol used by `amapp`.

## Stored preferences and resources

The native interface uses saved settings and locally installed menu
resources. The static program also contains references to device,
network, activation and reporting state. A file name in the binary
cannot establish when a file was accessed. None of that private
state is needed for the [Settings comparison](../changes/settings.md).

## Relationship to the REST surface

`sysapp` does not serve 7345/7346 — that is
[manage](manage.md) behind lighttpd. `sysapp` is a *consumer* of the
same setting values through Fusion IPC, and its `APP_CFG_*` family writes
the persisted state that `manage` serves over
`/menu_native/dynamic/tv_settings/...`. A lumo change that mutates a
setting through the REST API and one that mutates it through `sysapp`
are different code paths into the same persisted state; keep them
distinct in any change record.

## When the Settings animation changes

The [Settings panel](../changes/settings.md) uses one binary resource.
On this release the resource index names `AHomeBackgroundH.bin`.
Startup selects animation mode 1 in `TOE_Initialize`. The shorter
transition leaves this setting and the application executable alone.

The matching UI library can reuse a binary resource it already holds.
The saved file descriptor sample had no entry for this file. That
sample cannot tell us whether the parsed animation remained in memory.
In an [emulator comparison](../changes/settings.md#does-the-running-menu-pick-up-a-new-file),
reopening Settings retained the original behavior after the UI's
file path resolved to the one-step version. Starting with the new
file produced the shorter transition on every opening.

On the TV, the UI was already running during installation. The
[first camera check](../changes/settings.md#camera-check-on-hdmi-5)
showed five distinct positions on all three openings. After one
normal restart, the [second camera check](../changes/settings.md#camera-check-after-restart)
showed the panel appearing at full width on all three. This is
consistent with a retained resource. The exact owner and lifetime
of that resource are unknown. No individual service restart was used.

## Open questions

- The CVTE factory-mode code path referenced in earlier triage has not
  been located in the final sweep; treat any future claim about it as
  unverified.
- Which `APPBGThread` callback drives the December 19 load is still
  unidentified ([apps.md](../apps.md) records the measurement, not the
  cause).
