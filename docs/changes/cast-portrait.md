# Upright films in Cast

On December 28, 2026 we measured an eight-second 720×1280 H.264 movie
at 30 fps on the M60-D1. Its 1,280 coded rows exceed the decoder's
1,088-row limit. Cast uses a software decoder and draws the picture
together with the receiver's controls. The target for this fallback
is at least 230 distinct frames out of 240. Prefer a compatible
representation from the server when it is available. A rotated landscape
movie with a rotation tag is a separate case.

## Counting frames on the TV

Use the `frames` field. It counts completed display exchanges for
new movie pictures. A redraw of just the controls repeats the previous
picture. When every exchange succeeds, cross-check the count by
subtracting repeats from GPU draws. Record slow intervals separately.
Neither a final position of eight seconds nor a completed exchange
proves what was on the panel.

| Cast change | Distinct | Total draws | Repeats | Gaps over 50 ms |
| --- | ---: | ---: | ---: | ---: |
| Previous full uploads | 139 | — | — | — |
| Changed rectangles, `7b665e1382ce` | 187 | 205 | 18 | 50 |
| One-pass comparison, `d19c101b0936` | 188 | 198 | 10 | 41 |
| Shared page buffer, `912e792d46c0` | 201 | 213 | 12 | 39 |

Each TV figure comes from a single run. The same three changes in a
guest gave 192, 187 and 191 distinct pictures in order. The runs show
the cost of each operation and the shortfall against the target. They
cannot establish a repeatable gain in frame rate.

The [buffer size change](cast-streaming.md) between these trials left
the renderer unchanged. Comparing the page once per row in groups of
pixels reduced the average comparison from 78 to 52 ms. The receiver
still took 75 ms to read a page. Sending the changed pixels to the
renderer took another 17 ms on average and up to 169 ms.

## Separating transfers from drawing

The renderer now reads one shared buffer. The screen process owns it
and may write the next update only once the renderer acknowledges the
last one. A fixed-size header specifies the changed rectangle. The file
is unlinked before use. The renderer checks the file type, size and
read-only access. It accepts no further descriptors.

In a headless ARM guest, the trial decoded all 240 and drew 191 distinct
frames. Sending the header averaged 77 microseconds. Three screen
samples showed the title, the progress bar, then both cleared. The sides
remained black, with a picture in the center. These samples test the
drawing code in the guest. TV measurements below use the actual receiver.

On the TV a header took 32 microseconds on average and at most 70.
This is the send alone. Waiting for the renderer's reply rose from
10.55 to 19.33 ms per update. There were 31 updates. The movie lost 14 pictures before decode and 25
afterwards. In 39 places over 50 ms passed between pictures. The longest
gap was 200 ms. The last reported position was 7.914 s and the receiver
reported completion 108 ms later. Screen appearance remains unverified.

## Checks and undo

Each of the three renderer builds started and returned to its control in
a disposable guest. Check the visible title, moving bar, clear, center
and margins, the watchdog, login and phone, then the unchanged reference
card. The matched external updater restores `734c5f7a78cf` from the
rectangle trial, `a28f4c3539f7` from the single pass and `d19c101b0936`
from the shared buffer. Each TV run returned to HDMI-5 at 1080p120 SDR
with the low latency setting and sound restored. The guard interrupt
before each film remains [under investigation](../issues.md).

## Two separated strips under test

A title high on the page and a progress bar near the bottom can make
one enclosing rectangle almost as large as the entire display. The
reader keeps bounds for eight rows at a time in the same comparison.
It finds the least total area with one horizontal cut. A second update
is worthwhile only when that saves at least 1 MiB of BGRA. The same
rule applies separately to drawing the visible areas. A wipe can have
two uploads and no drawing. A moving playhead can have one tiny upload
while both strips stay visible. They share the existing slot and one
receipt. A single rectangle still uses the previous command.

The host sample has a 660 × 56 title and a 1,792 × 8 bar. Patching both
sent 205,184 pixel bytes plus 48 bytes of rectangles. The single bounds
would send 6,365,184 plus 16. Moving the tip took 96 pixel bytes.
Every pixel matched the expected result for both strips, a moving tip,
the bar alone and a fully erased texture in an offscreen software GLES
test. Eleven invalid commands failed before creating a texture.

This is a synthetic layout. With the AAC track present the physical
control on `912e792d46c0` took 52,561,184 bytes for 31 page updates.
Removing the track changes the playback clock. Use the separate silent
control below for those tests. Undo the reader and renderer together by
restoring the previous Cast package.

## A change of aspect without a page flip

The black margins can become part of the movie when the sample
aspect changes. A black control in those margins then covers the
picture, even if the receiver has not moved it. The old reader kept
ignoring it until the next page flip. The host test at a square to
16:9 change saw only the initial 16-byte message instead of 36 bytes
in all, missing the extra header and one pixel.

Recheck the retained copy when the fitted rectangle changes. The
receiver may already be writing to its own buffer. If an update was
pending, finish and send it first, then recheck the same pixels for
the new area. If a fresh page arrives with the new size, use that
page once. The test now sees the correct black coverage on the first
wide frame, including with a read in flight. Shrinking again removes
the control. Changing resolution at constant fitted size requires
no extra read. A short device read invalidates the retained copy.
Check the transition on the TV before counting it as visible evidence.

## Comparing empty rows

On a second control page with the same fitted movie, skip the old
pixels of any row that was all black outside the movie and all zero
inside it. Check the new row for both color and coverage. After any
change of fit, compare the actual retained texture again. For each
span of a row, only the two outer occupied groups can change its
left and right bounds. Check partial groups at a movie edge on both
sides, since a set bit may belong to the other side.

In a host comparison an alternating three-pixel tip moved eight
rows high. The narrow controls used a 660 × 56 title and a 1,792 × 8
progress bar around a 608-pixel-wide movie. The other page covered
the screen. Each row of this table uses 100 comparisons per reader
after four warm-ups, alternating their order in one optimized build.

| Controls | Retained bytes examined before → after | Median µs | 95th percentile µs |
|---|---:|---:|---:|
| Title and bar | 8,294,400 → 491,520 | 537 → 242 | 571 → 260 |
| Full page | 8,294,400 → 8,294,400 | 616 → 540 | 640 → 561 |

Both layouts yielded the same rectangles in the previous and new
readers on the host and in ARM instruction emulation. A separate
96-frame comparison against individual pixels varied coverage, edge
alignment and fit. The device read still costs a full page. These
CPU timings cannot predict the TV's frame rate. Use a matching audio layout
when measuring playback on the TV.

## The same video with no audio track

For silent TV tests we removed the AAC track and verified the original
240 video packets. This changes the clock. The warm control used
`00d2c3286dea`. Each later row measures the first launch after an update.
The receiver title and progress animation were enabled. The last column
is the last reported position and the elapsed time of that poll. Each run
ended with FINISHED and returned to HDMI-5.

| Build | Frames | Draws | Repeats | Gaps over 50 ms | Longest gap (ms) | Page updates | Page bytes | Final poll (s) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `00d2c3286dea` | 204 | 224 | 20 | 34 | 216.1 | 34 | 62,427,428 | 8.000 at 8.429 |
| `141ab36ab65a` | 204 | 220 | 16 | 42 | 183.4 | 34 | 38,936,644 | 8.000 at 8.555 |
| `f1c67cfe5df1` | 213 | 230 | 17 | 37 | 233.3 | 34 | 44,730,848 | 7.915 at 8.423 |
| `e426b4ce4e45` | 215 | 237 | 22 | 39 | 179.0 | 34 | 41,652,672 | 7.958 at 8.413 |
| `b5dfab48d99f` | 213 | 227 | 14 | 39 | 171.7 | 29 | 28,566,392 | 7.891 at 8.395 |

Mean and maximum times in milliseconds. The wait for a reply includes
the upload. Scan time includes copying the changed rectangles.

| Build | Read | Scan | Header send | Reply | Upload | Draw |
|---|---:|---:|---:|---:|---:|---:|
| `00d2c3286dea` | 74.0/84.6 | 51.1/103.3 | 0.034/0.066 | 20.7/154.6 | 16.6/119.7 | 13.6/36.2 |
| `141ab36ab65a` | 79.7/209.8 | 46.7/74.5 | 0.031/0.078 | 22.2/123.9 | 19.4/123.7 | 13.5/88.6 |
| `f1c67cfe5df1` | 76.3/118.2 | 47.6/73.6 | 0.038/0.087 | 11.2/96.4 | 8.3/96.1 | 13.5/115.1 |
| `e426b4ce4e45` | 75.2/136.6 | 48.4/73.3 | 0.036/0.097 | 15.6/108.8 | 11.9/108.5 | 13.0/64.6 |
| `b5dfab48d99f` | 80.8/150.0 | 54.0/111.9 | 0.030/0.070 | 21.8/127.1 | 18.4/126.9 | 13.2/73.5 |

The two strips on `141ab36ab65a` saved 38% of the bytes on this
workload. Counting frames alone showed no change. The empty-row
comparison on `f1c67cfe5df1` reached 213 distinct frames. It decoded
228 and lost eight waiting for the clock and seven when newer frames
were ready. Twelve never reached the decoder. Mean scan time increased
slightly. The receiver reported FINISHED 99 ms after the last poll.
This run fell 17 pictures short of the target. A single run with
a different page animation cannot establish a sustained improvement.

Both packages showed the title and moving bar in a headless guest.
Both cleared completely with the movie still centered between black
margins. Both returned to the exact preceding programs with the
external updater. The guest uses a disposable login key. On the TV the
first empty Cast page raised the memory guard from zero to one on
each new build. It stayed there during playback. The TV measurements
count display exchanges. Nobody watched the panel during these runs.


## Holding back the next page

The [less privileged graphics supervisor](cast.md#graphics-supervision-after-startup)
on `e426b4ce4e45` reached 215 pictures. We then tried spacing the
receiver's page replies 200 ms from the original request during
active upright playback. Movie exchanges continued throughout.

The trial `b5dfab48d99f` cut page reads from 34 to 29 but delivered
213 pictures. The count of long gaps remained 39. Maximum lag at the
decoder rose from 82 to 220 ms. The receiver reported completion
90 ms after the final poll. We removed the wait and restored
`e426b4ce4e45` on the TV through the paired updater. Prefer server
conversion for a tall AVC film when available.

## Does the test interfere with playback?

The same silent file and title on `522edc671aba` started four times
in one Cast session and four in a second session. The sender either
listened for the receiver's events or also asked for status every
half second and more frequently near the end. We collected the first
session's log afterwards, the second during playback. No other reads
during the film. The two orders balance the position of the queries.

| Log | Run | Status requests | Distinct pictures of 240 | Gaps over 50 ms | Longest gap (ms) |
|---|---:|---:|---:|---:|---:|
| Later | 1 | 0 | 200 | 37 | 183 |
| Later | 2 | 32 | 214 | 40 | 167 |
| Later | 3 | 30 | 222 | 34 | 167 |
| Later | 4 | 0 | 222 | 26 | 150 |
| Live | 1 | 34 | 204 | 36 | 183 |
| Live | 2 | 0 | 225 | 30 | 192 |
| Live | 3 | 0 | 223 | 27 | 167 |
| Live | 4 | 30 | 217 | 29 | 183 |

Each count matched GPU draws less repeats. With queries the mean
was 214.25, without 217.5. Two sessions cannot isolate the effect
of the log reader. Both first plays were worse than every later
play. The first, with neither a log reader nor queries, still lost
40 pictures. Use event-only listening and deferred log collection.
Separate first starts from subsequent starts. No panel recording
or proof that the remaining counters cost nothing.

With the log collected afterwards and no requests, omitting the
title on plays one and four gave 222 and 216 frames, compared with
208 and 213 on plays two and three with a title. Page reads still
numbered 35, 35, 35 and 37. Omitting metadata did not isolate the
cost of the controls. The longest wait for the screen reached 178 ms.

## Drawing frame zero while the clock waits

The software player waits for a position before sending a picture
to the screen. The first page can take up to 241 ms to paint. If
the first position arrives with the clock running, the next few
pictures can expire while the screen is busy with that page.

Base `37d2ab71dd14` replies to the first software frame at zero
with a held position of zero. A new, unpaused H.264 title whose
hardware decoder declined it has 250 ms for that first page.
The ordinary silent preroll was 120 ms. A seek, an already running
clock or a later first picture keeps its existing start. The clock
starts even without another picture. A second notice cannot move
the deadline. The guest exercised these replies on ARM and restored
`522edc671aba` through the external updater.

All six real runs used the same receiver title, no audio track,
no polling and a delayed log read. The first session started
after the update. The second started on returning to Cast.

| Session | Distinct frames | Gaps over 50 ms | Longest gaps (ms) | PLAYING through FINISHED (ms) |
|---|---|---|---|---|
| 1 | 214, 226, 228, 225 | 38, 34, 38, 40 | 200, 167, 150, 167 | 8545, 8649, 8784, 8760 |
| 2 | 219, 221 | 35, 50 | 202, 167 | 8633, 8741 |

Both first plays were higher than 200 and 204 in the previous pair.
The longest waits for the screen on those starts were 116 and 122 ms
against 313 and 145 ms. The longest gaps between pictures increased.
Each first play still lost ten pictures before decode. Retain the
early frame submission for now. Neither continuous motion nor the
target count is established. These are exchanges on the TV, with
no visual or audio assessment.

## Timing messages from the renderer

For each software frame or page upload the renderer sent four
timing bytes. The screen helper set a timeout and read one byte
at a time before waiting for acknowledgement. The private trial
`6d5e7b686ca4` skipped those measurements and kept just the
required acknowledgement. A different ready byte prevented
confusion with a timed renderer. The player still counted
exchanges, including repeats, and the time between them.

We repeated the same two sessions as above. Counts in order
were 218, 224, 212, 223, then 224, 222. Status requests and
live log collection remained off. The 211 page updates in
each group transferred 228 and 230 MB in total respectively.

| Build | Pictures of 1440 | Before decode | Obsolete | Combined | Redraws | Gaps over 50 ms | Longest (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Timed `37d2ab71dd14` | 1333 | 40 | 13 | 54 | 116 | 235 | 202 |
| Untimed `6d5e7b686ca4` | 1323 | 31 | 18 | 68 | 128 | 244 | 250 |

Combined counts pictures passed over when several were already due.
Disabling timing improved both first starts by four or five frames.
One repeat lost 16 more pictures. In aggregate, nine fewer pictures
were skipped before decoding and 19 more afterwards. These small
groups provide no consistent evidence of an overall gain. Neither
these figures nor the earlier polling comparison exclude interference
from the remaining counters. We restored `37d2ab71dd14` on the TV.

## Sharing a redraw with the next picture

On `52b9ec5eabc8` a video frame and a newly read controls page
can share one exchange. If only the page is ready, the player
can wait up to one refresh for the next frame. It keeps listening
for receiver exit and changes of visibility. Another page cannot
wait in this way until a picture has arrived. A pause therefore
delays at most one redraw. Only a completed display exchange
releases the controls page. The movie slot has its own receipt.

We compared two sessions with the same 240-frame silent title
and timing enabled. The second began after returning to HDMI-5.
The sender asked for no status during the movie and the log was
read afterwards. Counts exclude repeated pictures.

| Start | Previous | Sharing | Repeats before → after | Gaps over 50 ms before → after | Longest with sharing (ms) |
|---|---:|---:|---:|---:|---:|
| First | 214 | 230 | 19 → 8 | 38 → 36 | 112 |
| Repeat | 226 | 221 | 15 → 6 | 34 → 42 | 200 |
| Repeat | 228 | 230 | 20 → 6 | 38 → 36 | 167 |
| Repeat | 225 | 225 | 23 → 8 | 40 → 37 | 150 |
| First | 219 | 231 | 20 → 5 | 35 → 45 | 100 |
| Repeat | 221 | 230 | 19 → 3 | 50 → 32 | 184 |

In the first session the longest controls upload took 21 ms.
Over both sessions the longest controls upload fell from 121 to
30 ms. The update processed 213 controls pages and 252 MB,
compared with 211 and 228 MB on `37d2ab71dd14`. The saving
was in repeated draws, down from 116 to 36. The number of distinct
pictures rose from 1333 to 1367 of 1440. Dropped before decode,
obsolete on arrival and passed over on presentation were 35, 4
and 34. The ordinary reports matched the independent arithmetic.

Keep this change. Four plays reached the target. A 200 ms gap
remains and nobody observed the screen. The paired rollback to
`37d2ab71dd14` passed in the isolated guest.

## Keeping six more compressed pictures available

The 35 omissions before decoding suggested the software decoder
might be waiting for incoming packets. Its four workers and the
stream's reordering both need pictures ahead. In `e7e87705b961`
we extended the ordinary lead from 350 to 550 ms after hardware
refusal. This kept the opening allowance during play at 30 fps.
We kept the smaller limit with 6 MiB or more of compressed pictures
outstanding, and retained all credit, sound and display limits.
Both ARM builds agreed. The isolated guest checked the limits,
the new library alone and the exact inverse to `52b9ec5eabc8`.

| Lead | Pictures in order of play | Before decode | Obsolete | Combined | Redraws | Gaps over 50 ms | Longest (ms) |
|---|---|---:|---:|---:|---:|---:|---:|
| 350 ms | 230, 221, 230, 225 / 231, 230 | 35 | 4 | 34 | 36 | 228 | 200 |
| 550 ms | 217, 230, 225, 221 / 223, 234 | 48 | 10 | 32 | 31 | 183 | 267 |

The slash marks the new Cast session. Each play reached FINISHED.
We used the same title and 240 silent video samples per play, with
no live reads or status requests. All six counts matched the separate
calculation. The largest queue readings went from 9–11 to 13–14.
The longest packet wait fell from 457 to 353 ms but the longest
screen wait rose from 117 to 132 ms. The larger lead produced fewer
long gaps in total but lost more pictures before decoding. Only two
runs met the target and the count fell from 1367 to 1350 of 1440.
The earlier build remains preferable for these files. No panel check.

## Predicting which packets arrive too late

The software decoder estimates when a new packet will come
out from the recent time per packet and the number in flight.
It can look 350 ms ahead. A slow key picture can make that
estimate too large for several pictures. Trial `787d43c7e597`
kept the full estimate to speed up decoding. It limited the
decision to discard a packet to the same 50 ms as display
clock prediction.

We compared the same four silent upright films and two more
after returning to HDMI-5. All six reached FINISHED without
status requests or live log collection. The GPU, receiver
library and Base were unchanged from `7d82fd6c703e`. The
control of `52b9ec5eabc8` used the same software player as
`7d82fd6c703e`.

| Discard window | Distinct pictures out of 1440 | Before decode | Stale | Combined | Gaps over 50 ms | Longest gap |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Up to 350 ms | 1367 | 35 | 4 | 34 | 228 | 200 ms |
| Up to 50 ms | 1381 | 1 | 21 | 37 | 230 | 250 ms |

The trial showed 230, 232, 222 and 237, then 227 and 233.
It saved 34 packets before decoding. Seventeen more decoded
pictures reached the queue after a later frame was already
on its way to the screen. The median across the six longest
gaps improved from 158 to 144 ms. The worst gap and longest
decoder lag both grew. These counts do not establish a
repeatable improvement in motion.

At 1920×1088 with 13 references, both versions delivered 185.
The largest decoder lag increased from 35 to 173 ms. At
1920×1040 with 16 references, the new trial delivered 208
instead of 202. These were also silent counter comparisons.
We chose the original launcher because of the longer gap in
the upright film.

## Preparing the next picture earlier

The control on `52b9ec5eabc8` spent about 9 ms receiving each
picture and 14 ms painting it, using the median of six per-film
means. We tested a longer preparation window, from 16.667 to
25 ms, in `c446dec26ec5`. Including the half-refresh lead on the
exchange, the maximum lead is one 30 Hz picture. Scheduled time,
the rule for skipping overdue frames, and the paused clock all
stayed the same.

| Movie | Distinct frames before → after | Gaps over 50 ms before → after | Worst gap in ms before → after |
| --- | ---: | ---: | ---: |
| Upright 720×1280, six runs | 1367 → 1362 | 228 → 143 | 200 → 250 |
| 1920×1088 with 13 references | 185 → 191 | 98 → 75 | 167 → 167 |
| 1920×1040 with 16 references | 202 → 182 | 107 → 79 | 150 → 167 |

The upright runs showed 223, 226, 229, 226, then 229 and
229. All eight silent plays reached FINISHED. For the wide
films the controls are the [reference checks](movie-completion.md#reference-checks-before-the-decoder)
on `7d82fd6c703e`. The 1040-row film decoded 235 pictures in
both runs. Stale pictures increased from three to 14 and those
passed over on display from 30 to 39. Counting only gaps would
have concealed that loss. The owner did not observe the panel.
We restored the shorter lead pending a comparison in alternating order.

## What six upright runs tell us

Counts vary from one play to the next. To check the earlier
decisions, take the difference between two six-play sums, keep
its absolute value and count ties. There are 924 ways to assign
six of the twelve readings to the first group. These are the
results for distinct pictures. The first comparison uses the
earlier launcher. The next three use shared redraws as the
control.

| Change | Pictures out of 1440 | Assignments at least as far apart | Two-sided fraction |
| --- | ---: | ---: | ---: |
| Share a redraw | 1333 → 1367 | 60 | 0.065 |
| Increase packet lead | 1367 → 1350 | 372 | 0.403 |
| Limit early discards | 1367 → 1381 | 410 | 0.444 |
| Start preparing at 25 ms | 1367 → 1362 | 674 | 0.729 |

These fractions assume interchangeable plays. The TV ran four
plays in one visit and two in another. The versions ran at
different times. With only two visits per version, treating
each run as independent can exaggerate the evidence. None of
the four comparisons establishes a repeatable change in the
number of distinct pictures. The shared redraw still saved
80 repeated draws in these runs.

Gaps over 50 ms tell a different story. With shared redraws,
the first visit averaged 37.75 gaps per play and the second
38.5. With 25 ms preparation these fell to 24 and 23.5. The
two visits averaged 226 and 229 distinct pictures, close to
the control's 226.5 and 230.5. The earlier decision to stay
at 16.667 ms relied on a single 1040-row run and a single
longest upright gap. Both warrant a comparison in alternating
order before drawing a conclusion about motion.

## Alternating the preparation time on the TV

We compared the two launchers again on December 29 UTC. Base,
the receiver library, graphics and Web Engine stayed the same.
A used the installed 16.667 ms on `995ac55aab36`. B used the
same 25 ms launcher as the earlier test, paired with this Base
in `7822efe468b5`. The guest proved the pair and inverse. The
TV ran A, B, B, A with the normal update and rollback. Each
visit started Cast from HDMI-5 and alternated the two silent
films three times. The first comparison began with the wide
film, the second with the upright one. No status polls or live
log reads during playback. All 24 plays finished.

These films exercise software decoding. The 1920×1040 sample
at 24 fps has 16 references and declares H.264 High level 5.1.
At eight references the same size previously [delivered all 240
in hardware](movie-completion.md#reference-checks-before-the-decoder).
The 720×1280 sample at 30 fps declares High 3.1. Its coded
height exceeds 1088 rows. Neither result describes ordinary
landscape 720p or a comparison with playback under stock software.

| Visit | Wide pictures / 720 | Wide gaps >50 ms | Upright pictures / 720 | Upright gaps >50 ms |
| --- | ---: | ---: | ---: | ---: |
| A1 | 589 | 267 | 697 | 98 |
| B1 | 572 | 265 | 691 | 92 |
| B2 | 596 | 259 | 680 | 94 |
| A2 | 585 | 311 | 690 | 117 |

The wide film lost 17 distinct pictures in the first comparison
and gained 11 in the second. The earlier 20-picture loss did
not repeat consistently. Gaps fell by two and 52. The upright
film lost six and ten pictures while gaps fell by six and 23.
Four of six upright plays on A reached the 230-picture target.
Three of six did on B. The viewer saw choppy motion during B1,
with no apparent image corruption.

We kept the installed 16.667 ms. The 25 ms setting reduced
long gaps in both comparisons, with a small loss of distinct
pictures in both upright sessions. Two visits per version do
not settle the size of either effect. Next isolate the cost
of drawing the decoded picture. Check what the viewer sees
alongside both counters. No decision depends on one longest gap.

## Measuring a new picture with and without controls

The earlier 14 ms figure counts preparation on the screen thread.
That can include waiting for the first page, sending controls and
waiting for the renderer. The renderer itself can wait for its window
driver. Neither number measures time on the graphics chip alone.

Trial `87f0b7261b15` changes the Cast launcher in `769becf40d99`.
It sorts the existing draw intervals into three groups. Each interval
begins after the page update and includes the draw command, window
callback and acknowledgement. It ends before the display exchange.
The change adds no clock reads, polling, messages to the renderer or
writes during playback. It keeps the combined mean and maximum and
adds one summary line at the end.

| Group | What the renderer draws |
| --- | --- |
| Plain | A new picture without a visible receiver overlay |
| Blend | A new picture with one or two visible receiver rectangles |
| Redraw | The previous picture again, with or without controls |

Visibility comes from the last accepted page, including a new fit
after an aspect change. A page with no new bytes can remain visible.
An upload can remove the last visible rectangle. Compare the sum of
plain and blended frames to the count of new pictures. Compare redraws
to the separate repeat count. Ignore the mean for an empty group.

Three host tests covered rounding, paused redraw, removal, refitting
and reuse. The ARM package started in the offline guest. The renderer
and its window, the receiver library, Base and Player were unchanged.
The [hardware measurement](#timing-on-the-reference-tv) follows below.

On the TV, start with the same eight-second upright film, no live
status requests. A slow plain draw would justify examining the
picture and window path independently of the controls. If only the
blended group is slow, compare the same frames with and without the
overlay before changing its renderer. The two groups can come from
different moments in a film. Compare motion, distinct pictures and
gaps over 50 ms with the retained 16.667 ms results.

## Timing on the reference TV

December 29 on `6c2cc6636c3c`. The first film used the 240 original
AVC pictures at 720 × 1280 and 30 fps with the audio removed. The
second used two complete copies plus the first four seconds, ending
at the next closed group. Packet hashes, timestamps and frame types
were checked on the PC. Both finished. The sender made no status
requests and read the TV log only after stopping playback.

| Length | New pictures | Omitted before decode | Retired after decode | Gaps over 50 ms | Longest gap | Mean draw with controls |
|---|---:|---:|---:|---:|---:|---:|
| 8 s | 226/240 | 8 | 6 | 46 | 250.8 ms | 12.76 ms |
| 20 s | 561/600 | 26 | 13 | 85 | 250.0 ms | 11.07 ms |

The renderer classified all 787 new pictures as blended. It drew
the old picture another five and eight times respectively. It
recorded no plain frames even in the longer film. This counts the
renderer state. It does not tell us whether a viewer saw any
controls by the end. Both starts reported a further half second of
buffering after the first PLAYING notification. No camera timing
was taken. The eight-second result missed the 230-picture target.

The longer film averaged 21.16 ms to decode, 6.68 ms to upload the
planes and 11.07 ms to draw. Different frames can overlap these
stages. Adding their means would overstate the cost of each frame.
The next check is whether the last control update leaves a visible
rectangle or only a transparent one. Classify it without polling or
adding any work to the active display path.

## The last visible controls

On December 29 the TV kept `0b708a46137f`. The Cast launcher
records the final pair of visible rectangles and the longest run
with the same pair in the same positions. It reuses the reader's
bounds. Repainting a moving tip inside those rectangles keeps the
run going. Only a new movie picture advances it. No new scan, timer,
per-picture message or sender poll. The totals contain dimensions
and counts. The renderer may still wait for the window driver.

The two silent files matched the [earlier packets and timing](#timing-on-the-reference-tv).
Both finished. The sender listened for events, and the log was read
after it stopped. Each clip had 35 page reads, seven redraws and
about half a second of buffering after the first PLAYING event.

| Length | New pictures | Skipped before decode | Retired later | Gaps over 50 ms | Longest gap | Last area | Pictures with it |
|---|---:|---:|---:|---:|---:|---:|---:|
| 8 s | 223/240 | 3 | 14 | 32 | 133.4 ms | 1 × 1080 | 42 |
| 20 s | 573/600 | 17 | 10 | 70 | 150.0 ms | 1 × 1080 | 395 |

The longest run on the first clip was 131 pictures with rectangles
of 608 × 752 and 1488 × 328. On the second it was the last 395
pictures. Every picture counted as blended, even those under the
one-column strip. The dimensions alone cannot tell us its color,
position or what the viewer saw. At 720 × 1280, a proportional fit
on this screen gives 607.5 columns. Lumo rounds to 608. A one-column
difference in the page is plausible but unconfirmed.

The short film missed the target by seven pictures. Reading a
control page averaged 75.1 ms, scanning and packing it 47.5 ms,
drawing a new picture 13.65 ms. On the longer one those means
were 75.7, 54.0 and 11.11 ms. The reader runs beside the movie.
One covered pixel on each row can prevent skipping the previous
page on the next comparison. Check this case against individual
pixels. Keep even a single column of coverage and preserve the
first frame after a change of fit.

## Comparing a narrow strip

For a row that contains color or relevant coverage in just one
16-pixel group, the next scan reads 64 retained bytes in its group
summary. Previously a single column triggered a comparison with
all 7,680 retained bytes. The reader still reads the entire new
page. It checks individual pixels at the movie edges as before,
including emptying a strip or moving it into the margin. A new
fit invalidates all the saved row classifications.

One optimized host program alternated the two readers over the
same page pairs, with eight warm-ups and 100 comparisons per case.
A shifted playhead changed three columns on the bar. The narrow
column was at the right edge of a 608-pixel movie. All visible
and upload rectangles matched. A separate check compared 96
changes of page and fit with individual pixels.

| Simulated controls | Retained bytes in row summaries before → after | Median µs before → after |
|---|---:|---:|
| Strip only | 8,294,400 → 69,120 | 686 → 253 |
| Strip and bar | 8,294,400 → 130,048 | 670 → 237 |
| Strip, title and bar | 8,294,400 → 556,544 | 674 → 253 |
| Varying opacity over the upper and lower picture | 8,294,400 → 4,471,168 | 611 → 425 |
| Full page | 8,294,400 both | 863 → 878 |
| Empty | 0 both | 390 → 389 |
| Title and bar | 491,520 both | 234 → 238 |

These figures exclude reading the screen device, packing uploads
and displaying the movie. An unchanged final column alone costs
no new scan. Any gain on the TV depends on the pages that change
during the first few seconds.

## The same pictures at a height the decoder accepts

On December 29 the TV kept `3b77b8530a63` with the [narrow strip
comparison](#comparing-a-narrow-strip) from `6970533`. We played
each silent file once with the same sender and no status requests.
Here are the changes from [the last pair](#the-last-visible-controls).

| Length | New pictures | Mean scan and pack | Gaps over 50 ms | Longest gap |
|---|---:|---:|---:|---:|
| 8 s | 223 → 229 of 240 | 47.47 → 44.75 ms | 32 → 34 | 133.4 → 116.7 ms |
| 20 s | 573 → 570 of 600 | 53.99 → 47.76 ms | 70 → 109 | 150.0 → 216.8 ms |

Both finished. Each read 36 pages, averaging 75.24 and 75.58 ms
per read. The last column remained for 43 and 398 new pictures.
Scanning took less time in both runs. Playback still fell short of
230 in eight seconds and the longer film had more gaps. One pair
cannot separate run-to-run variation from the effect on cadence.

With the same build we scaled the short film to the 606 × 1080
dimensions from [Player's Jellyfin check](../../player/README.md#phone-films-through-jellyfin).
The local AVC encode kept square pixels, 30 fps, all 240 timestamps
and a key frame every two seconds. It had four reference pictures
and a coded height of 1088. Only this new silent file went to Cast.

The hardware decoder took, decoded and reported showing **240/240**
with zero left out. The sender reported FINISHED 8.92 seconds after
the first PLAYING event, including 0.51 seconds buffering near the
start. Neither test had a panel witness. The hardware count and the
software renderer's count measure different stages. These results
support asking a server for conversion when available. They leave
the original tall file on the software path for senders that can
only supply that file. An actual Player session with the server and
a visual check of aspect ratio and motion remain open.
