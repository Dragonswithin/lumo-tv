# M60-D1 observations and how to repeat them

On this M60-D1 the shorter Settings transition and the waiting
storage launcher are already active. Leave both in place. Run one
observation with the owner present and stop for review. No check
requires a restart or a file write on the TV. The PC tools have
no built-in TV address.

## Measured on the TV

The [December 20 sample](../../examples/m60-tv-hdmi5-idle.csv)
covered **15.87 seconds**. The paired controller reported HDMI-5,
1080p, 120 Hz, SDR before and after. The observer sent no keys.
There was no camera check or record of input history at power-on.

| Five-second window | Total ticks | Background ticks | UI ticks | Background switches |
| --- | ---: | ---: | ---: | ---: |
| 1 | 2,100 | 2 | 1 | 28 |
| 2 | 2,098 | 3 | 0 | 31 |
| 3 | 2,108 | 3 | 1 | 29 |
| **Total** | **6,306** | **8** | **2** | **88** |

The background thread used **0.127%** of all four cores and switched
voluntarily **5.55 times per second**. UI work was **0.032%**.
The [older physical reading](../apps.md#what-the-running-tv-showed)
was 0.988% background and 0.031% UI over 609.59 seconds. The higher
background cost did not recur in this short sample. Different
durations, input history and software states prevent attributing
the difference to either installed change. Leave the timer alone.

A [second idle sample](../../examples/m60-tv-hdmi5-repeat.csv)
about 28 minutes later covered 15.86 seconds. It again measured
8 background ticks and 88 voluntary switches, this time out of
6,323 total ticks. That is again 0.127% and 5.55 switches per
second. The UI used 3 ticks or 0.047%. The signal matched before
and after. Neither short reading was a continuous trace between
the two times.

```sh
python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-idle.csv
python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-repeat.csv
```

### Dismissals on the TV

The [follow-up record](../../examples/m60-tv-followup.json) covers
the same HDMI-5 signal with one-step Settings, the waiting launcher
and the original timer. Short camera samples showed the top-level
Audio row before each dismissal and the original picture after each
counter sample. No values changed. No camera frames were collected
during either CPU sample.

| Key | Seconds | Ticks across four cores | Background ticks | Background CPU | UI ticks in successive windows | UI CPU |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| [Exit](../../examples/m60-tv-hdmi5-exit.csv) | 15.86 | 6,308 | 7 | 0.111% | 2, 0, 0 | 0.032% |
| [Back](../../examples/m60-tv-hdmi5-back.csv) | 15.83 | 6,307 | 8 | 0.127% | 1, 1, 0 | 0.032% |

Both keys restored the picture. **No sustained excess UI work**
appeared after Exit in this pair. The controller waited 550 ms
after each acknowledgement before starting the reader. Shell
startup added an unmeasured delay. The menu also stayed open longer
before Exit. A burst immediately after dismissal could be missed.
The camera returned only part of a longer recording, so this check
provides no opening time.

In a later timing check the phone delivered all 105 frames. The
controller acknowledged one Menu and one Exit. The desktop was
visible afterward. The right side of the image moved too much
during capture to attribute a change to Settings. No timing from
this attempt was kept. The temporary phone app was removed. A
[separate capture on a static card](#opening-delay) passed.

```sh
python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-exit.csv --versus-back examples/m60-tv-hdmi5-back.csv
```

### Services on the TV

Two reads five seconds apart found the same manager, two servers,
one storage launcher and one storage daemon. The managed server's
parent was `init`. One exited shell and one exited wrapper remained.
The five optional process leaders together used zero CPU ticks in
this short window. That observation cannot establish their cost
during use or whether they are safe to remove.

A [separate storage check](storage.md#physical-process-comparison)
then found the same launcher and daemon in all six observations
over 15.40 seconds. No new change was installed. Run
`make reproduce` for the two summaries.

### Installed files

The PC compared SHA-256 digests of the five known files in memory
while the TV's ext4 system mount was read-only. The 608-byte
Settings resource and 515-byte storage launcher matched the installed
changes. The 1,097-byte SmartCast startup script, 3,253,432-byte
interface program and 168,816-byte utility library matched their
original versions. This confirms the starting point for the
[proposals](next.md). It does not prove recovery or boot safety.
The [controller timing check](../remote.md#read-only-controller-timing)
used the same active HDMI-5 signal.

## Try the report offline

```sh
python3 -sB tools/m60_windows.py examples/m60-guest-ui.csv
```

The [example](../../examples/m60-guest-ui.csv) comes from a full
emulator boot with empty HDMI-1 and the first two changes installed.
It used the same shell observer as the proposed TV check. The three
windows cover 15.30 guest seconds. Of 6,051 CPU ticks, 59 belonged
to the background thread and seven to the UI thread. That is
**0.975% and 0.116%** of the four-core total. The background
thread switched voluntarily 25.62 times per second. In the later
storage sample all six readings found one unchanged pair and no
sleeping child. The guest then entered standby on request.

The background result is close to the [earlier physical reading](../apps.md#what-the-running-tv-showed).
That TV had a picture on HDMI-5. In the new guest comparison with
video on HDMI-1, the main background job stayed idle. A similar
percentage under different conditions cannot identify the job.

## Background work on a stable picture

**Question.** Does the background thread still account for about one
percentage point of the whole TV's CPU when the input has a signal?
An older HDMI-5 reading had that cost and roughly 25 voluntary context
switches per second. A similar number with no source in a guest cannot
identify the work happening on a physical set.

Use an already authorized local shell on a matching M60-D1 with
SmartCast 11.0.120.1-1, group 215. Record input, signal, whether video
was present at power-on, any input switches since then and the last
key used. Keep the input and source still. A stable 1080p120 SDR
picture on HDMI-5 is the closest match to the saved physical sample.
Do not power-cycle or disconnect a source for the comparison.

The command below is for an owner-approved observation. Run it from
the project root on a Linux PC. Substitute an existing SSH alias for
`my-tv`. Use your own local records directory. The sample runs in
the existing shell, reads process counters and returns three rows.
Only the PC keeps an aggregate CSV.

```bash
umask 077
work=$(mktemp -d /var/tmp/m60-observations.XXXXXXXX)
ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=5 my-tv \
  '/system/bin/ash -s -- ui' < tools/m60_observe.sh > "$work/initial.csv" &&
  python3 -sB tools/m60_windows.py "$work/initial.csv"
```

Allow about 15 seconds. Stop on any error, identity change or
incomplete result. The report uses the sum of the first eight CPU
counters across all four cores, including idle time. It excludes
reaped children from each thread's numerator. Compute the full
interval from the sums of the tick deltas and the actual elapsed
time. Context switches are voluntary switches per elapsed second.

Read the raw tick counts below the table as well as the percentages.
For example, with 6,000 total ticks, 59 background ticks would mean
0.983% and two UI ticks would mean 0.033%. These are close to the
rates in the long hardware observation. One extra tick changes this
short sample by 0.0167 percentage points and a single five-second
window by about 0.05 points. A one-tick UI difference is weak
evidence. Prefer a sustained pattern in the same direction.

Keep one local record per observation. Include the input, resolution,
refresh rate, connection at power-on if known, later input switches,
last key and time since that key. Note whether a menu or overlay was
visible, and any picture or sound interruption. Keep the three CSV
rows together. Omit addresses, source names, account data and any
description of what was playing.
They do not measure electrical power or the number of background
callbacks. On this kernel a single tick in a five-second sample is
about 0.05 percentage point of total CPU.

A high background count and low UI count warrant a closer look at
input history. A low count for both would weaken the case for changing
a timer on active video. A short sample cannot rule out occasional
spikes. Leave the shared library unchanged in either case.

## Exit compared with Back

**Question.** Does UI work increase specifically after closing Settings
with Exit? Use the same controller, input, signal and top-level menu row
for both samples. Exit is the [native Exit action](../remote.md#exit-on-the-m60-d1).
Back from a submenu can leave the menu open, which invalidates the
comparison.

1. With the owner ready, open Settings once. Record the selected row
   without changing a value. Close with Exit once. Confirm video has
   returned before sampling.
2. Run the same `ui` command with the PC destination changed to
   `"$work/exit.csv"`. Keep the keys untouched for 15 seconds.
3. Repeat from the same top-level row, this time closing with Back.
   Use `"$work/back.csv"`. Record the time from each dismissal to
   sampling. A difference here matters for short transients.
4. Compare the two completed captures offline.

```bash
python3 -sB tools/m60_windows.py "$work/exit.csv" --versus-back "$work/back.csv"
```

The output subtracts Back from Exit. Compare the first five seconds
with the last five. A first-window difference that disappears is a
transient in this pair. A sustained difference merits a separate
reversed-order comparison. If the difference follows the first key
regardless of which key it is, there is no basis for blaming Exit.
Keep any camera captures or volume checks outside the CPU sample.

## Service ownership

**Question.** Are the same manager, server processes and storage
parent still present? This check takes two readings about five seconds
apart. It sends no remote keys.

```bash
ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=5 my-tv \
  '/system/bin/ash -s -- services' < tools/m60_observe.sh
```

The current control has two running servers, one manager and one
storage pair. The server associated with the manager has `init` as
parent. The two expected exited children belong to different parents.
A parent of `logwrapper` and one fewer exited shell would match the
[experimental startup change](startup.md). A count alone cannot
show working Cast, local control or playback. Stop on unstable or
unknown ownership. Browser and Cast counts describe the last snapshot.
The optional-process tick total covers the listed leaders only.

For a separate storage check use the [six-read launcher observation](storage.md#physical-process-comparison).
A replacement daemon, multiple launchers, a missing service or a
recurring sleep child warrants review. Do not restart a service to
investigate it.

## Opening delay

**On one physical M60-D1, the first exposure with all five strips
past halfway was 573–630 ms after the PC started Menu.** This was
one opening on HDMI-5, 1080p120 SDR, with both installed changes.
It includes starting the PC client, sending the request and waiting
for the TV to respond on screen.

The moving desktop had invalidated a previous attempt. The PC
instead showed a static blue-gray card on the same input. The
phone completed a 105-frame check without sending a key. Only then
did the PC begin a separate capture and send one Menu. The TV
acknowledged Menu and one Exit. After Exit, the left side of the
picture returned close to its starting appearance. The card closed
and the temporary app was removed. No photos, video, sound, remote
identifiers or absolute clock values are included in the data.

| Frame, starting at zero | Exposure after PC dispatch | Five strip scores relative to settled Settings |
| --- | ---: | ---: |
| 33 | 540–596 ms | 0.04–0.06% |
| 34 | 573–630 ms | 91.65–92.34% |

The exposures were **33.4 ms apart**. Their possible time ranges
overlap because the same 55.2 ms clock uncertainty applies to both.
The ordering is known. All five strips crossed 35%, 50% and 65% on
frame 34. Scores reflect how closely the sampled area resembles
its final appearance. They do not measure the width of the panel.

The physical transition occurred between sampled pictures. The
exact halfway instant, the first fully drawn frame and the share of
delay attributable to the TV alone remain unknown. The earlier
[animation recordings](settings.md#camera-check-after-restart)
had no matching clock data. There is no paired hardware speedup
or repeat median from this observation.

The [PC command comparison](../remote.md#faster-pc-commands) measured
replies and CPU activity. A [separate camera pair](#fresh-and-connected-menu)
compared the two clients on screen. Neither used this opening as a control.

### Reproduce the timing

Open the [interactive timing view](menu-timing.html) in a local
browser. Compare frames 33 and 34 or move the slider through all
105 exposures. The page is self-contained and uses only the five
scores and relative times. It cannot send keys.

The [saved sample](../../examples/m60-tv-menu.json) contains 105
relative exposure times spanning 3,466.6 ms. The largest gap was
33.6 ms. The offline reader uses these times, ten clock brackets
and five scores per frame. No camera or TV connection is needed.

```bash
python3 -sB tools/m60_latency.py examples/m60-tv-menu.json
```

For a future approved measurement use a static picture and keep
the entire TV in frame. Hold the phone steady. The measured card
used a uniform `#b7c9ca` field with corner marks and small captions
at the top and bottom. Leave the middle free of text and movement.
Record one Menu request. Confirm the source returns with one
agreed closing key. Keep individual openings separate.
A controller acknowledgement cannot substitute for a
visible panel. Stop if the source moves, capture pauses, the phone
rotates or the panel fails to settle. Keep only the aggregate numbers.

For a new recorder, supply these five JSON fields and no identifiers.

| Field | Meaning |
| --- | --- |
| `clock` | `REALTIME` only, after confirming a common elapsed clock for sensor and phone replies |
| `before`, `after` | Each holds 3–24 ordered triples of PC lower bound, phone reading and PC upper bound in integer ns. Query the phone before and after recording. |
| `sensor_ns` | 105 increasing exposure timestamps, relative to the first exposure, at about 30 frames per second |
| `progress` | Five values per exposure in left-to-right order. Zero is the starting picture and one is the settled panel. |

For this capture the PC sampled the Android elapsed boot clock,
which reported hundredths of a second. The recorder subtracted
10 ms from each PC send time to account for truncation. The upper
bound was the actual PC receive time. The saved lower bounds
already include this allowance. Do not apply it twice.

Subtract PC dispatch time from every PC reading and the first sensor
timestamp from every phone reading. Never retain absolute timestamps
or use the arrival time of an image as its exposure time. For each
clock query the phone reading lies between the PC send and receive
times after applying a clock offset. Intersect those offset ranges
with 3 ms of drift allowance in either direction. Reject a session
over 20 seconds, incompatible ranges, an offset interval wider than
120 ms or a camera gap over 48 ms.

Choose a high-contrast 55 × 55 pixel patch entirely within the panel
in a 640 × 360 luminance recording. Split it into five strips of 11
columns. Use per-pixel medians of the first and last eight frames as
the initial and final references. In each strip, project the change
from the initial reference onto the final change vector and divide by
its squared length. Require adequate contrast in all strips and a
stable area outside the panel. For each strip find the first four
consecutive samples at or above 0.5. Report the latest of the five
crossings, plus the preceding sample. Recheck at 0.35 and 0.65.

The interval estimates time from the start of the PC command to the
sensor timestamp of the matching camera frame. It includes the
controller, transport and TV. Exposure duration, rolling shutter and
the gaps between frames limit its precision. Do not subtract emulator
times or infer a physical button-to-photon measurement.

## Fresh and connected Menu

**Keeping the PC client connected brought Settings into view sooner.**
On HDMI-5 at 1080p120 SDR the first camera sample past halfway arrived
at **120–168 ms** with an open connection and **404–457 ms** with a
fresh command. Both Exit presses restored the test card. This is one
complete pair on one M60-D1 with the same one-step Settings file and
waiting storage launcher throughout.

| In capture order | Previous sample | First sample past halfway | Frames at 35% / 50% / 65% | Card difference after Exit |
| --- | ---: | ---: | ---: | ---: |
| Fresh command | 371–423 ms | 404–457 ms | 28 / 28 / 29 | 8.75 |
| Connected client | 87–135 ms | 120–168 ms | 19 / 19 / 20 | 8.72 |

Subtracting opposite ends of the unrounded intervals puts the first
matching samples **236–337 ms** apart. The screen can change between
exposures. Using each preceding sample as the earliest possible start
widens the difference to **203–370 ms**. These bounds cover clock
alignment and sampling in this pair. They cannot predict the next
opening or isolate time spent drawing the panel.

### Repeat the comparison

Run `python3 -sB tools/m60_menu_pair.py` on the [saved pair](../../examples/m60-tv-menu-pair.json)
or open the [interactive comparison](menu-comparison.html) locally.
Try each score with and without the time between exposures. Both
openings moved one frame later at 65%. The ordering stayed the same.

1. Use the [same static card and clock method](#reproduce-the-timing)
   for both openings. Keep the signal, framing and [Lumo CLI revision](https://github.com/Dragonswithin/lumo-cli/tree/b67be1d1164a00a281c2912d20b391fc61f9683b)
   fixed. Run a separate 105-frame check without keys before each
   105-frame measurement. Use the same 55 × 55 square for both.
2. For the fresh command start timing immediately before launching
   `lumo-cli key menu`. For the connected client run `lumo-cli remote`
   and confirm HDMI-5 with `input` first. Start timing immediately
   before writing `key menu`. Each trial sent Menu once after twelve
   frames. The score compares each strip with its settled appearance.
   Frame numbers start at zero in each recording.
3. Require an acknowledged Menu and one acknowledged native Exit.
   Start a short return check about 850 ms after the Exit reply. In
   the same square compare the eighth sample with the initial card
   using the absolute luminance difference on a 0–255 scale. Require
   an opening difference of at least 10 and a return difference below
   both 10 and 45% of the opening difference. The openings measured
   169.63 and 166.12 respectively.

An earlier pair ran connected first. It showed 134–189 ms connected
and 402–462 ms fresh. The last return difference was 16.52, above
the limit of 10. The TV acknowledged Exit, but the picture check
was inconclusive. The entire earlier pair is excluded. The temporary
camera app was removed after each pair. The saved data omit images,
identifiers and absolute times.

[Lab comparisons](../build.md) · [Change records](README.md) · [Current decisions](../handoff.md)
