# Remote control on Lumo TV

Lumo TV's [Phone Control](../phone/src/lib.rs) serves the existing
remote API on the M60-D1. The
[Android client](https://github.com/Dragonswithin/lumo-remote) has its
own code and [model guide](https://lumotv.org/remote/compatibility/).
Using a paired remote and having root access are separate capabilities.
The offline review tools require neither.

The [Lumo manager](../manager/README.md#input-formats) can read saved
status from the PC client. Independent input selections override
pending simulations. Keep the current remote in service. The manager
does not open a connection, send a key or register as a controller.
The optional [PC status view](../manager/README.md#pc-status-view)
opens one read-only Lumo CLI session per snapshot. It reads the
input, status and input again, then closes the session. A change of
input clears the reading. There is no idle poll or automatic retry.

## Lumo Hub on the base

The current Android source reads the [app report](phone-api.md#phone-control-on-the-bare-system)
only for one selected, enabled Hub. It shows Player or the public ID
of a local or Web app above the remote. A missing or inconsistent
report keeps the input label. Neither Home nor playback treats these
as stock apps. Three JVM checks, Android lint and an unsigned release
build passed. This change has no phone installation or panel result.

The [Hub](../hub/README.md) has its own source ID `lumohub` and the name
`Lumo Hub`. Keep the Home destination chosen in Lumo Remote. The TV's own
Home command opens Hub when available and the input cards otherwise.
Choosing Hub stops the HDMI picture and sound.

The first page lists Lumo Player when enabled, followed by installed
apps, App Store and Inputs. Left and Right scroll the row. Down selects Settings. Up returns
to the same card. **Settings → Favorites** lets you change the order
with the remote alone. Select a card, press OK, move it with Up or Down
and press OK again. Back cancels a move. Settings also holds Manage apps,
TV settings, Remote guide and Home Assistant.

OK opens the selected card. Back moves up one page and stays on the first
page. Closing an app returns to its card, including after a phone launch.
Home or Exit goes to the first page. Choose another input explicitly to
switch away. A Cast session that automatically took over the TV can
restore Hub when the session closes. Input, Menu, pairing, volume and
power stay with the base. [The test record](changes/hub.md) separates
the Android client, Home Assistant Core and guest display checks.

## Local keyboards and mice

Base takes only USB keyboard and pointing devices from the kernel input
list, including the consumer controls of a matching Logi Bolt receiver.
It leaves the receiver’s management interfaces alone. Unplugging cancels
held actions. Home, the arrows, Enter and Escape work like Home, the
arrows, OK and Back. Use the US layout in an open Lumo text box. Local
typing stays out of logs and assistant reports. Ctrl+Alt+Home works like Home
on a keyboard without that key. [Lumo Desktop](desktop.md) gets every other key
itself while it is on the screen, except volume, Mute, Menu and Home.

Move the mouse to show the pointer in Hub, Player, the TV menu or the
input cards. Click to choose an item. The wheel moves through a list.
In Favorites, click a card and then its new position. Click the moved
card again to save, or press Back to cancel.
The pointer hides after three seconds or when a remote key takes over.
Web apps accept navigation and the wheel. The current viewer has no
pointer or mouse clicks.

For the next viewer, share one event format with the planned desktop.
Send the position on the TV layer, button changes, wheel steps in
120ths of a notch and one key with its modifiers over the existing
private link. Limit each message to 64 bytes and queue at most 256
events. Combine movement until the next picture, preserve button order
and cancel a gesture on overflow or disconnect. Only the foreground
recipient may accept events. Block delivery and clear pending events
whenever Lumo asks for a PIN or a password.

## Lumo Home control contract

The following table describes the earlier Lumo Home trial. Hub uses
the same handset keys with the [input and card behavior](#lumo-hub-on-the-base)
above.

The primary interface uses Lumo Remote alone. Every page must have a
route in and out with these existing handset actions. The client sends
one `PUT /key_command/` with one `KEYPRESS` inside `KEYLIST`. Keep
`CODESET` and `CODE` numeric. No new handset key, gesture or mode is
needed. A successful API reply alone cannot prove what was displayed.

| Lumo Remote | CODESET / CODE | Home behavior |
| --- | --- | --- |
| Home | 4 / 15 | Open Home over the current source. |
| Up, Down | 3 / 8, 3 / 0 | Move between the input and app rows. |
| Left, Right | 3 / 1, 3 / 7 | Move within a row, skipping unavailable inputs. |
| OK | 3 / 2 | Open the displayed selection after the frame has been presented. |
| Back | 4 / 0 | Return from a local app to its tile, or dismiss Home. |
| Exit | 4 / 3 | Dismiss Home or the local app. Screen wake remains separate. |

Only Home opens a closed surface. While it is open the remaining seven
actions belong to Home. Leave all other commands, including typing and
mixed batches, intact for the platform. The first phone setup has a
[separate rear-button path](bluetooth.md#first-pairing). Bluetooth accessories cannot take over the
primary UI. A release must establish a paired controller identity before
accepting keys. The offline fixture uses a private test identity. Matching
the JSON shape does not identify an Android phone.

| Existing client operation | Evidence in this checkout | Remaining requirement |
| --- | --- | --- |
| Navigation | The original Kotlin key builders drive the Rust screen. The guest compares complete output frames. A virtual phone paired and reconnected in a separate test. | Combine real handset authentication, the guest's service and the displayed Home screen. |
| Inputs | The client uses the list, current leaf, `MODIFY` with `NAME` and `HASHVAL`, then fresh list readback. The [stock guest](changes/home.md#direct-hdmi-switching) switched in both directions. [Interrupted switches](changes/home.md#interrupted-switches-on-the-stock-guest) respected independent selections without replaying a key. | Check other ports and unsolicited input changes. |
| HDMI information | The [guest API](changes/home.md#input-and-signal-readback-in-the-stock-guest) and [Home screen](changes/home.md#signal-info-on-the-stock-guest-display) matched the chart and cleared the values on the empty input. A [disconnect and reconnect](changes/home.md#disconnect-and-reconnect-on-hdmi-1) updated the open page without a port change. | Check automatic refresh and changes between two video modes in the guest. |
| Launch and current app | In the [stock guest](changes/home.md#switching-between-local-apps), each local page became current after its own display confirmation. Back cleared both. Exit cleared the guide. An [independent HDMI selection](changes/home.md#leaving-an-app-from-another-control) won before and after the guide's receipt. Streaming apps [open by their number](phone-api.md#apps) like with the original. | Check on a TV that a streaming app really shows its page. The guest has no network. |
| Audio | Both clients [read the meter and speaker setting](changes/home.md#reading-the-audio-meter) on the synthetic service. The paired guest API returned the same four readings before and after Settings. Volume and mute keys [match the original](changes/home.md#volume-in-the-stock-guest) in the guest, and a volume number [does too](phone-api.md). | Check external audio separately. |
| Menu, power, playback, text and digits | Six [Settings presses](changes/home.md#settings-through-the-phone-api) through the guest web server matched the original screens after Home closed. The TV gets [all other keys](phone-api.md) as with the original: power, playback, text and digits. | Generalize focus routing. In the guest the dark screen and its wake key also gave the same answers. Check on a TV that the picture returns, and playback in an app. |
| Pairing, discovery, Settings and management | [All 271 settings](phone-api.md) read the same as with the original, and changing 133 of them had the same result. The JVM test changes some through the client's own menus. The [virtual service](bluetooth.md#service-restarts) kept its certificate, allowed a paired phone to reconnect and kept a removed phone blocked after restart. The same held across [two complete TV restarts](bluetooth.md#complete-tv-restarts), with bonds restored from storage. | Choose protected key storage on the TV. Join pairing and settings in one service. |

### Confirming a local app

The virtual service matches the complete `VALUE` in `PUT /app/launch`
against its own catalog. The namespace, app ID and message must all
match. A duplicate match leaves the foreground app alone. Anything else is
an app of the TV and [goes there](phone-api.md#apps). The [launch plan](../home/src/launch.rs) needs
exactly one visible, enabled apps input. A custom label cannot identify
it. The fixture simulates switching only if needed. A fresh observation
must then show the apps input with the original names, order and
permissions. Missing or inconsistent results end this attempt.

`GET /app/current` reports the local identity only after the display
accepts the same revision. An old receipt or exit cannot confirm or
dismiss a newer screen. During a redraw the identity disappears until
the new frame is shown. Repeated observations cannot extend the
deadline indefinitely. The phone still checks the active input first
and skips the app lookup on HDMI. The TV's own apps are read back the same
way, but the TV reports them without a display receipt. These tests use a
synthetic catalog and do not start an external player.

The virtual phone test sends each complete Home frame to a separate
display. A deliberate receipt for an older image left the foreground
identity empty on both simulated links. The unconfirmed launch timed
out without another key. The same launch with the matching receipt
became current. A second launch replaced Remote guide with Signal info.
Back cleared the app identity and Exit closed Home. The Kotlin check
uses an immediate in-memory display. The [FastCGI test](../home/tests/fastcgi.rs)
also checks that a bodyless current-app read returns a single `ITEM`
with the visible identity or a null value.

If Home runs separately, use a [fresh foreground request](changes/home.md#confirming-what-home-shows)
on its private control stream between two matching input readings.
A valid empty response clears the local identity. A stale or incomplete
response cannot confirm anything. The existing phone paths and
request bodies stay the same.

### Keeping input commands current

The [input service](../home/src/inputs.rs) reconciles two lists with
a separate current-source reading between them. Both lists must agree
on one selected source and match that reading. A TV that has slept
[says "unknown"](phone-api.md#the-requests) there. Then the lists decide
alone. Hidden inputs can still
report their status. The service will only select an enabled, visible
HDMI input by its original name or its short ID.

The handset reads `current_inputs`, gets `HASHVAL` from `current_input`,
then uses that token in its existing `MODIFY` request. Two readers can
share an unchanged version. A command consumes it before dispatch so
a missing response cannot cause a retry with that same version.
Losing the feed or observing a different selection, label or permission
also invalidates the version, even if the old state returns. The service
can detect changes only when the platform reports them. Selection still
requires a fresh readback. A token grants no pairing privileges.

The [phone restart test](bluetooth.md#service-restarts) also guards
against reusing a version after restarting a service. The supervisor
tracks the expected record number independently. Each new service
gets a distinct range of 65,535 positive versions within a signed
32-bit field. The lab refuses to wrap either counter. The Android
request format is unchanged.

If the platform result is ambiguous, [compare the actual selection](changes/home.md#when-the-platform-reply-is-inconclusive)
using the saved request and one new observation. This confirms only
which port is selected. It cannot identify what caused the change or
whether the port has video. No readback can reissue the command.

Run `make check-home-remote` with the [documented client checkout](../home/README.md#android-compatibility).
The test transport models the platform. An ownership result does not
implement the downstream service. The disconnected replacement is
intentionally limited to its exercised operations. It is unsuitable for
installation while the remaining requirements are open.

## Exit on the M60-D1

**Use code set 4, code 3 for Exit on the tested M60-D1.**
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

### Menu dispatch with the two installed changes

The [infrared records](../examples/m60-infrared.csv) separate a
controller report from the first window-manager entry, a TV handler
and the complete frame. All times here are **emulator wall ms**
at clock divisor 4. Compare medians within a single guest boot.
Each of the ten reference keys produced two controller messages,
four window entries and one TV handler.

| Active HDMI-1 reference | Key group | First report | Second report | Window | Handler |
| --- | --- | ---: | ---: | ---: | ---: |
| Exit first, round 1 | Four Menu requests | 297.5 | Unmeasured | 818 | 826 |
| Exit first, round 1 | Four dismissals | 297 | Unmeasured | 306.5 | 331 |
| Back first, round 1 | Four Menu requests | 297 | 797 | 815.5 | 820.5 |
| Back first, round 1 | Four dismissals | 297.5 | 797.5 | 306.5 | 332 |
| Back first, round 2 | Four Menu requests | 298.5 | 795.5 | 817.5 | 821.5 |
| Back first, round 2 | Four dismissals | 298 | 798.5 | 309.5 | 331 |
| Exit first, round 3 | Four Menu requests | 296.5 | 797.5 | 817.5 | 823 |
| Exit first, round 3 | Four dismissals | 297 | 797 | 306.5 | 332 |
| Back first, round 3 | Four Menu requests | 298.5 | 797 | 818 | 824 |
| Back first, round 3 | Four dismissals | 298 | 798 | 305.5 | 332 |

The two key groups reached the controller at about the same time.
Most of the extra Menu delay was already present by the first
window-manager entry. Four boots timed both controller reports.
The sample before the first window-manager increment was already
later than the second controller report on **16 of 16 Menu keys**.
The increment came before that report on **all 24 other keys**
(dismissals, Down and Up). The reports do not identify a specific
press or release event. A shorter animation cannot address the
part of the delay that precedes its handler.
Keep the native mappings. [Recheck the counters](build.md#where-the-menu-delay-occurs)
or review the [timed PC Menu request](changes/observations.md#opening-delay).

### Menu on the real TV

In one separate HDMI-5 observation, the paired PC sent Menu once.
The phone first recorded the five sampled strips past halfway
**573–630 ms after the PC started the command**. Exit restored
the static card. That timing includes the PC client, the request
and the TV's visible response. The measurement cannot separate
their contributions. The guest handler timings use a different
key path and clock.

### Checking the PC key requests

In a separate offline check, the PC remote produced one matching
request for every Menu, Exit, Back, Down and Up in two ten-key
sequences. Six CLI and web tests passed with a simulated TV.
The checks compared method, path and JSON. No paired identity
or real TV was involved.

An independent, disconnected guest answered a power read but did
not return a confirmed success for the first Menu. That trial
stopped there. No timing or diagnosis of the real TV follows from
that reply. The earlier [paired camera observation](#exit-on-the-m60-d1)
remains the physical evidence for these buttons.

## Faster PC commands

The PC can avoid starting Python and opening a new connection for
each key. On the paired M60-D1, **Menu completed in 26.5 ms with a
connected client and 164.7 ms from a fresh command**. The waiting
storage launcher, one-step Settings panel and original timer stayed
in place. The TV remained on HDMI-5 at 1080p120 SDR.

| Comparison on the TV | First method | Second method | Median wall ms | Samples per method |
| --- | --- | --- | ---: | ---: |
| Current input on one connection | Normal TCP acknowledgements | Prompt acknowledgement after response headers | 60.5 → 20.6 | 8 / 8 |
| Local web remote state read | Before PC service update | After update | 125.6 → 44.8 | 6 / 6 |
| Current input | Fresh command | Connected client | 141.4 → 21.3 | 6 / 9 |
| Menu request | Fresh command | Connected client | 164.7 → 26.5 | 3 / 3 |
| Exit request | Fresh command | Connected client | 151.3 → 29.2 | 3 / 3 |
| Status in a fresh process | Full page | Four fields | 1,242.7 → 305.0 | 3 / 3 |
| Status on an open connection | Full page | Four fields | 1,141.4 → 178.2 | 3 / 3 |

All six output fields agreed across the twelve status replies.
The web row measures the local HTTPS state request, excluding page
rendering. The CLI rows include client startup for fresh commands.
The connected rows begin just before writing the command to the open
client. The input read used to establish each connection is excluded.
The rows compare different operations. Keep their savings separate.

### Use the faster commands

Install [Lumo CLI](https://github.com/Dragonswithin/lumo-cli) on Linux.
Run `lumo-cli input` for the current input or `lumo-cli status` for the
source, signal and app. To keep the client ready between keys, run
`lumo-cli remote`. Enter `input` first to establish the connection.
Type `key menu` to open Settings and `key exit` to close it. `quit`
ends the client. A connection lost while sending a key leaves delivery
uncertain, so the client stops without repeating the press.

The default status command reads four advertised, read-only items
under `tv_information`. They are `source_type`, `resolution`,
`vertical_frequency` and `hdr`. It reads the selected inputs before
and after, then reads the foreground app. A changed or ambiguous
selection, an unsupported item or incomplete data triggers a fresh
read of the original information page. To request that page directly,
run `lumo-cli status --full`. Both paths use live values. Neither
can guarantee an atomic snapshot if the signal changes on the same port.

### What the Menu comparison measured

The PC sent Menu and one native Exit in each of six trials. Exit
followed about 1.45 seconds after Menu returned. The order was
connected/fresh, fresh/connected, connected/fresh. Both clients
used the same updated transport. The input matched before and
after each trial. All twelve requests were acknowledged.

A separate reader sampled the running TV's `UIUpdateThread` at about
27 ms intervals. Within the first second after Menu the counter
advanced by 2–5 CPU ticks. The sample intervals containing the
second additional tick spanned **75–142 ms** for the connected
client and **212–256 ms** for fresh commands, rounded to the
nearest ms across the three trials in each group. Other UI work
can contribute to the same counter. One connected trial also had
a tick in the preceding 300 ms.

These six trials measured replies and CPU activity. In a separate
[camera comparison](changes/observations.md#fresh-and-connected-menu)
the first frame past halfway arrived **120–168 ms** after sending
Menu to the open client and **404–457 ms** after starting a fresh
command. Both Exit presses restored the test card. Only one pair
passed both return checks. The earlier [573–630 ms opening](changes/observations.md#opening-delay)
was a separate observation with a different client revision.

### Repeat the controller comparison

```sh
# In lumo-tv, entirely offline
python3 -sB tools/m60_controller.py
python3 -sB tools/m60_menu_pair.py

# In the paired lumo-cli checkout, read-only on a steady input
python3 compare_reads.py --paired-tv
```

The [saved observations](../examples/m60-tv-controller.json) include
the first connected input read, three repeats and two fresh commands
per input group. The first read is excluded from the connected
median. The status control and default alternate order between
groups. The read-only tool repeats three pairs per client and also
takes three input samples per client. It never presses a key. A
clean-copy repeat matched all twelve status replies with default
medians of 306.6 ms fresh and 182.2 ms connected.

For the TCP comparison use a single established connection. Alternate
ordinary and prompt acknowledgements in groups of four, normal,
prompt, prompt, normal. The two columns are total read time and time
after headers. The latter fell from 40.91 to 0.42 ms at the median.
On Linux the client requests `TCP_QUICKACK` after the headers. A
missing or rejected hint leaves the normal read path available.
For web state, discard the first local HTTPS read in each series,
then time six successive reads on the same source. No Android app
performance was measured.

To reverse the controller changes, exit the session and use the
[previous CLI revision](https://github.com/Dragonswithin/lumo-cli/commit/10198b4d0571029e1a7091f6ce5f83f5da6b518d)
in a separate checkout. No TV file, value or service needs restoration.

### Read-only controller timing

These earlier measurements used the CLI before the connection and
status changes. They exclude interpreter startup. Use the
[new comparison](#faster-pc-commands) for the current client.

Use `lumo-cli input` when only the current input matters. Keep
`lumo-cli status` when the resolution, refresh rate or HDR state
is needed. On this M60-D1, most of the full status delay occurred
in the TV information request.

| Read from the paired PC | Samples | Median ms | Range ms |
| --- | ---: | ---: | ---: |
| Current input on a fresh connection | 3 | 154.4 | 112.9–159.0 |
| Current input with connection reuse | 9 | 69.2 | 66.6–385.0 |
| Full status on a fresh connection | 3 | 1,286.3 | 1,274.2–1,345.4 |
| TV information exchange within status | 3 | 1,091.2 | 1,078.0–1,122.2 |

Run `make reproduce` to recompute the medians from the
[read-only observations](../examples/m60-tv-followup.json). For
the input comparison, use three independent PC processes. Each
calls the CLI's input command four times in the same interpreter.
Require a single connection opening on the first call and no
reconnects in the other three. Time status once in each of three
fresh processes. Use a monotonic PC clock around the command
handler and around the connection and exchange calls. Exclude
interpreter startup and imports. A new shell command starts a
new process, so only an existing client can reuse its connection.

The original status command reads inputs, TV information and the current
app in order. No app or input names are needed in the exported
timings. The queries sent no remote keys. This is the time the
controller waited for reads. It cannot quantify Menu latency.

### Checking the current UI thread

In fresh guests on active HDMI-1, each visit ended at the same
top-level menu row. The [activity rows](../examples/m60-activity.csv)
keep the three consecutive windows after the first use of each
dismissal key. Units are **UI thread CPU ms per five guest seconds**.
The eight-file reference includes the one-step panel and waiting
launcher. It differs from the earlier HDMI-5 comparison.

| Round and first key | After Exit | After Back |
| --- | ---: | ---: |
| 1 · Exit | 8.52 / 12.47 / 12.14 | 10.00 / 9.02 / 11.01 |
| 1 · Back | 9.53 / 9.01 / 8.28 | 9.42 / 10.63 / 10.64 |
| 2 · Back | 7.95 / 7.74 / 6.20 | 10.79 / 9.86 / 8.14 |
| 3 · Exit | 7.61 / 7.21 / 7.35 | 8.16 / 8.23 / 8.61 |
| 3 · Back | 7.24 / 8.09 / 6.54 | 7.18 / 6.88 / 5.89 |

The second round's Exit-first boot passed the picture, key, storage
and watchdog checks. An independent observer saw both one and two
processes with the interface name in 85 readings. It did not record
how long the second process was present or whether the original
stayed throughout. Its timings are excluded. A second matching name
alone cannot establish that the application restarted.

The follow-up increased process sampling to twice per wall second.
The two boots retained every original interface and client process
across 639 and 638 readings without a miss. The last Exit window
used less UI time than Back in the Exit-first boot, and more in
the Back-first boot. Neither key consistently left extra work.
The [paired TV procedure](changes/observations.md#exit-compared-with-back)
requires a visible dismissal from the same menu depth.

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
| Finding a known TV | `GET /state/device/deviceinfo` gives anyone in the home network the model and the serial number, as the stock TV does. Lumo Remote looks for the serial number when the TV's address has changed, before it sends its key. The number must never depend on [an extra](board.md#the-base-and-the-extras). |
| Refused request | A missing or removed permission gets the HTTP status 403 and `REQUIRES_PAIRING`. A client that sees the status 200 may show a wrong state instead: [Home Assistant](../home/assistant/README.md) reports a TV that is off. |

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
Keep Android changes in the phone project. See [what may change and when](board.md)
and the [playback checks](playback.md).
