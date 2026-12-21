# Settings and HDMI

Can the Settings panel open faster while keeping the selected source
visible? Compare the same input and service builds, and check the
picture after dismissal. A clear menu layer alone cannot tell us
whether the viewer showed the source.

The [input manager comparison](changes/manager.md#stock-guest-comparison)
checks port selection separately. The five empty-socket titles
identified the requested destinations. Only an independently visible
source can establish that video returned. A [separate guest check](changes/manager.md#returning-to-a-live-test-pattern)
verified a 1080p120 chart on HDMI-1 after selecting empty HDMI-5 and
returning. This does not establish active video on HDMI-5.

## Results with an active signal

These are **emulator wall milliseconds** for a stock M60-D1 guest on
11.0.120.1-1. Each pair used the same saved storage and SmartCast
service builds, 1080p120 RGB and clock divisor four. Only the Settings
panel transition changed. Each row represents a single boot.

| Source | Panel | First Picture | Median next three | Median of four dismissals |
| --- | --- | ---: | ---: | ---: |
| HDMI-1 | Original | 2,803 | 1,852 | 1,191 |
| HDMI-1 | Shorter | 2,081 | 1,077 | 436.5 |
| HDMI-5 | Original | 2,555 | 1,728 | 1,091.5 |
| HDMI-5 | Shorter | 1,725 | 1,093 | 402 |

Opening ends at the first complete Picture menu frame. Dismissal ends
when the primary menu layer clears. Exit and Back alternate. These
figures are affected by host scheduling and sample timing. Dividing by
four does not yield physical TV latency.

- **HDMI-1.** The same input chart was visible before Settings and
  after all four dismissals in each run. Median reopening time fell
  41.8%. A later [HDMI-5 pair](#revisiting-hdmi-5) also returned
  to video after every dismissal.
- **HDMI-5.** Median reopening time fell 36.7%. The receiver supplied
  the chart, but the viewer selected a black overlay before and after
  Settings in both runs. A faster clear cannot establish successful
  return to video. The overlay was present before the first Menu press
  on both boots.

Run `make review` to reproduce the comparison from the
[saved measurements](../examples/settings.csv). A hold in the report
means the timing is available and the visual result is incomplete.
Four separate boots failed their service checks before the first
keypress. All were excluded. See the [storage record](changes/storage.md)
for those boots and the [connection-order check](#selecting-hdmi-5-before-attaching-the-source)
for a separate graphics exclusion.

## Navigation and idle time

Down from Picture to Audio took 509 and 514 ms on HDMI-1, and 386
and 392 ms on HDMI-5, with the original and shorter panels respectively.
Each boot measured one such key press after the panel opened. There is
no evidence here that moving between rows got faster.

On HDMI-5, mean idle UI thread CPU time rose from 9.74 to 18.44 ms per
five guest seconds. The two boots already differed before the first
Menu press (10.93 and 15.10 ms). HDMI-1 means went from 20.05 to
18.18 ms. Each mean covers nine idle windows on one boot.

## HDMI-5 in reverse order

The [second pair](../examples/hdmi5-repeat.csv), `video5b current`,
ran on emulator `f9f66b0` with the shorter panel first. Median reopening fell from
1,808 to 1,047 ms, a 42.1% decrease. The primary layer cleared in
1,233 and 392.5 ms respectively. The opaque black overlay was present
before and after the menu on both boots. Mean idle UI CPU went from
19.13 to 11.93 ms, the opposite direction to the earlier pair. A
persistent CPU cost cannot be attributed to the transition.

The earlier active pairs used emulator `9a29d9e`. Compare only within
a matched pair. A later input-state run showed a chart on connection
and wake, then black on reconnection. It also reported an early
storage exit. That run is a lead for a new test, outside the measured
comparisons.

## Empty input

A separate [HDMI-1 pair](../examples/empty-settings.csv) with the
same service builds had no attached source. Median reopening fell
from 1,699 to 918 ms. Dismissal ended at the complete No Signal
title. Its median fell from 2,233.5 to 1,661 ms, with wide variation
across presses. This check
does not measure a return to live video.

## Reaching Audio quickly

These [Menu and Down checks](../examples/quick-audio.csv) measured time
from queuing Menu to the first complete Audio frame. The guest handled
Menu and finished its IR transmission before the harness queued Down.
It did not wait for Picture to settle. Each Down needed its own
transmission and handler. Up then had to show Picture.

| HDMI-1 signal | Panel | First trip | Next three trips | Median repeat |
| --- | --- | ---: | --- | ---: |
| Empty | Original | 2,614 | 1,746 / 1,726 / 1,621 | 1,726 |
| Empty | Shorter | 2,688 | 1,511 / 1,451 / 1,516 | 1,511 |
| 1080p120 | Original | 2,856 | 1,865 / 1,793 / 1,828 | 1,828 |
| 1080p120 | Shorter | 2,208 | 1,525 / 1,510 / 1,441 | 1,510 |

All figures are host wall milliseconds. Both pairs kept the two saved
services. Each cell comes from a single boot of that panel and input.

- **Empty HDMI-1** on `9a29d9e`. The first trip took 74 ms longer.
  The repeat median fell 12.5%. All eight visits returned to No Signal
  with Exit.
- **Active HDMI-1** on `f9f66b0`. The source was connected after the
  first title. The first trip took 648 ms less and the repeat median
  fell by 318 ms (17.4%). The time between queuing Menu and Down ranged
  from 1,011 to 1,065 ms across both panels. All 16 inputs per boot
  were confirmed. The viewer showed the chart before the first Menu and
  after Exit, Back, Exit and Back on each boot.

The tests used different builds and dismissal orders. Compare panels
within a pair only. Reaching Audio early overlaps some of the opening
motion. The 41.8% reduction for reopening to Picture does not predict
the time saved by a viewer pressing Down immediately.

### Reference after the launcher change

With one-step Settings and the waiting storage launcher present,
the [four active HDMI-1 trips](../examples/m60-rapid.csv)
took 1,823, 1,446, 1,434 and 1,540 host wall ms to reach Audio.
The gap before Down was 1,023, 1,021, 1,022 and 1,028 ms.
The guest handled all 16 keys. Up restored Picture each time
and the source chart returned after both Exit and Back. The
repeat median of 1,446 ms is the reference for the
[new rapid comparisons](build.md#can-a-quick-down-reach-audio).
Comparing it to an earlier panel trial would change the starting
files and the display setup at the same time.

## Why the HDMI-5 preview went black

One more boot used the original Settings resource, current services
and emulator `f9f66b0`. After the empty HDMI-1 title, the harness
attached the same 1080p120 RGB chart to HDMI-1 and HDMI-5. At each
stop, two stable readings had to agree. The active receiver was
advancing at 120 Hz with the expected chart throughout these readings.

| Stop | Secondary pixels | Completed overlay switches | What the viewer showed |
| --- | --- | ---: | --- |
| HDMI-1 first | Transparent | 2 | Source chart |
| Switch to HDMI-5 | Opaque black | 2 | Black overlay |
| Open Settings | Opaque black | 2 | Picture menu |
| Exit Settings | Opaque black | 2 | Black overlay |
| Switch back to HDMI-1 | Transparent | 3 | Source chart |

The overlay slot, acknowledged buffer address and display descriptor
were identical at all five stops. The pixels changed on the switch to
HDMI-5 without an increase in the completed switch count. They stayed
identical through Menu and Exit. Returning to HDMI-1 made them
transparent again. Checking only the address or the switch count
would have missed the first change.

The black picture already existed before Menu with the original
panel. The diagnostic viewer checks the primary layer, then the
overlay, and only falls back to the source when neither covers it.
The overlay can be redrawn in place. The emulator records buffer
switches without an independent indication of whether the mixer
enabled that layer. This result is specific to the diagnostic viewer.
The interactive renderer and the physical panel need separate
evidence. Treating every black surface as transparent could expose
video during an intentional blank screen, so the viewer was left intact.

## Selecting HDMI-5 before attaching the source

In the [third HDMI-5 pair](../examples/hdmi5-repeat.csv),
`video5late current`, the stock panel ran first. Both guests selected
an empty HDMI-5 and waited for the full No Signal title on that port.
The virtual 1080p120 chart was connected immediately afterward. Both
boots used the same two saved services, `f9f66b0` and clock divisor four.

| Host wall milliseconds | Original | Shorter |
| --- | ---: | ---: |
| First Picture frame | 2,788 | 1,483 |
| Next three | 1,827 / 1,850 / 1,900 | 1,077 / 1,231 / 1,070 |
| Median repeat | 1,850 | 1,077 |
| Median to clear the menu layer | 1,227 | 434 |

Reopening was 41.8% quicker. The receiver had the chart, but the
diagnostic viewer showed an opaque black overlay before Menu and
after all four dismissals on each boot. The two accepted boots passed
the service, drawing and restoration checks. This is evidence for the
menu timings only. Selecting the empty port first was insufficient
to restore a visible picture in this sequence.

### Waiting after the title

A separate original-panel control on the same build connected the
chart 32.08 wall seconds after the stable empty HDMI-5 title. That is
8.02 nominal guest seconds. All 35 startup storage readings agreed,
none was missed and the installation verified after restoration.
The receiver had the chart, but the preview was black before Menu and
after all four dismissals. The median reopen time was 1,790 ms.
There was no matching shorter-panel boot in this condition. Keep this
control outside the paired comparisons. Waiting by itself did not
resolve the black preview.

### Excluded boots

The first original-panel boot reached every requested screen but
failed its drawing check. It reported a display synchronization
warning at 44.72 wall seconds and a distinct graphics timeout at
89.62 seconds. Only the latter invalidates this measurement. It
preceded the initial HDMI-1 title at 115.81 seconds, all keys and
the source connection. The installation verified after cleanup.
The run contributes no timing or visibility evidence.

The first attempt at the delayed control reported a
[storage exit](changes/storage.md#exclusions-and-cost) 20.58 wall
seconds after daemon entry, before any key or source. That attempt
provides no evidence about the effect of a delay. The successful
control above used a fresh guest.

## Remembering HDMI-5 across standby

Two disconnected guests selected empty HDMI-5 and entered standby.
Each then used its own virtual disk with fresh CPUs and memory.
The source was present before input selection. Both started on
HDMI-5 without an input key. **Neither established video.**

| SmartCast launch | HDMI-5 title appeared | Result by 325 wall seconds |
| --- | ---: | --- |
| Installed version | 79.667 s | No complete receiver and display match |
| Final shell replaced by server | 82.445 s | Source configured, no sampled signal or receiver clock |

The second attempt added a passive receiver check. A viewer choosing
an old black surface cannot by itself account for a missing receiver
clock. These attempts provide no timing comparison or evidence of a
fault on the physical TV. Each guest restored its whole installation.

In a separate attempt the source arrived eight nominal guest seconds
after the saved title. There was still no confirmed video at the start
of the observer's measurement. The comparison was discarded.

The [signal history comparison](build.md#hdmi-5-and-signal-history)
then tried a trip to empty HDMI-1 and back to HDMI-5. The title on
the saved input appeared at 75.074 wall seconds. Both selections
were acknowledged. The virtual cable supplied video at 254.191 s,
but the converter had no clock or sampled signal by 470 s. This
attempt was excluded. An empty-input control stopped before it
could produce a valid pair. All affected disks were verified on
restoration. No guest video timings came from these attempts.

The [live observations](changes/observations.md#measured-on-the-tv)
used an already active HDMI-5 picture. No power cycle or change of
input was needed. The observations do not test a return from standby.

## Revisiting HDMI-5

In a fourth [matched pair](../examples/hdmi5-repeat.csv), the guest
started on empty HDMI-1, selected empty HDMI-5, returned to HDMI-1
and selected HDMI-5 again. The 1080p120 source connected eight guest
seconds after the second HDMI-5 title. Both boots used the two saved
services and emulator `f9f66b0`. **Both showed the chart before Menu
and after every Exit and Back.**

| Panel | First opening | Next three openings | Median repeat | Median to clear |
| --- | ---: | --- | ---: | ---: |
| Original | 2,285 | 1,874 / 1,885 / 2,005 | 1,885 | 1,228 |
| Shorter | 2,133 | 1,125 / 1,085 / 1,080 | 1,085 | 487 |

All entries are emulator wall milliseconds. Reopening took 800 ms
less at the median (42.4%). The 741 ms reduction in time to clear
measures the primary layer. The subsequent chart check verifies
the picture at that stop. It cannot time the first visible frame.

An original-panel control connected the source after only one
selection, 362.86 seconds into the boot. That was within 70 ms of
the original second-visit run. The preview stayed black. Elapsed
time alone did not explain the result. Port history and time spent
on each input varied. This is no guarantee that switching inputs
will restore a physical picture.

The diagnostic feed briefly selected the chart during a Picture hold
on both second-visit runs. A missing stable read of the primary layer
can look the same as a transparent panel in this viewer. The check
establishes settled frames only. An earlier shorter-panel attempt
failed an intermediate host check. A separate time-matched control
failed full-frame and timing checks. Neither contributes results.

Select `video5return current` in the [offline report](build.md#compare-settings)
to keep these measurements separate from the black-preview runs.

See [remote behavior](remote.md), [playback](playback.md) and the
[measurement format](build.md#compare-settings). No hardware test is
needed to reproduce the saved comparison.
