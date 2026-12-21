# Settings transition

**Change 1 is installed and visibly confirmed on one M60-D1.**
On HDMI-5, the Settings panel moved through five positions before
the restart. Afterward it appeared at full width on all three
[recorded openings](#camera-check-after-restart). Exit and Back
both restored the picture. In a [separate timed check](#one-timed-opening)
the camera first saw all five sampled strips past halfway 573–630 ms
after the PC started the Menu request.

## What changes

Only the native Settings background resource `AHomeBackgroundH.bin`
changes. Four timing values move the transition to its final position
and opacity on the first step. The original file and candidate are
each 608 bytes. Keep all menu items, focus handling, other animations
and the two installed service fixes intact. Changing global animation
mode previously lost the No Signal screen in the emulator.

## What to compare

| Check | Conditions and observable result |
| --- | --- |
| Open Settings | Measure the first exact Picture frame after Menu. Keep the first opening separate from the median of three repeats. |
| Reach Audio quickly | Queue Down as soon as Menu is handled and its infrared frame completes. Require a new handler entry, separate transmission and the complete Audio frame. |
| Navigate each row | Traverse Picture through User Manual and back, dismiss, reopen, select Audio and dismiss again. Compare every settled frame with the control. |
| Close on video | Confirm the selected route, advancing 120 Hz source, clear menu layer and the actual chart chosen by the viewer. Record Exit and Back separately. |
| Close with no source | Confirm the complete No Signal title. This tests a different result from a return to video. |
| Check side effects | Require normal service health, a drained display queue and a later watchdog request. Verify that the volume and mute controls still respond. |

The [HDMI results](../hdmi.md) distinguish key timing, idle CPU time and
the visible preview. Run `make review` to reproduce the two initial
active-input comparisons. All elapsed times are host wall milliseconds
from a stock guest at clock divisor four. One boot per variant provides
a screening result. It does not predict physical TV latency.

## What we know

- Active HDMI-1, 1080p120. Reopening fell from 1,852 to 1,077 ms. The
  chart returned after all four dismissals on each boot. A separate
  [rapid navigation pair](../hdmi.md#reaching-audio-quickly) reached
  Audio in 2,856 and 2,208 ms on first use. Its repeat median dropped
  from 1,828 to 1,510 ms (17.4%). All eight returns showed the chart.
  Two of the original panel's 50 startup storage readings were
  unavailable. All 50 were readable on the shorter panel. No identity
  change or storage exit was observed in those two timing boots.
  [Separate early exits](storage.md#exclusions-and-cost) are excluded.
- Active HDMI-5, 1080p120. Reopening fell from 1,728 to 1,093 ms.
  On a separate build with run order reversed, the two medians were
  1,808 and 1,047 ms. A third pair
  [selected HDMI-5 before attaching the chart](../hdmi.md#selecting-hdmi-5-before-attaching-the-source).
  Its medians were 1,850 and 1,077 ms. All six single-visit boots had an
  opaque black overlay before and after the menu. A separate
  [delayed control](../hdmi.md#waiting-after-the-title) also stayed
  black. A fourth pair [revisited the empty port](../hdmi.md#revisiting-hdmi-5)
  before connecting video. Reopening fell from 1,885 to 1,085 ms.
  The chart was visible after all four dismissals on each boot.
  Keep the timing pairs separate.
- Empty HDMI-1. Reopening fell from 1,699 to 918 ms. In a separate
  immediate Menu/Down comparison the first trip to Audio took 74 ms
  longer. The next three improved by 12.5% at the median.

## All seven rows

On emulator `f9f66b0` with harness `bc5d7e7`, the original panel
and the shorter panel passed **17 infrared inputs and 18 complete
screen checks each**. These two boots used the **original services**
and an empty HDMI-1. Keep them separate from the timing pairs with
the two saved service fixes.

Menu opened Picture. Six Down presses reached Audio, Network, Timers,
Input Settings, System and User Manual in order. Six Up presses went
back through the rows. Exit restored No Signal. Menu, Down and Exit
returned to the same title from Audio.

All 18 settled frames matched the reference, including the starting
title and both returns. Each boot recorded two final browser memory
samples, an empty display queue and a later watchdog request. The
disposable installation was restored and checked sector by sector.
This comparison covers row order and final appearance. It says nothing
about motion between those frames or the contents of each submenu.

## Volume, mute and Back from a submenu

With both saved service builds and active HDMI-1, the original panel and
the accepted shorter-panel run handled the same 13 inputs. Their nine
settled menu and title frames matched. Back from the HDMI-1 input list
restored focus to Input Settings. Back again restored the chart. Both
runs ended at an unmuted 80 after showing 79, 80, 80 muted and 81.
The speaker icon and bar establish the displayed state only.

The control had 88 successful service readings over 178.580 wall
seconds. The shorter panel had 87 over 176.118 seconds. Both kept the
same storage and SmartCast identities throughout those windows, with no
missed readings. A [separate attempt](storage.md#exclusions-and-cost)
failed the storage check before the first key and was discarded. The
successful retry does not resolve that earlier failure.

## Checks for the first deployment

The working reference uses the saved storage daemon, SmartCast
manager, System form and three language files. The PC reconstructed
those six files from the matching firmware or verified backups.
Their checksums agreed with the running TV. The matching UI program,
animation library, resource index, shell and file utilities were also
checked. A direct read of the 608-byte original matched the firmware
byte for byte. Private application files stay outside this project.

The separate deployment rehearsal runs the release's ARM shell and
file tools in an isolated PC directory. It substitutes a mount record
for the real system mount. All 37 cases passed. These include normal
installation and reversal, refusal of the wrong file, link or mode,
a truncated transfer, corrupted bytes, failed writes, signals around
the rename and a retry of the read-only transition. Every case checked
the file, metadata, remaining directory entries and final mount record.
None exercises a physical power interruption.

The first saved-input attempt with the shorter panel stopped before
any key. The original launcher reported a storage exit 20.20 wall
seconds after startup of the service. Only one of ten identity checks
found a matching pair. The system and card were restored. This is a
separate exclusion from the [four earlier reports](storage.md#exclusions-and-cost).
The launcher stayed unchanged throughout the Settings rollout.

### Matching the current menu

The earlier seven-row test used the original System help. The owner's
menu already omits “Check for updates.” On a saved HDMI-1 checkpoint,
that edit accounted for all 8,405 differing pixels, confined to the
System footer. The other six rows and No Signal matched exactly. Both
guests used the saved storage and SmartCast services.

Fresh setup also generates a four-digit suffix in the display name.
An initial run completed navigation but failed a direct comparison to
the older title hashes. We repeated it with full screen captures. The
new check takes the digits from the Picture row and requires the same
substitution on every menu row in both directions. It checks every
other pixel, including the owner's System help, and the complete
No Signal screen. Neither the name nor the help was edited to fit
the reference.

### Result on the working menu

**All 28 frames matched pixel for pixel** in the fresh comparison.
That includes ten setup pages and all 18 stops from No Signal through
the two exits. The name was identical across these two boots. No
pixels were excluded. The difference in the four digits was between
fresh setup and the older saved checkpoint only.

| Fresh guest | Keys received | Startup storage readings | Display commands completed | Watchdog requests |
| --- | ---: | ---: | ---: | ---: |
| Original transition | 27 | 33 of 33 | 805 of 805 | 18 |
| One step | 27 | 32 of 32 | 805 of 805 | 18 |

Both returned to an empty display queue, kept the observed service
identities and restored the disposable disk sector by sector. The
emulator reported the same display synchronization and uninitialized
update service warnings on both boots. Neither triggered a drawing
failure. These checks cover the settled screens and control sequence.
They did not measure opening speed.

## Does the running menu pick up a new file?

Two additional emulator boots used the same saved empty HDMI-1
checkpoint, the six baseline files above and a temporary test helper.
Each boot opened Settings three times, closing with Exit, Back and
Exit. After the first return to No Signal, the helper placed a copy
of the one-step file over the resource path inside the guest. Both
checks read that path through the UI process's own filesystem view.
The running UI and its two observed threads kept their identities.

| File at startup | Open / close before substitution | First reopen / close | Second reopen / close |
| --- | ---: | ---: | ---: |
| Original | 4 / 7 | 4 / 7 | 4 / 7 |
| One step | 0 / 3 | 0 / 3 | 0 / 3 |

These are primary display buffer switches. A zero means the display
updated in place. Both boots reached all seven exact screens, drained
613 of 613 display commands and passed the watchdog check. The harness
restored both disks. The original run had 35 successful startup storage
readings and one unavailable reading. The one-step run had 29 of 29.
Neither reported a storage exit or a change of identity.

The running guest kept the original behavior even though a fresh
lookup returned the replacement. The fresh guest showed the shorter
transition from the start. This supports reuse of a loaded resource.
It does not identify the object that retained it. The guest used a
temporary file mount and the TV used a rename. The helper never ran
on the physical TV.

## Physical installation

The [PC file builder](../reproduce.md#1-settings) reproduces the
four-byte edit from an exact local copy.

On December 20, 2026 the owner chose a persistent install. A private
backup preserves the exact original file and its metadata. The only
replacement was the 608-byte Settings resource. Four bytes changed
from 5 to 1. A fresh read matched the tested file byte for byte.
The original ownership, permissions, link count and modification time
were retained. The system mount was read-only again, the staging
directory was gone and the eleven related files matched their earlier
checksums. The UI, app manager, SmartCast and storage processes kept
their identities throughout installation. The restart came later.

### Camera check on HDMI-5

The owner aimed an Android phone at the physical M60-D1. HDMI-5 was
active at 1080p120. A temporary app provided rear-camera frames over
the local debugging connection. The paired PC remote sent ordinary
menu keys. The app requested only camera access. It was removed after
each session and the temporary captures were deleted. No sound was
recorded.

| Observed opening | Visible panel positions | First visible step to settled edge |
| --- | ---: | ---: |
| First captured | 5 | 200 ms |
| Second | 5 | 233 ms |
| Third | 5 | 200 ms |

The camera sampled about 30 frames per second. The interval starts
at the first detectable movement of the panel edge. It excludes the
wait between sending Menu and seeing movement. Allow roughly one
frame of uncertainty. These intervals cannot be compared to the
emulator's key-to-Picture wall times. There was no matched physical
recording before installation.

Settings opened on Audio. Down selected Network and Up returned to
Audio. Back dismissed the panel on both attempts. The
[paired Exit command](../remote.md#exit-on-the-m60-d1) needed a
different code to dismiss the same panel. Video returned and HDMI-5
remained selected. The existing audio settings were left alone.

The UI [can retain the resource](../apps/sysapp.md#when-the-settings-animation-changes).
Five positions are consistent with a cached copy of the original
animation. The camera cannot identify the bytes the UI used.

### After a normal restart

The owner approved a restart after the initial checks.
Administrative access returned in 24 seconds. The paired remote took
longer to respond. It first reported HDMI-1 at 4K60, then HDMI-5 at
1080p120 SDR again. The test sent no input command. The reason for
the source change is unknown.

The TV started with the installed file intact. The full 608 bytes,
file metadata and all twelve monitored file checksums matched. The
system mount was read-only at each check. The four processes had
new identities and kept them through the final check at 932 seconds
of uptime. No second installation or individual service restart was
needed.

### Camera check after restart

The owner aimed the same phone at the TV again. HDMI-5 was at
1080p120 SDR before and after the check. Settings opened on Audio
each time. All three dismissals restored the source picture.

| Opening | Frame where all five strips crossed halfway | Closing key | Picture returned |
| --- | ---: | --- | --- |
| First recorded | 46 | Exit | Yes |
| Second | 20 | Back | Yes |
| Third | 19 | Exit | Yes |

Each recording contained 105 frames at about 30 frames per second.
We compared five vertical strips spanning most of the panel with
their own starting and settled appearance. **All five changed together**
at the halfway point in each recording. The earlier five-position
slide was absent. Varying the crop and reference window gave the same
result in all 81 checks. Varying the threshold put the strips at most
one camera frame apart. The second recording had enough background
contrast for the original edge method too. The edge first appeared
at its final position in frame 20.

Frame numbers start at zero within each recording. The PC requested
Menu after receiving nine frames each time. The first panel appeared
later in its recording than the two repeats. The camera and PC clocks
were independent. We can confirm the shorter visible
motion, but cannot give a key-to-menu speedup or resolve motion
within a camera frame. The temporary app was removed and the captures
were deleted. No audio or picture setting was changed.

### One timed opening

An earlier attempt on a moving desktop failed its motion check.
For a fresh measurement, the PC displayed a static card on the
existing 1080p120 SDR input. A handheld phone recorded at about
30 fps. Five elapsed-clock reads before the capture and five after
it bounded the delay from starting the PC command to each exposure.

All five strips in the sampled area crossed halfway on frame 34,
**573–630 ms after PC dispatch**. Frame 33 still showed the starting
picture. Exit restored the card. The test left no app on the phone.
The [measurement record](observations.md#opening-delay) shows the
timing limits and how to check them from the numbers alone.

This gives one time range with both changes already active. The
earlier three recordings had no shared clock. They cannot supply
an original time range or a physical speedup percentage.
The later [PC client comparison](observations.md#fresh-and-connected-menu)
kept this same Settings resource in both openings.

## Undo and decision

To undo on a working TV, verify the installed version, restore only
the private pre-change copy and check its bytes, metadata and the
read-only mount. A physical reversal has not been run. On disposable
cards, the full reference partition including both earlier service
builds matched after normal completion and an injected exception.
Recovery from a failed physical boot remains unverified. The
[storage follow-up](storage.md#with-one-step-settings-installed)
kept this resource on both sides of its emulator comparison. The
later [launcher installation](storage.md#physical-installation)
verified it again after restart. Any further deployment requires
the owner's separate decision.

A lost key, wrong focus, missing title, service exit or changed video
return stops a comparison. A black control leaves visible return open.
The [layer check](../hdmi.md#why-the-hdmi-5-preview-went-black) reproduced
black on switching to HDMI-5 before any menu press. A second visit
showed video, so a reliable picture across input histories remains
an open question in the viewer. Retain first-use
regressions even when the repeat median improves.

[Controls and services](controls.md) ·
[Rollback checks](README.md#independent-rollback-evidence) ·
[HDMI](../hdmi.md) · [Remote controls](../remote.md)
