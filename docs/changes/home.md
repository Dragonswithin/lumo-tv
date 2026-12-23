# Lumo Home and the TV control service

**M60-D1 · SmartCast 11.0.120.1-1 · group 215 · December 22, 2026**

Lumo Home displayed five inputs and two local pages in a disposable
stock guest. It still worked after the original API manager was removed
from that guest. The physical TV retains its original manager. No Lumo
Home installer is available.

![Lumo Home, HDMI-1 with no signal](../../site/lumo-home.png)

The image is the ARM program's first Home frame in the HDMI-1 test.
The reference and ARM buffers matched before encoding the PNG. The
stock guest comparison independently checked the displayed pixels.

## What changed and why

| Change | Reason | Result |
| --- | --- | --- |
| Control Home with the existing Lumo Remote actions | Avoid requiring a pointer, keyboard or additional remote. | Home, arrows, OK, Back and Exit reached every tile. Back returned to the previous app tile. Exit dismissed the screen. |
| Start with [Wi-Fi and Bluetooth together](../bluetooth.md#first-pairing) | An unpaired phone cannot select its own connection. | Only the simulated rear buttons moved and selected the connection. Switching the link discarded the pending code. Pairing returned control to Lumo Remote. |
| Wait for display confirmation before accepting OK | Rapid keys could activate a tile the viewer had never seen. | An unpresented or stale revision could not activate a selection. |
| Confirm local launches against the displayed frame | A successful launch response can leave the previous app on screen. | Remote guide appeared as current after its own display receipt. Back, Exit, loss of the source and a switch to HDMI cleared the identity. A rejected launch left the displayed guide alone. |
| Separate HDMI selection from video presence | An acknowledgment cannot confirm the picture. | Both empty ports settled on No Signal after selection. With a virtual 1080p120 source on HDMI-1, the chart returned after the switch back and after Settings closed. |
| Check the current input before issuing a switch | A name can change and a delayed request can arrive after someone selects a different source. | The offline service rejected stale tokens, hidden and disabled ports, changed lists and requests with an editable name in place of the input name. |
| Replace the API manager in the guest | Find dependencies that could be hidden if the original process kept running. | One replacement answered health checks and delivered authenticated test events with the original absent. The stock Settings screen remained usable. |
| Put everything into [one manager](../../home/service/README.md) | The stock TV has one manager for Home, phones, pairing and its own requests. Separate lab programs could not take its place. | One program with two small helpers did all of this in the guest while the original was absent. A phone that was paired before Lumo stayed paired. |
| Accept a start [into standby](../../home/service/README.md#the-parts) | After a power cut a TV stays dark and asks its manager for no sign of life. The safe start took that for a failure. | Lumo now asks the TV itself, and the start counts if the TV sleeps or is turning itself off. That worked in both of its power modes. Before, the first power cut would have brought the original manager back for good. |
| Keep [the picture of a PC](../../home/service/README.md#the-picture-of-a-pc) right | With Game Low Latency off, a PC's picture on HDMI 1 to 4 can move aside and show green bars. The original manager lets anyone turn it off. | With the TV's own programs in the guest, a phone found the setting locked for RGB and 4:4:4 on HDMI-2, and free for 4:2:2 and 4:2:0. After choosing a saved picture mode that had it off, and after turning it off in the TV's own menu, the bars were gone within 0.7 seconds. With Lumo's manager paused they stayed. On HDMI-5 the setting was free, and off stayed off. |
| Let the owner turn [optional parts](../board.md#the-base-and-the-extras) off and remove them | Nothing that Lumo adds to the base system may be forced on anyone. | The **Extras** page lists each installed part. In the lab a phone's keys turned one off, turned it on again and removed it after a question. The page shows a change only after it has happened. Without an optional part Home has no such tile, and its 51 other test frames stayed the same. |
| Wait for work between events | Avoid a periodic idle loop. | The reference Home process slept with zero additional CPU ticks and no unsolicited frame over a 450 ms host sample. No TV CPU or power saving is inferred. |

The [manager](manager.md) rejects stale observations and lets an
independent source change take priority. Refusal, loss of the input
feed and timeout are separate results. Home never treats a successful
transport reply as proof of the selected port or a visible application.

## Public checks

Run the [developer checks](../../home/README.md) from the project root.
These targets do not need vendor files. The reference build supplies
expected output for the emulated processor.

| Check | Result |
| --- | --- |
| `make test-home` | 127 Rust tests covering first setup, navigation, launches, [settings, keys and apps](../phone-api.md), HDMI selection and timing, FastCGI framing, app input, [optional parts](../../home/assistant/README.md) and their page. Both the video round trip and the empty five-input circuit passed. |
| `make check-home-arm` | The same 127 tests passed on Cortex-A9 under QEMU. The first setup screen and all 64 complete 1920×1080 BGRA Home frames matched the reference. |
| `make check-home-remote` | Lumo Remote 1.2.0 passed 628 JVM tests. The separate 1.1.2 run passed 622. Each included nine Rust integration tests. |
| `make check-home-accessories` | Keyboard, mouse and Xbox-style input reached the foreground test app over three virtual Bluetooth links. |
| `make check-home-phone` and `make check-home-phone-arm` | Each link carried 46 HTTPS requests, 12 for [replacing a phone](../bluetooth.md#replacing-a-lost-phone) and 23 for [service restarts](../bluetooth.md#service-restarts). All 18 Home frames matched across the Wi-Fi stand-in and simulated Bluetooth. An old display receipt could not confirm a launch. |
| `make check-home-service` | Lumo's [one manager](../../home/service/README.md). 91 tests of pairing, phones, optional parts, Lumo Home, the picture of a PC and the connections passed on the PC and on Cortex-A9 under QEMU. 190 more checks ran the ARM manager with its three helpers against stand-ins for the TV's libraries, including a helper that stops, hangs or is missing. |
| `make check-home-rollback` | The ARM verifier accepted the same signed test package over both routes. The previous program resumed after each of [twelve application rollbacks](../install.md#what-we-tested), including two blocked displays. |
| `python3 -sB tools/m60_manager_idle.py` | Recompute the [guest idle comparison](#idle-cost-before-opening-home) from the five aggregate rows. The totals include Lumo's platform helper. |

The Android checks exercise 23 named keys, ten digits, typing batches,
input labels and change tokens, app identity, and the names, types, choices
and ranges of 254 Settings paths. The client's own menus change settings, and
it opens a streaming app from a made-up list. The test uses the client's
request builders and reply reader. It distinguishes actions owned by Home
from those of the TV. See the [control contract](../remote.md#lumo-home-control-contract).

The [virtual phone](../bluetooth.md) tests enrollment, cancellation,
credential checks and reconnect separately. The guest comparison uses
a short-lived test identity. No physical handset controlled this build.

### Selecting all five HDMI inputs

An acknowledgment can arrive before the input actually changes.
The [input tests](../../home/tests/inputs.rs) cover all 20 directed
changes between the five available HDMI ports. Each request needs a
fresh version. Repeats and selections of the current port are refused.

The [offscreen walkthrough](../../home/lab.py) starts on empty HDMI-1.
Press Home, Right and OK four times, reopening Home on each confirmed
input. Use Home, four Left presses and OK to return to HDMI-1. For each
selection supply the acknowledgment, the observed input and the settled
signal state separately. All 18 frames were distinct and matched on
the host and ARM. This comparison uses synthetic input observations.

### Selecting a source for a local app

A phone can request an app while the available inputs are changing.
The [launch plan](../../home/src/launch.rs) accepts a catalog match only
when one visible, enabled apps input exists. It skips the switch if
that input is already current. A fresh list must confirm the selection
with every other field unchanged. The app still needs a matching
display receipt.

The [tests](../../home/tests/launch.rs) cover both recognized input IDs,
an already selected input, a missing read, an unrelated selection,
changed permissions, a renamed input and an ambiguous list. The phone
fixture uses synthetic inputs. These checks do not start an external app.

### Apps selected over HDMI-1

The guest's read-only catalog check found one visible, enabled Cast
source. Before and after a trip to HDMI-5, the app response was empty.
An altered request and a recognized request with launching disabled
both left the picture alone. All 21 Home frames matched.

A separate guest with the same empty HDMI-1 input accepted one Cast
request. Two lists selected Cast, but the current input between them
still read HDMI-1. The normal input check refused to report success.
Repeating the reads after one, three, six and ten guest seconds gave
the same split. No second switch was sent.

To check the displayed layout independently, open the original Settings
and press Down four times without OK. **Closed Captions** appeared in
the fifth row. HDMI uses **Input Settings** there. The lists and separate
reading still disagreed with that row highlighted. After Exit and an
explicit HDMI-1 selection, five checks agreed on HDMI-1 again.

The next Menu opened on System in two trials. Waiting for No Signal
did not reset the highlight to Picture. Five Up presses reached
Input Settings, Timers, Network, Audio and Picture in order. The
original Audio image matched on both visits and Exit restored No Signal.
No menu value was changed. Use the current highlight when navigating.

A separate reading of **source type** said Cast on both Apps checks
and HDMI on all five return checks. This supplies independent evidence
even when the current input still names the previous port.

The [scoped check](../../home/src/inputs/overlay.rs) models this one
transition. Start from a verified HDMI-1 selection and an acknowledged
Cast request. Read the list, physical input, source type and list again,
twice. Require HDMI-1 and Cast in both readings. All four lists must match
the original with only the selection moved to Cast. Any changed field
or missing reading ends the check. The normal HDMI validation stays
strict. A successful source check grants no app identity.

In a separate guest, Lumo opened and closed Home, then submitted one
Cast request with launching disabled. All six pairs of readings passed.
The phone saw the Apps input with an empty current app. Home reopened
and OK requested HDMI-1 once. No simulated HDMI key helped the switch.
The HDMI-1 banner, fresh selection and No Signal screen agreed. Picture,
Audio and Exit worked after the presenter stopped. All three Home frames
matched and rollback restored the original manager and every disk sector.

Run `make test-home` and `make check-home-arm` with the public synthetic
fixtures to repeat the [positive and negative cases](../../home/tests/launch.rs).
The Settings comparison needs a separate stock guest. No physical TV,
streaming account or external app took part.

### Confirming what Home shows

The controller and Home can run in separate processes. A saved launch
reply would keep reporting the same app after Back. The [foreground
check](../../home/src/foreground.rs) asks the running Home instance
which page is visible. Two fresh platform readings surround that
request. The reply must carry its own request number and agree with
the source, catalog entry, page, focus and displayed revision.

The [launch tests](../../home/tests/launch.rs) found no identity before
presentation, Remote guide after the display receipt and no identity
after Back. A different request number, a changed input list, an
unexpected identity or a partial reply left the result unavailable.
Reading the foreground sent zero frame bytes and kept the screen
revision unchanged on the host and ARM.

### Remote guide in the stock guest

The replacement manager launched Lumo’s own **Remote guide** from an
empty HDMI-1 input. It used the existing app request and verified
the Apps source. The presenter received its launch from the manager.
The guest test supplied no canned launch, app identity or phone readback.

To repeat the sequence with a test catalog, open Home and exit, then
request the listed page. Hold the display receipt until its pixels
match. Read the current app before and after that receipt and once
more after dismissal. Use a separate boot for each row.

| Page and key | Screen after the key | Current app before receipt → after receipt → after key |
| --- | --- | --- |
| Remote guide → Back | Home with the guide tile selected | Empty → Remote guide → empty |
| Remote guide → Exit | Guide and Home both closed | Empty → Remote guide → empty |
| Signal info → Back | Home with Signal info selected | Empty → Signal info → empty |

Reopen Home and select HDMI-1. In each run eleven paired source checks,
the selected input, the No Signal screen and original Settings agreed.
The third run used a two-app catalog. Signal info showed no HDMI
timing while Apps was selected.

### Switching between local apps

Remote guide and Signal info share the Apps source. Checking the input
alone could leave the first app listed on the phone after the screen
changed. The guest manager asks the presenter to confirm each launch.

1. Start on empty HDMI-1. Request Remote guide and confirm the Apps
   source. Check the guide frame and acknowledge its presentation.
2. While the guide is visible, request Signal info. Recheck the source
   without sending another Cast selection. Read the current app before
   and after acknowledging the new frame.
3. Press Back. Check Home and the current app. Reopen Home, choose
   HDMI-1 and compare the banner, input list and No Signal screen.

The guest reported **empty → Remote guide → empty → Signal info →
empty**. All six Home frames and 17 paired source checks matched. The
original Settings panel still opened, moved to Audio and closed.
The guest restored its original services and disk. The public
`make check-home-phone-arm` test exercises the two launches with a
virtual phone and no stock software.

### Leaving an app from another control

The phone should stop showing Remote guide when someone selects HDMI,
even if the presenter still remembers the guide.

1. On empty HDMI-1, launch Remote guide through the paired API. Check
   the pixels, acknowledge the frame and verify the current app.
2. Select HDMI-1 with a separate virtual infrared command. After the
   handler runs, ask for the current app **before** updating Home.
3. Give Home the new input reading. Check the HDMI-1 title and No
   Signal screen, then reopen Home and compare the starting focus.

The app reading was empty before Home learned of the switch. All
five pairs of source checks agreed. The first and last Home frames
matched. Settings still opened, navigated to Audio and closed. The
guest restored its services and every disk sector. This measures a
fresh query. Unsolicited screen updates need their own test.

In a separate run, hold the display receipt after the guide has
drawn. Confirm the app is still empty, select HDMI-1 independently,
and query the app immediately before and after delivering the late
receipt. Both queries returned empty. The HDMI-1 title, original Home
focus, Settings and full disk check passed again. An earlier attempt
stopped before HDMI selection because the test still expected an
acknowledged frame. Its result is excluded.

Run `make test-home` to exercise [both orders](../../home/tests/launch.rs)
without stock files. It also checks a query that spans the switch.
That query is inconclusive. Once HDMI is established, the manager
must skip the presenter and report no local app.

External players, enrollment in the stock guest and persistent
installation still need separate tests.

### Signal information for Lumo Remote

Input selection and video timing can change independently. Read the
input before and after the display fields. The [Rust reader](../../home/src/signal.rs)
requires the same selection and list, an HDMI source and one recognized
resolution. A missing or ambiguous refresh rate or HDR mode leaves just
that field blank. Unrelated TV information stays out of the reply.

The [timing tests](../../home/tests/signal.rs) passed on the host and
emulated ARM. The existing Android reader interpreted the synthetic
1080p signal as 120 Hz SDR on both client versions. Fractional rates,
interlacing, missing video and a change of input during the read have
separate Rust tests. These checks use synthetic timing fields.

The [Signal info page](../../site/lumo-signal.png) and phone now use
the same validated observation. On HDMI-1, Home → Down → OK showed
1080p at 120 Hz in SDR. Changing the source format drew 4K UHD at
59.94 Hz in HDR10. A repeat produced no extra frame. Removing the
timing left “Video detected”. Removing the signal showed “No signal”.
Disconnecting the reader cleared the input and showed “Unknown”.
Back and Exit still worked. The [eight-frame check](../../home/lab.py)
uses no input switch, real phone or stock firmware.

The [Home reader](../../home/src/remote.rs) takes the information
reply between two fresh input lists. A changed list, even a rename
on another port, invalidates the reading. If timing is missing on a
stable selection, Home keeps the selected input and shows “Unknown”.
Only a separate indication of signal loss justifies “No signal”.

The first disconnected trial exposed a [response error](../../home/tests/fastcgi.rs).
With no timing to send, the web adapter discarded the empty reply
before the reader received it. It now permits an empty list for a
successful, bodyless GET of TV information. Other readbacks still
require complete entries. The existing authorization checks apply.

### Reading the audio meter

The phone reads the volume and mute state together. It reads the TV
speaker setting separately to choose an output. Returning a missing
mute flag as Off could show the wrong state. The [settings](../phone-api.md)
leave out a value that the TV did not give and preserve Auto as a distinct
speaker setting. A phone can set whole volume levels from 0 through 100.

Run `make check-home-remote` for the Android client and
`make check-home-phone-arm` for the two virtual transports.
The synthetic TV reports volume 80, mute On, speakers Auto and
volume display On. Compare the static and dynamic audio menus with
all four individual fields. Both clients decoded a muted level of
80. The pairing check denied a read without a grant. A volume number
was accepted once and refused with an outdated reading. Home kept its
selection throughout. Volume presses still belong to the platform.
A decoded value cannot establish how a speaker responds.

The disconnected stock guest used **mute Off**. With the replacement
manager on empty HDMI-1, read the static menu, the live menu and the
four live entries separately. Repeat after the seven Home frames and
six [Settings keys](#settings-through-the-phone-api). All 16 readings
agreed on volume 80, mute Off, speakers Auto and volume display On.
The original infrared controls and the full disk comparison passed.
This confirms readback at one saved setting. Auto leaves the actual
output unknown. The [volume keys](#volume-in-the-stock-guest) have a
comparison of their own. A second boot read the level and mute state from the
platform's separate audio service. All four groups of readings agreed
with the Settings menu run. Both boots restored the original disk.

## Stock firmware guest

The full guest needs private stock files. The comparison used the
M60-D1 profile 488, [emulator revision f9f66b0](https://github.com/Dragonswithin/lumo-tv-emulator/commit/f9f66b0879d3b8cdf40630ea79f58e0ea1ddb608),
the same saved service changes, one-step Settings and waiting storage
launcher. Both HDMI ports were empty. Each run started with an
isolated copy of the same installation.

| Guest case | What ran | Observed result |
| --- | --- | --- |
| Display control | Original API manager with local Home events. | Nine keys, seven visible frames and five distinct images. Both local pages and the return to HDMI-1 matched. |
| Replacement | Lumo handled the same events through the guest's local web server with the original manager absent. | One unpaired request was refused. Nine accepted keys produced the same seven frames. Startup and three subsequent health exchanges succeeded. |
| Source selection | The same replacement requested HDMI-5 and then HDMI-1. | One unpaired request was refused. Twelve accepted keys, twelve matching frames, two confirmed sources and six health responses after startup. |

The adapter speaks a bounded subset of the
[FastCGI protocol](https://fastcgi-archives.github.io/FastCGI_Specification.html)
and draws through a window built against the
[DirectFB 1.4.2 interface](https://github.com/djbclark/directfb-core-DirectFB/blob/1c43021d7f7664dfd5d5cc979ae5079a22d0f646/include/directfb.h).
The window accepts no direct input. The harness required two matching
display samples before advancing. A virtual infrared actuator issued
one HDMI key per matching request. The observed banner confirmed the
selection. The later No Signal frame confirmed signal state. The
[direct comparison](#direct-hdmi-switching) removes this actuator.

All three accepted runs returned to stock Settings on Picture, reached
Audio with Down and restored HDMI-1 with Exit. The storage identity
checks recorded 59, 62 and 58 startup samples respectively with no
missing sample or identity change. The watchdog, browser, input queue
and drawing checks passed. The emulator host verified the complete
installation and all disk sectors after undo.

Trials with a partially covered image, an early storage exit, a missing
runtime dependency or a repeated service start were excluded. The
accepted cases required visible pixels, correct library dependencies
and a real health exchange with the running replacement.

## Idle cost before opening Home

Measure the cost of keeping a manager available before the first key.
The control used the original manager. The second boot used the
read-only input version of the replacement, including the helper
that answers the platform's health checks. Home waited on the same
empty HDMI-1 screen in each boot. No phone sent requests in this
interval. Both original web servers stayed running.

| Manager and helpers | Guest seconds | CPU ms | Voluntary switches | Proportional memory, KiB | Private memory, KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock | 10.018 | 95.364 | 1,023 | 46,363 → 46,371 | 45,456 → 45,464 |
| Lumo | 10.022 | 0.544 | 6 | 625 → 625 | 568 → 568 |

Take eleven readings one guest second apart with the emulator clock
divisor set to four. Count CPU time only for threads with the same
identity throughout. One stock thread was excluded. Threads born
and reaped between samples can be missed. Sum the proportional set
size (PSS) and private pages at each endpoint. The [saved rows](../../examples/m60-guest-manager-idle.csv)
also contain the web servers, reported separately.

After each reading, repeat the same nine local Home presses. Both
boots matched seven frames and passed the original Settings, storage,
watchdog and full disk restoration checks.

The helper accounted for 417 of Lumo's 625 KiB and 0.508 ms of its
CPU time. Keep it in future comparisons. This was one short window
per build and the replacement covers a subset of the original API.
The figures establish a baseline for adding features. Power use,
longer idle periods and hardware performance remain unmeasured.

## Native input control

The earlier infrared comparison could not tell whether the new
manager could reach the platform directly. For the new check, keep
the same offline stock guest and use the input contract in
[08b0033](https://github.com/Dragonswithin/lumo-tv/commit/08b0033ee712e5670ed9c5c67c931b4b632eb936).
An independent ARM client talks to the guest web server. The Lumo
manager reads the platform twice around a separate current-input
reading. Any disagreement prevents a usable result.

Start on empty HDMI-1 with switching disabled. Read power, the
input list, the current input and the list again. Open Home, visit
Signal info and Remote guide, then repeat the four reads. Both
groups found power on, all five HDMI inputs available and HDMI-1
selected. The current-input version matched the two lists. Seven
frames and 62 startup storage checks passed. The original Settings
panel and the disk comparison passed after the walkthrough.

The first run grouped all rejected requests together. It failed
the API check. The repeat showed one rejected phone key and three
other denied local reads outside the phone sequence. No unpaired
key reached Home. The other callers' requirements remain open.

### When the platform reply is inconclusive

In two additional boots a single direct HDMI-5 request returned a
nonzero result. The first stopped immediately. The diagnostic run
also checked the visible title and requested a fresh input list.
Both identified HDMI-5. The new manager had reported an error even
though the input changed. The test sent the request once and the
guest disk was restored. Neither run completed the return trip.

The [public input test](../../home/tests/inputs.rs) reproduces the
decision with synthetic inputs. An uncertain command consumes its
version. Compare a fresh list and current source against the complete
starting list. The target can be confirmed only when the selection
alone changed. Keep the original source, a different selection and
missing or inconsistent evidence separate. Never send the command a
second time to discover what happened.

### Direct HDMI switching

The original platform reports a submission status separately from
the function return. Lumo now checks that status and waits for a fresh
selection before declaring success. The emulator used the same Home
program as the read test with the [versioned input logic](https://github.com/Dragonswithin/lumo-tv/commit/ec3dc81c06829c9f46c65b1a9b39d49f1ade9c88).
The original manager was absent. No infrared key switched inputs.

Start on HDMI-1. Press Home, Right four times and OK. Wait for the
HDMI-5 title and read the input list again. Check the signal separately.
Repeat with Home, Left four times and OK. Finish with a fresh list,
current input and second list. Check the original Settings controls
after Home closes. Restore the reference and compare the full disk.

Run twice from the same reference. On the second boot, connect the
virtual 1080p120 source to HDMI-1 after the first No Signal title.
Require the expected chart on the visible display as well as on
the receiver. A selected input can still be covered by a black layer.

| Sources | HDMI-5 | HDMI-1 on return | After Settings closed |
| --- | --- | --- | --- |
| Both empty | Selected, then No Signal | Selected, then No Signal | HDMI-1 No Signal |
| 1080p120 on HDMI-1, empty HDMI-5 | Selected, then No Signal | Selected, then visible chart | Chart visible again |

Each boot produced twelve paired presses, twelve matching frames
and one platform request per direction. The title and fresh list
agreed before signal confirmation. The Settings, storage, watchdog,
browser, drawing and disk checks passed. Each boot refused one
unpaired key. The two runs also refused 19 and five other local reads
respectively. Those callers still need a compatibility check. This
comparison did not measure audio or video from HDMI-5.

### Input and signal readback in the stock guest

A phone can read the correct HDMI number and still show stale details
from another source. Repeat the [two switches](#direct-hdmi-switching)
with a paired test client. Request TV information at the start and
again after each title and picture settle. Require the input lists and
current selection to agree before and after the four timing reads.
Keep the same Home program and change only the web adapter and reader.

With both inputs empty, the first test stopped when the web adapter
discarded the empty reply. The original disk was restored. After the
[response correction](https://github.com/Dragonswithin/lumo-tv/commit/677c458e1e53bcde0b66377fe4d61a677a778eaa),
all three replies contained zero timing fields. The separate No Signal
screens confirmed the absence of a picture. All twelve frames, both
switches, Settings and disk restoration passed.

On the second boot, connect 1080p120 after the first empty HDMI-1
title. The receiver and visible display both showed the source chart.
The guest API reported 1080p at 120 Hz in SDR on HDMI-1, no timing on
HDMI-5 and the original timing after the chart returned to HDMI-1.
The chart returned again after Settings. The same twelve frames,
service checks and full disk comparison passed. This measures the
guest API with a virtual source. It does not test the physical HDMI
port, sound or a real phone.

### Signal info on the stock guest display

The previous comparison checked the phone response. To test the screen
separately, route the guest's own input and timing readings to Home.
Leave the five expected source messages out of the test input. Compare
the resulting full frames against independently rendered references.

1. On HDMI-1 press Home, Down, OK, Back and Up. Press Right four times
   and OK to select HDMI-5.
2. On HDMI-5 press Home, Down, Left, OK, Back and Up. Press Left four
   times and OK to return to HDMI-1.
3. Check the restored picture before and after opening Settings.
   Repeat from a clean guest with the 1080p120 source on HDMI-1.

| Guest input | Signal info on HDMI-1 | Signal info on HDMI-5 | On return to HDMI-1 |
| --- | --- | --- | --- |
| Both empty | Unknown | Unknown | No Signal |
| Chart on HDMI-1 | 1080p120 SDR | Unknown | Chart visible |

Both runs delivered five source observations and matched all 21 presses
and frames. Unknown means no usable timing. The separate platform
screen confirmed No Signal on empty ports. Both runs passed the service
checks and restored all original disk sectors.

### Disconnect and reconnect on HDMI-1

A screen can clear its timing when the viewer changes inputs and
still hold a stale reading when the same device disconnects. Keep
HDMI-1 selected for the whole test. Use a virtual 1080p120 SDR chart.

1. Press Home, Down and OK. With Signal info open, disconnect the
   virtual source. Check that the receiver released the signal and
   the next reading clears the old mode. Press Exit.
2. Wait for No Signal. Reopen Signal info with the same three keys.
   Reconnect the source and verify receiver lock before the next read.
   Press Exit and check the chart. Open and dismiss Settings.

Signal info changed from 1080p120 SDR to Unknown on disconnect. It
reopened showing Unknown and returned to 1080p120 SDR on reconnect.
The underlying chart returned both on Exit and after Settings. All
eight frames, five guest observations, service checks and original
sectors matched. There was no input command. The fixture requested
readings after observing stable receiver states. This leaves the
automatic refresh policy and the physical cable delay unmeasured.

### Interrupted switches in the public test

An input command can succeed even if the reply arrives late. The
[offscreen test](../../home/lab.py) requests HDMI-2 from HDMI-1.
In one run the input feed stops. Exit closes Home and a new read
finds HDMI-2. In the other, an independent selection of HDMI-3 closes
Home immediately. Both ignore a late acknowledgment and a late
HDMI-2 result. On reopening, Home highlights the last independent
reading. The two runs added nine matching frames on ARM.

### Interrupted switches on the stock guest

A delayed reply can leave Home highlighting the wrong input or make
it send the same command twice. Use the [two empty ports](#signal-info-on-the-stock-guest-display)
and change one event at a time. Keep the input list, title and full
display checks independent.

| Change to the test | Expected behavior | Observed result |
| --- | --- | --- |
| Drop the feed after the first HDMI-5 request succeeds, before Home receives the reply. Press Exit and deliver that reply after the fresh reading. | Show the lost connection, accept the independent reading and ignore the late reply. | Home showed the warning, then followed HDMI-5 and returned to HDMI-1. Each direction took one request. All 22 frames matched. |
| Select HDMI-2 in Home. Before submission, use virtual IR to select HDMI-5. Repeat with HDMI-4 and HDMI-1. | Both independent changes win. Neither pending request reaches the platform. | The titles and fresh readings agreed on HDMI-5 and HDMI-1. Both late replies were ignored. Lumo sent no source command. All 15 frames matched. |

Each trial received five independent source readings. The original
Settings panel opened and closed, the service checks passed and all
original sectors matched after undo. The feed loss was injected within
the guest. A physical network outage was outside this comparison.

### Local requests while switching

Repeat the empty-input trial while counting only the category of each
refused read. Keep the same access checks. This separates unsupported
background requests from missed phone keys without collecting payloads.
Two runs counted 19 refusals each. The second split several categories.

| Phase | Refused reads in the second run |
| --- | --- |
| Startup | Six system information, two device state and one each for language, other system settings, another menu, power, setup, preferences and pairing |
| Two HDMI changes | One pairing request per change |
| Final Settings check | Two pairing requests |

No Bluetooth category appeared. All twelve phone presses, twelve frames,
source readbacks, Settings and disk restoration passed. The counts do
not identify the callers or establish that refusing them is harmless.
Keep the authentication checks in place.

## Settings through the phone API

Home and Settings both need Down, Up, Back and Exit. The same
button must reach the right program. The guest comparison first
exercised Home and closed its window. With the original API manager
absent, an ARM client then sent ordinary Lumo Remote requests through
the guest web server. The platform had to report that no update was
running before each press. Switching inputs was disabled in this run.

| Request after Home closed | Required screen | Result |
| --- | --- | --- |
| Menu | Picture | Matched |
| Down | Audio | Matched |
| Up | Picture | Matched |
| Exit | HDMI-1 with no signal | Matched |
| Menu | Picture | Matched |
| Back | HDMI-1 with no signal | Matched |

The initial run stopped on Menu because Lumo mistook a function
return for the status the stock application receives. The corrected
adapter checked the application status separately and the observer
matched every settled frame against the original. Deliberate waits
between presses make this an ordering test. No setting was edited.

The independent infrared Menu, Down and Exit sequence still worked
after the phone sequence. Power and source readings matched before
and after. All 84 startup storage checks, the service checks and the
complete disk comparison passed. Three local reads outside the phone
sequence were denied. This is a fixed exercise with a test identity.
General focus routing and control by a paired physical phone remain open.

## Volume in the stock guest

**Fixed in the guest on December 22.** All 13 controls now match the
original manager. Nothing changed on a TV.

**What went wrong.** With Lumo's manager the platform accepted every
volume key, but no volume bar appeared and the level stayed at 80.

**Why.** The TV gives these keys to its browser first, because an
invisible page of the stock software may use them. The original manager
tells the browser at every start where that page is. Lumo's manager did
not. The browser waited for a page that could not start, and kept the
key. The load of the PC and the phone's path had nothing to do with it.
[Remote keys](../apps/browser-stacks.md#remote-keys) describes the way.

**What changed.** Lumo does not need the page. When its manager starts,
it [turns the page off](../../home/src/browser.rs) in the TV's list of
what it can do. The browser then hands the keys back at once. Only this
one entry changes, and no other stock program writes that list.

**What is missing now.** The page also shows messages over the picture,
such as a lost network or a Bluetooth remote with a low battery. With
Lumo's manager [they no longer appear](../apps/browser-stacks.md#remote-keys).
Lumo needs its own.

Compare the managers with the same saved settings, one-step Settings
panel, waiting storage launcher and HDMI-1 chart. Send one virtual
infrared key at a time. Require the speaker icon and the complete volume
bar before the next key. Counters in the emulator show which programs a
key has reached. The times are those of the guest's own clock.

| Manager | From the key to the volume bar | [13-key control](settings.md#volume-mute-and-back-from-a-submenu) |
| --- | --- | --- |
| Original | 3.1 to 3.4 seconds. The browser first had to start its page. | Passed |
| Lumo before | No bar within six seconds, nor within sixteen in a separate check. The key stayed in the browser. | Stopped at the first key |
| Lumo now | 0.4 to 0.9 seconds. The browser started no page. | Passed |
| Original again, on the same virtual TV | 3.1 to 3.3 seconds. The browser started its page again. | Passed |

A pass means the levels 79, 80, muted 80, 81 and 80, both Back presses,
all nine screen fingerprints and the return to video.

**From the phone.** The virtual phone sent the same five volume and mute
keys through the guest's web server after Home had closed. The bar and
the TV's own reading agreed every time. Home, Signal info, Remote guide,
the original Settings and the return to video passed in the same run.

**Input list.** The Input key takes the same way, so the last two rows of
the table include it. The list opened with HDMI-1 first, after 0.8 seconds
with Lumo's manager and 3.5 with the original. The pictures were identical.

**While the browser runs.** In these starts the list changed before the
browser was up. In a separate start it changed only after the browser had
already started its page. The next key still came back at once, and all
13 controls passed. So this change needs no restart of the TV.

**Going back needs no step of its own.** The original manager writes the
whole list again when it starts. Afterwards the list had the same bytes
as before and the browser used its page again.

The guest has no network, so the original page cannot stay open there.
A TV with a network may not show the original's delay. These comparisons
measure service behavior and screen output. Audible sound and external
receivers remain unverified.

## Rollback in the running guest

A failed Home screen cannot be responsible for bringing the
previous app back. A new boot could also hide a failed rollback.

The control and replacement used the same offline installation on
empty HDMI-1. A supervisor separate from Home ran two scheduled stops
and starts of the API service in one boot. Only the middle interval
changed. In the replacement trials the supervisor temporarily mounted
one executable over the manager's name. It removed the mount and
verified the original file identity before starting the last interval.
The original system filesystem remained read-only.

| Middle interval | Process samples | Startup storage samples | Result |
| --- | ---: | ---: | --- |
| Original manager again | 183 | 187 | Original power readback in all three intervals. |
| Lumo manager, Home deliberately exits before drawing | 183 | 186 | Lumo answered three health requests after startup. The original manager answered again after rollback. |
| Lumo manager, normal Home session | 204 | 192 | Nine accepted keys produced seven matching frames. The original manager answered again after rollback. |
| Lumo manager, display stops reading the first frame | 212 | 196 | The API still answered. The supervisor stopped the stuck Home process and restored the original manager. |
| Same normal session, signed manager package | 206 | 196 | The guest rejected a truncated package, verified and ran the complete one, then restored the original program byte for byte. |
| Signed manager read from [virtual USB](../install.md#usb-delivery-in-the-running-guest) after startup | 195 | 234 | Both health replies, all seven Home frames, original power readback and Settings passed. The drive received no writes. |
| Same USB trial with an isolated layout preference | 195 | 235 | The migrated preference matched after Home closed. Undo restored its earlier contents before the original manager restarted. A second undo preserved them. The original disk matched in full. |
| Request undo with Home closed | 176 | 230 | The supervisor rejected the stale request, accepted the current request and restored both the manager and the test preference. |
| Let the trial expire with Home closed | 210 | 239 | The supervisor rejected the stale request and restored both items after the five-second guest deadline. |
| Request undo again, decided by the public receiver | 186 | 243 | The [ARM receiver](../../home/package/src/bin/lumo-lab-undo.rs) refused the stale request and one addressed to Home, recorded the current request and refused a duplicate. The supervisor acted only on that record and restored both items. |
| Request undo from a fresh root SSH login | 269 | 257 | Seven separate logins used the stock SSH server. The TV refused another key, a stale trial, a request for Home and a duplicate. It recorded the current request and restored the manager. All 58 saved entries matched. |
| Block that login during the trial | 367 | 290 | The login was refused, so no request arrived. The trial expired and the original manager returned. The next login worked and all 58 saved entries matched. |
| Approve the trial from a new root SSH login | 482 | 323 | Nine logins. An approval over a connection from before the change was refused. A new login's approval was recorded once, and Lumo stayed in place 20 wall seconds past the deadline. An undo from another login then restored the manager. All 58 saved entries matched. |
| Block the owner's login and use Lumo's [backup login](../../home/fallback/README.md) | 485 | 324 | Nine logins. The owner's own server refused their key during the trial. The backup server refused another key and a stale approval, then carried an approval and an undo. Both servers accepted the owner again afterwards. All 58 saved entries matched. |

For the two owner request runs, close Home after the same nine keys and seven
matching frames. Keep the Lumo service running and verify the active
test preference. Send the previous trial's undo request through a private
emulator console. In the first run only, follow it with the current
request. From the start of the decision window, undo began after
0.20 wall seconds with the current request and 20.07 wall seconds
without it at clock divisor four. Both runs verified the original
manager, preference, power reading, Settings and entire disk. Starting
undo and completing it are separate observations.

In the receiver run, the supervisor first wrote the Control role and
trial number to a private mode-0700 directory. It then passed each
console request unchanged to the public receiver, once per request,
as an SSH session would. Each request took 0.21–0.23 wall seconds,
including process start. A repeat of the console-request run on the
same day served as its control. Both read the drive 32 times and
wrote nothing, and both passed every guest check. The console still
stands in for an authenticated channel.

The last four runs replace it with SSH. The guest has no network, so
the encrypted bytes of each login cross the emulator console. A real
OpenSSH client on the PC talks to the stock SSH server in the guest.
Its access was set up before the trial and stands for the access an
owner already has. Lumo did not change it. Each login took about two
wall seconds.

Before these trials the original manager paired a synthetic phone
through its own API. The supervisor then compared bytes, owner and mode
for 58 entries in the manager's saved data at four points. Nothing
changed. The restored manager still accepted that phone and refused an
unknown one. Nothing wrote to those files while Lumo ran, and the
comparison leaves out timestamps.

The stalled display consumed only the first 1,024 bytes. The UI stayed
alive without making progress for four guest seconds. It took 16.03
wall seconds for the supervisor to stop and collect that process at
clock divisor four. A successful API request alone would have missed
the frozen picture.

Check the service identities before, between and after the two stops.
The original UI, browser and Cast processes must stay present. Verify
the power readback before and after, then open Settings, reach Audio
and return to HDMI-1. Each accepted run also passed the watchdog,
graphics, empty input queue and complete disk comparison.

One screen trial briefly showed an extra browser process before the
replacement was mounted. It failed the continuity check. A separate
trial stopped before the UI ran. Neither contributes a result.
These checks cover a running emulator with a temporary substitution.
They do not establish rollback of a persistent installation on hardware.

## Remaining work

[One manager](../../home/service/README.md) now does what the lab programs on
this page did separately. Answer [what streaming apps and the TV itself ask](../roadmap.md#what-the-tv-asks-of-the-manager),
and add a page for the TV's terms for apps. Then verify app visibility and
playback, and let one [installer](../install.md) deliver and undo the whole
manager with its settings.
