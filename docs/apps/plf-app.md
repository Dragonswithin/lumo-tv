# plfApp — platform control provider

`plfApp` is the platform control daemon for the panel, audio and
hardware description used by the other components.

## Shape

- It is the server side of the `Tplf_*` calls seen across the other
  binaries: `sysapp`'s settings paths, `viziosdkd`'s
  `Tplf_VCTRL_GetScreenMode` / `APP_Video_Plf_*` screen-mode calls, and
  the per-process call-count tables it maintains in
  `/tmp/ACtrlClient.<pid>` and `/tmp/AVClient.<pid>` (audio and control
  client counters).
- Strings carry `board_config_*` hardware identifiers — the board-level
  hardware description (panel, audio amplifier population) that other
  daemons branch on.
- Audio amplifier control is explicit: `AD8258X.c` and a TAS5707 driver
  family (`AD8258X_Initialize/OpenDevice/RegWrite/SetMute/Reset`,
  "Load AD8258X config file", "Load TAS5707 config file", I2C
  read/write/retry logging). Both are I2C audio amplifier parts; which
  one this board population uses is a board-config question.
- It listens on **127.0.0.1:52113** (verified by the socket→PID join on
  2026-12-20) — the platform-control socket other processes connect to.

## Registry oddity

The [registry](index.md) marks plfApp `Enable=0`. The running process
had a parent outside the application manager. The registry alone
cannot establish that a service is inactive.

## Why it matters for Lumo

Every picture/audio/tuner change lumo makes through the native menu or
the REST API eventually lands in plfApp's `Tplf_*` providers. The
`/tmp/ACtrlClient.<pid>` counters are a cheap way to see which processes
are actively driving the platform API — useful when isolating whether a
load spike belongs to sysapp, the browser stack, or a control client.
