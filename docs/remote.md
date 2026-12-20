# Remote control on SmartCast

Lumo TV keeps the existing SmartCast controls on the M60-D1. The
[Android client](https://github.com/Dragonswithin/lumo-remote) has its
own code and [model guide](https://lumotv.org/remote/compatibility/).
Using a paired remote and having root access are separate capabilities.
The offline review tools require neither.

## Exit on the M60-D1

**Use SmartCast code set 4, code 3 for Exit on the tested M60-D1.**
On December 20, 2026, a phone camera recorded the TV on HDMI-5 at
1080p120 with Settings open on Audio. The same paired CLI sent single
keypress requests to the same TV. For the follow-up, only the Exit
mapping changed in that one process.

| Action on this TV | Code set / code | Visible result |
| --- | --- | --- |
| Menu | 4 / 8 | Opened Settings on Audio. A second Menu also closed the panel. |
| Down, then Up | 3 / 0, then 3 / 8 | Selected Network and returned to Audio. |
| Back | 4 / 0 | Dismissed Settings on both attempts from the top level. |
| Previous Exit mapping | 9 / 0 | Acknowledged twice. Settings stayed open both times. |
| Firmware Exit mapping | 4 / 3 | Dismissed Settings and restored the HDMI-5 picture. |

The stock UI maps 4 / 3 to the same event as the infrared Exit key.
The release's own remote code constructs the same pair. An isolated
test of its request handlers passed all six pairs to a simulated
backend unchanged. The older 9 / 0 mapping selects a different event
with a factory label in this build. Avoid using it as a test key.

### Client changes

Both clients used the old mapping at the time of the first camera test.
The PC CLI, its web remote and the Android remote now send 4 / 3 for
Exit. Screen On remains a separate request after an acknowledged Blank
Screen. Exit leaves that pending wake alone. Use the same web page to
turn the picture back on.

The offline CLI and web tests passed, including the request bodies
and a simulated screen toggle. The Android project reported passing
request tests and verified its installed build. The first physical
Exit check used a temporary mapping in a single CLI process. In the
[post-restart check](changes/settings.md#camera-check-after-restart)
the updated PC CLI closed Settings twice with Exit and once with
Back. The phone camera confirmed HDMI-5 returned each time. The
updated Android and web buttons, other models and screen wake were
outside that check.

## Closing Settings

A saved physical comparison on HDMI-1 looked at the top level of
Settings. After a six-second visit, Exit left the UI update thread at
0.589% of the TV's CPU in the following 16-second sample. With the extra
work cleared, a comparable visit ending in Back returned to 0.028%,
close to the 0.029% baseline.

The earlier CPU readings remain useful, but the historical Exit label
alone cannot establish that the same screen was dismissed. Record the
transport, code and actual screen state with future comparisons. Back
can move up one level inside a submenu. Keep Back and Exit distinct.

### Reversing the key order in the emulator

Two original-panel HDMI-5 boots used 1080p120 and the current service
builds on emulator `f9f66b0`. Each cell lists UI thread CPU time in
three consecutive windows of five guest seconds, in milliseconds.
The menu reopened between dismissals.

| Order | After first Exit | After first Back |
| --- | ---: | ---: |
| Exit then Back | 11.75 / 31.60 / 52.27 | 10.33 / 10.54 / 6.67 |
| Back then Exit | 19.10 / 20.72 / 21.86 | 19.54 / 18.84 / 18.37 |

The rise after Exit did not repeat in the second boot. Its repeat
opening median was 1,813 ms, within 5 ms of the first control. These
guest results do not identify a cause or fix for the physical symptom.
Retain both keys and test them from the same menu depth.

The separate [full menu traversal](changes/settings.md#all-seven-rows)
confirmed all seven top-level rows in both directions on both panels.
It ended each of its two menu visits with Exit. It used a different
service baseline from the Back-first comparison.

### Back from the input list

The original and shorter panels both passed a separate
[13-input check](changes/settings.md#volume-mute-and-back-from-a-submenu)
with the current services and an active HDMI-1 source. Each guest
opened Input Settings with HDMI-1 highlighted. The first Back restored
the exact earlier frame with Input Settings selected. The second Back
restored the source chart. This exercised a real submenu in the guest
without selecting another input or changing a setting. The two
launcher changes repeated the same [controls check](changes/controls.md)
in separate boots, including all five volume and mute readings.

## What to preserve

| Interaction | Evidence to look for in a comparison |
| --- | --- |
| Menu followed by Down | Record the starting focus. Down should move one row, from Picture to Audio in the guest and from Audio to Network in the recorded TV check. |
| Back from a submenu | The previous menu and its focus return. |
| Exit from Settings | The menu closes and the selected video or expected No Signal screen is visible. |
| Input, volume and mute | The intended control remains available across a menu transition. Keep external audio equipment unchanged. |
| Paired phone | Existing local control still works without replacing pairing data. |

In the [active HDMI-1 comparison](hdmi.md#reaching-audio-quickly)
Down followed the Menu handler and IR completion by at most 100 ms.
The commands were queued about one wall second apart. Four
sequences of Menu, Down, Up and dismissal worked on each panel.
This measures virtual infrared behavior. It does not measure Android
round-trip time. A handler invocation alone
cannot demonstrate what appeared on screen. Keep first opening, repeat
opening and query latency separate. See the [Settings record](changes/settings.md)
for the full sequence and the [key timing report](build.md#review-one-change)
for the evidence needed from each boot.

## Access boundaries

Keep existing credentials and pairing records private. Preserve the
working stock Bluetooth configuration. Do not start proximity tests,
restart services or change the real TV to check a remote feature.
Keep Android changes in the phone project. See [system boundaries](board.md)
and the [playback checks](playback.md).
