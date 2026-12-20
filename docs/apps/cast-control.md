# cast_control_app — Cast receiver state machine

`cast_control_app` (registry `Enable=1`) is the app-side
state machine for Google Cast reception. It is launched by
`cast_control_app.sh`, which injects the control library:

```
LD_PRELOAD=/system/lib/libcastcontrol.so /system/bin/cast_control_app
```

## Shape

- **amapp client API**: its symbol names are the client side of the
  [amapp](amapp.md) protocol — `AmApp_QueryActivityState`,
  `AmApp_RequestActivityState`, `AmApp_ConfirmActivityState`,
  `AmApp_RequestPowerState` / `AmApp_ConfirmPowerState`,
  `AmApp_RequestRes` / `AmApp_ConfirmResourceReleased`,
  `AmApp_EnableSuspend`, `AmApp_EnableUIShow`, `AmApp_SetKeyWindow`,
  `AmApp_SendEvent`, `AmApp_WatchDog_Alive`, plus
  `AMClient_ConfirmPowerState`. This is how a launched app tells amapp
  its activity/power/resource state — the same protocol every registry
  app uses.
- **State machine**: `AppState_Idle`, `AppState_Play`,
  `AppState_Suspend`, `AppState_UIProvider`, `AppState_Browser`,
  `AppState_Exit` — the reception lifecycle (idle → playing →
  suspended, with UI-provider and browser variants).
- **Linked libraries**: `libcastcontrol.so` (the preloaded control
  library), `libam.so`, `libDslSysClient.so`, `libcutils`,
  `libdirectfb-1.4` — it reaches the amapp protocol, the DSL system
  client and the display stack directly.
- It references `sigma.rest.cast_build_number` (a `getprop` read) and
  `/system/bin/viziomDNSApp` — Cast presence ties into the
  [mDNS discovery](mdns-app.md) layer (`_viziocast._tcp.`).

## Relationship to the cast receiver

The receiver registry entry starts Google's Cast receiver.
The control app supervises its lifecycle. A running control process
does not show that a particular receiver session succeeded.

## Why it matters for Lumo

When a cast session is started from [lumo-remote](../../AGENTS.md) or a
phone, the visible symptoms (receiver never appears, state stuck in
`suspend`, key window never shows) live in this state machine and in
amapp's activity gating — check both before blaming the network. The
`AmApp_WatchDog_Alive` calls are also a liveness signal: if this process
stops petting its watchdog, amapp's supervision kicks in.
