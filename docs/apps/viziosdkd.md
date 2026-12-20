# viziosdkd — the Vizio SDK daemon

`viziosdkd` (started by `StartViziosdk.sh` under logwrapper)
is the server side of the **Vizio SDK**: the developer-facing control
API that third-party and Vizio apps use to drive the TV. Strings:
"Starting VizioSDK in", "VizioSDK: Native resolution is",
`common/src/vizio_sdk.cpp`, `VIZIOSDK_OK` / `VIZIOSDK_NOT_OK` return
codes.

## What it does

- **Client connections**: "VIZIO::Accepted new connection",
  "VIZIO:: Received Data from client [verifyData].....",
  "VIZIO:: Sending Response message ...". No public TCP listener was
  captured for it in the 2026-12-20 socket join; the transports visible
  in strings are FIFOs (`mkfifo`, "Open FIFO: %s %s", `/tmp/VZSDK`) and
  the Fusion message-queue family (`libfusion-1.4`, `libdirect-1.4`,
  `libfusiondale-0.1`, "message queue").
- **Commands**: `VizioSDK: SetVideoSize`, `APP_Video_Plf_GetScreenModeDetail`,
  `Tplf_VCTRL_GetScreenMode`, `DAPP_Video_Plf_SetCustomWindow`
  (screen-mode/video-size control bridged to [plfApp](plf-app.md)),
  and even `VIZIO:: You have called reboot in VizioSDK` — a client of
  this SDK can reboot the TV.
- **Events**: `subscribeEvents`, `InputChange`, `PowerChange`,
  "TV is in power state", "Received event ... received: sendMessage
  is" — it pushes input/power state to subscribers.
- **Bridge role**: strings reference `browser-ctrl` and `conjure` —
  this is how the browser stacks and SDK clients reach platform video
  control; `/dev/symwmcapture` and the DAI preview-window logging
  ("Enable preview window!!! The current Video Format = %d") tie it to
  the video capture path.

## The viziondk image

The `viziondk` app image (loop2 → `/system/bin/viziondk`) is not just
the daemon: it also carries a developer toolchain (`system/clang`,
`system/gcc`) and `libshim_lib.so` — the Vizio SDK development-kit
side of the same product.

## Why it matters for Lumo

This is the intended third-party control surface for the TV: an SDK
client that connects here can query/set video size, screen mode, input
and power state. It overlaps functionally with the
[manage](manage.md) REST API (7346) but speaks the Vizio SDK protocol
over FIFO/Fusion transports rather than HTTP. For lumo, 7346 remains
the more tractable surface; viziosdkd matters when explaining what a
stock SDK app (or the conjure browser-ctrl path) can do to the panel.
