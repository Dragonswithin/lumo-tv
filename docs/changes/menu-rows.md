# Picture list scrolling and page entry

December 28, 2026. The physical picture list over initial 4K playback
advanced on 38 of 75 single refreshes. A separate recording of the
first Settings page showed gaps up to 67 ms during entry. These are
different costs. Moving rows change the middle of a page. A page
entering from below needs fresh rows in an adjacent display frame.

## Reusing the steady rows

The [list](../../base/src/view/sheet/cache.rs) keeps the painted text
and symbols of seven visible rows and one extra. It needs no more room
for a longer list. Capture each full row only while scrolling, before
the arrows and highlight. Copy just the spans of ink and only over
the same background. Draw again on changed contents, a moving switch,
a clipped or fading row, or an overlap with a different background.

The control was the development tree before this change. In the same
optimized host profile, move through 30 rows with 120 key positions
and 11 refresh times per position. Time the draw calls marking over
200,000 pixels. A sample of the resulting images and the total area
marked for display matched. The host test also compares every pixel
against freshly drawn rows during reversals and updates.

| Draw time on this computer | Before | With row reuse |
| --- | ---: | ---: |
| Large redraws | 819 | 819 |
| Median | 171 µs | 87 µs |
| 95th percentile | 360 µs | 160 µs |

This measures a single host run of each version. It excludes the
display driver, video decoder and physical panel. At the next TV
check keep the same film and keys. Record single, double and longer
steps, key replies, time to the visible selection and film omissions
separately. Check both scroll directions, a switch, a live change,
the input chooser, a keyboard, volume and a notification. Undo by
returning to the preceding Base package from the independent updater.

## Finding delays during page entry

A separate change extends the local owner's existing `graphics`
read. It stores cumulative times for this process, without an event
log or screen contents. Compare the `slide` values immediately
before and after one opening.

| Group | What it measures |
| --- | --- |
| `prepare` | Time from starting the hidden frame through the first rows and the writer thread's start |
| `rows` | Time spent waiting for additional rows that the next position needs |
| `post` | Display calls that asked to return immediately |
| `sync` | Display calls that explicitly waited for the panel |

Each group reports count, total and worst microseconds, and how many
individual operations took at least 60 ms. Subtract counts and totals.
A worst time belongs to this opening only if it increased. The
`steps` counters cover refresh spacing. Individual waits can hurt
cadence well below 60 ms.

A rise in row waits points to incomplete frames. A slow immediate
post with no such wait points to the exchange itself. Test the two
costs separately while the same film is starting and later, when its
rate is steady. A regular movie clock alone cannot settle this.

## Preparing Settings before a key

A third change uses the lower frame only when the CPU canvas rests
in the middle, with no menu, overlay, Web visit or movement. Leave
350 ms for input changes to settle. Prepare twelve rows of Settings
per refresh for 90 refreshes. Stop on interruption, screen off or
the first failed write. This path never asks to display a picture.
It leaves the frame marked for a full comparison. On the next
keypress the ordinary slide compares the actual picture with those
rows. A different clock, setting, language or page still gets drawn.

In file-backed tests both ways of writing the frame matched a fresh
page pixel for pixel. The unchanged page needed zero additional
pixel writes when opened. An interruption or a refused write after
21 bands still let a different picture replace the whole frame.
The screen loop finished the 90 bands without asking to exchange
frames. No display timing can be inferred from that test.

The owner read adds `slide.preview` with successful `bands`, total
and worst microseconds and stalls. Compare opening at 4, 9 and 20
seconds into the 4K60 film with the previous timings, then check the
HDMI and 4K30 controls. Count omitted film pictures during preparation
as well as steps and key delay during entry. Discard the change on
any regression. The first page is the only one prepared in advance.

## A failed exchange during a slide

A menu slide starts with a few rows on the main thread. A second
thread finishes the picture while the display moves. The list of
rows that still need work passes to the writer at the start. If the
display refused a frame at the same time that the writer failed, the
display error could hide the write error. The next draw then treated
a partly written page as complete.

In a file-backed test, change only a 250 × 24 patch halfway down a
page. Refuse calls from the writer and refuse the first exchange.
Previously the target still had old pixels after the call. Base now
checks both results, repairs missing pixels through the existing
fallback and returns the display error for retry. A worker that cannot
start leaves the calling thread responsible for the rest of the rows.
The whole frame matched the canvas for both directions. The test did
not induce a thread creation failure. This is separate from the
opening delay seen in the recording.

## Silent control

`32d1c719f9fd` adds `lumo-base focus` for the local owner. It gives
a fixed page name, the row index, a known destination if there is
one, and two flags for volume and notices. No labels, values,
typed text, passwords or pictures leave Base. Check the destination
before selecting Picture. A reply acknowledges the key. The next
focus read checks where it went. Neither measures light on the panel.

The M60-D1 ran the same sequence on HDMI-5 at 1080p120 SDR and over
a 24-second HEVC 2160p60 HDR10 movie on Cast. The movie repeats the
same eight seconds three times. Remove the audio track before
repeating to avoid a gap at each join. All 1,440 packets matched
the source with a 16.67 ms decode interval. Begin four seconds
after the first PLAYING, with 750 ms between a reply and the next
check. Open Settings, go down two rows, open Picture, go down
six rows, up six, back and exit. The earlier 38/75 used a different
package and movie container. Use these controls for the next change.

| Input | Settings down | Picture down | Picture up | Four page changes | Slowest key reply | Picture down draw time per exchange |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| HDMI-5 | 26/26 | 78/78 | 78/78 | 60/60 | 12.3 ms | 2.05 ms |
| Cast 4K60 | 4/17 | 62/71 | 67/73 | 56/58 | 44.5 ms | 3.93 ms |

Each fraction counts steps in one refresh over all steps. All
other steps took two refreshes. All 18 destinations matched on
both inputs. No display exchange failed. The TV reported 1,440
pictures shown, zero left out and FINISHED. The memory guard rose
from zero to one on the empty receiver, then stayed at one.
HDMI-5 returned with the same low latency and mute settings.

## Scrolling on the TV

On `d5688b4a5a4b` the only change to Base was the list cache.
Both 18-key walks reached each destination. HDMI-5 repeated
242/242 single steps. The TV reported all 1,440 film pictures
shown, zero left out, FINISHED and no failed display calls.

Seven rows fit on the page. Only down to rows 4, 5 and 6 and
back to 5, 4 and 3 moves the list. The following counts include
both directions of just those six movements.

| Input | Version | One refresh | Two | Longer | Mean drawing time per exchange |
| --- | --- | ---: | ---: | ---: | ---: |
| HDMI-5 | Control | 78 | 0 | 0 | 2.59 ms |
| HDMI-5 | Reuse | 78 | 0 | 0 | 2.48 ms |
| Cast 4K60 | Control | 55 | 13 | 0 | 4.80 ms |
| Cast 4K60 | Reuse | 61 | 10 | 0 | 4.96 ms |

For all 18 keys over 4K60 the single steps went from 189/219 to
194/219. The slowest reply went from 44.5 to 40.3 ms. The first
two Settings moves and the six Picture moves together went from
66/88 to 61/83. Two steps in Settings and two more on the way
to row 3 of Picture took over two refreshes. They all came before
the first scroll. The list kept more single steps while scrolling
in this comparison, but the lower drawing time on the host did
not carry through over 4K60. One run each cannot establish a
repeatable speedup. The owner has not viewed this comparison.

## Time inside the TV

`6bf2b566190d` changed only the measurements in Base. Open and
dismiss Settings with one key each. Read cumulative counters
around each press. All times below are in **milliseconds** except
the opening time in seconds after the first PLAYING report or
the start of the HDMI check. Each display column is the total of
the calls during one opening, including the final exchange when
the driver waits for a refresh.

| Input | Menu at | Prepare | Waiting for rows | Immediate posts | Waiting posts | One / two / longer | Key reply |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| HDMI-5 | 3.00 s | 8.30 | 11.38 | 0.14 | 24.25 | 15 / 0 / 0 | 8.0 |
| HDMI-5 | 7.00 s | 0.78 | 0.58 | 0.13 | 17.36 | 15 / 0 / 0 | 8.0 |
| Cast 4K60 | 4.00 s | 2.73 | 0.00 | 15.24 | 23.62 | 15 / 0 / 0 | 37.5 |
| Cast 4K60 | 9.00 s | 2.15 | 1.93 | 0.91 | 18.87 | 15 / 0 / 0 | 59.3 |
| Cast 4K60 | 20.00 s | 3.33 | 3.26 | 0.43 | 15.63 | 15 / 0 / 0 | 9.2 |
| Cast 4K30 | 4.00 s | 3.00 | 3.06 | 0.84 | 24.94 | 15 / 0 / 0 | 11.0 |
| Cast 4K30 | 9.00 s | 0.90 | 1.14 | 0.26 | 23.84 | 15 / 0 / 0 | 10.8 |
| Cast 4K30 | 20.00 s | 0.88 | 1.55 | 0.25 | 23.98 | 15 / 0 / 0 | 10.7 |

No key missed its destination and no exchange failed. All 120
closing steps were also single. The same silent 4K60 movie and
a 24-second HEVC 4K30 SDR control reported FINISHED and every
picture shown, 1,440 and 720 respectively. Neither comparison
used a camera. The filmed 67 ms pause did not recur in the counts.

Across all processors the busy fractions around those openings
were 82%, 43% and 20% at 4K60 and 44%, 12% and 11% at 4K30.
HDMI-5 stayed below 4%. In the first 4K60 opening a single
immediate display call took 10.78 ms. The writer did not keep
the display waiting for rows there. Timing with the same keys
is needed while the load changes.

## Pressure while the movie downloads

With the same build, limit the **test sender** to 6 MB/s. The
unmodified receiver still requests the file. Move a pause in
the transfer without pausing the film or changing a picture.
Use the 18-key walk above. The 24-second file has 71,559,413
bytes and the 40-second file repeats the same source five times.
All four runs reached every destination, showed every movie
picture by count and finished. No buffering was reported after
the initial start. The memory guard held at one. The PC input,
low latency and silence were checked on return each time.

| Delivery | First two Settings moves | Picture scroll down | Picture scroll up | All six scrolls | Drawing per scroll exchange |
| --- | ---: | ---: | ---: | ---: | ---: |
| 24 s uninterrupted | 2/15 | 17/30 | 39/39 | 56/69 | 5.40 ms |
| Rest for 3.2 s at 23 MB | 2/16 | 4/24 | 6/26 | 10/50 | 10.20 ms |
| Rest for 6.5 s at 51 MB | 13/20 | 33/36 | 35/37 | 68/73 | 4.65 ms |
| 40 s uninterrupted | 11/19 | 5/25 | 14/26 | 19/51 | 8.03 ms |

The first transfer ended 11.39 s after the first PLAYING
report, before the scroll back. A rest early on reduced the two
Settings drawing totals from 160 to 62 ms but left them slow.
It moved the last write to 14.74 s and the delay now affected
scrolling back up. With the later pause all six scrolls fell in
the gap from 8.07 to 14.57 s. The later pause helped scrolling
despite the same delivery rate on either side of it. Settings
was already faster before that pause, so startup itself varies.
These are single runs and do not establish a safe bandwidth cap.

In the 40-second trial processor use across all four cores
reached 93% around the first Settings movement. During the six
scrolls it was between 60% and 77%. Core zero spent 38–55% of
its time serving interrupts and deferred interrupts. Each other
core reported zero in those intervals. No priorities, interrupts
or network settings were changed.

## Locating a slow opening

`9671461423d9` includes the writer recovery described above.
A clean guest exercised both slide directions, then restored the
exact preceding package. No write or exchange was deliberately
failed on the TV.

On the first 40-second Cast after the update, the opening four
seconds into playback had five single, two double and two longer
steps. Preparing the frame took 47.66 ms. The display waited
162.46 ms in five waits for rows, while the nine immediate posts
took 0.53 ms in total. This instance points to row production.
The final waiting post took 15.93 ms. All other page changes
reached 15/15. A camera was unavailable.

The first thread sampler found a namesake. Selecting the one
drawing process with nice −10 found that thread and its three
helpers. On this warm run the first page took 6.56 ms to prepare,
waited 7.81 ms once, and achieved 15/15. During a movement read
the threads' last processor twice, about 70 and 165 ms after each
reply. Three scrolling moves had a sample of the main thread on
core zero. They took 400 ms drawing and had all six gaps longer
than two refreshes among the scrolling moves. The other three
took 207 ms and had no long gaps. All four page changes reached
15/15, but scrolling reached only 5/45. The probes add work and
two samples do not indicate where each frame was drawn.

All 18 intended destinations and 2,400 movie pictures by count
on each run. No failed exchange or film omission. The correctness
fix does not address the slow writer at startup.

## Opening with a prepared page

`f7fe216d3e6b` adds the idle preparation above. With a silent
1080p60 input the guest prepared rows and accepted menu keys,
then returned to `9671461423d9` with the same login and pairing.

On the TV the first 90 bands took 66.90 ms altogether, the
slowest 7.60 ms. Four seconds into the 40 s Cast film the first
Settings opening took 6.51 ms to prepare and waited 3.03 ms once
for rows. It reached 15/15, against 5/9 immediately after the
previous update. Entering Picture took 13 singles and one double.
The six scrolls reached 28 singles, 26 doubles and two longer
gaps. Neither long gap had the main thread on core zero in the
two samples. The earlier association alone cannot explain them.

Short controls with the same key schedule as before follow.
Times in milliseconds except for the time of the key.

| Input | Menu at | Prepare | Waiting for rows | Immediate posts | Waiting posts | One / two / longer | Key reply |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| HDMI-5 | 3.00 s | 1.14 | 1.32 | 0.13 | 24.01 | 15 / 0 / 0 | 10.9 |
| HDMI-5 | 7.00 s | 0.92 | 0.00 | 0.13 | 18.45 | 15 / 0 / 0 | 10.9 |
| Cast 4K60 | 4.00 s | 3.05 | 53.04 | 14.31 | 16.34 | 13 / 1 / 0 | 4.9 |
| Cast 4K60 | 9.00 s | 4.56 | 17.81 | 0.97 | 19.61 | 15 / 0 / 0 | 8.4 |
| Cast 4K60 | 20.00 s | 1.05 | 0.65 | 0.51 | 20.81 | 15 / 0 / 0 | 6.5 |
| Cast 4K30 | 4.00 s | 1.87 | 1.20 | 4.93 | 17.11 | 15 / 0 / 0 | 14.2 |
| Cast 4K30 | 9.00 s | 1.08 | 1.19 | 0.23 | 17.03 | 15 / 0 / 0 | 4.6 |
| Cast 4K30 | 20.00 s | 0.98 | 1.13 | 0.18 | 18.49 | 15 / 0 / 0 | 10.6 |

At the start of the shorter 4K60 film, row waits went up from
zero to 53 ms and one step took two refreshes. All exits reached
15/15. Across the nine openings including the first 40 s run,
there was one double and no long step, against two doubles and
two long steps previously. Startup varies, and the comparison
with the actual page on opening still costs time.

The comparison with 162.46 ms above involved a cold opening after
an update. Another opening on that build waited only 7.81 ms.
The 3.03 ms figure with a prepared page comes from one run. These
three observations cannot establish a repeatable saving. Keeping
this version despite the shorter 4K60 regression failed the stated
acceptance rule. See the [input chooser check](#reopening-the-input-chooser).

All destinations reached and no failed exchange. Movie counts
2,400/2,400, 1,440/1,440 and 720/720 through FINISHED. The guard
changed once on the first empty Cast screen. These are counters.
No panel observation. HDMI-5, processing and mute verified after
each visit.

## Returning to one refresh

On `d2c51fd40942`, two late pictures told Base to draw for
every second refresh for the rest of that movement. Give a
240 ms movement two 34 ms jobs, then let it take 6 ms per picture
again. All eight intervals in the failing host example were two
refreshes. `47585ba11194` keeps the slot already drawn. When the
work fits in one refresh and there was time for an earlier slot,
it gives the next frame another chance at the normal rate.
Exclude just the time reserved for the other frame to become free.
The check passed at 40 starting offsets. Work that takes too long
every time still settles at the slower rate.

The two runs on the TV used the same silent 40 s 4K60 clip, keys
and probes. The comparison also spans the Cast changes in
`18f13623a27a` and `d2c51fd40942`. There was no run on
`d2c51fd40942` with this schedule immediately before the change
to the pacing rule. Counts are single, double and longer steps
between refreshes.

| Movement | `f7fe216d3e6b` | `47585ba11194` |
| --- | ---: | ---: |
| Two Settings moves | 0 / 14 / 0 | 11 / 8 / 0 |
| Six Picture moves without scrolling | 44 / 20 / 0 | 50 / 14 / 1 |
| Six Picture scrolls | 28 / 26 / 2 | 40 / 21 / 3 |
| Four page changes | 58 / 1 / 0 | 47 / 2 / 2 |

The same per-key reports include how often the interval changed
within a movement (uneven), and how often the frame arrived later
than planned (late). A step can count in both columns.

| Movement | Uneven before | Uneven after | Late before | Late after |
| --- | ---: | ---: | ---: | ---: |
| Two Settings moves | 0 | 2 | 4 | 5 |
| Six Picture moves without scrolling | 12 | 13 | 8 | 9 |
| Six Picture scrolls | 12 | 19 | 10 | 13 |
| Four page changes | 1 | 5 | 1 | 4 |

On the six scrolls, single steps increased from 28/56 to 40/64.
Uneven intervals also increased from 12/56 to 19/64. A single
frame that fits can restore the faster pace even if the next
one overruns. The data leave smoothness under varying load open.

In the second run the gap between the 68 MB and 72 MB reports
grew from 0.67 to 3.08 seconds. The next key went out 4.17 s
after its predecessor. The TV did not report another pause
after startup. The first opening waited 3.86 ms for rows and had
15 single steps. Going back to Settings waited a total of 182.59 ms
for rows and had only four single steps, one double and two longer.
The slide uses its own rule for late pictures. This comparison
cannot isolate the change in delivery or explain the slide delay.

All 18 destinations reached, longest key acknowledgement 48.4 ms.
No failed exchange. FINISHED with 2,400 of 2,400 pictures by count.
The guard rose once on the empty page. HDMI-5, original processing,
speakers off and mute verified afterwards. No panel observation.
The guest tried both directions, then returned to `d2c51fd40942`
with all 11 files, login and pairing verified.

## Time in each step

`6443e396ba76` adds the private `graphics.canvas` totals. Consecutive
ordinary CPU exchanges in one movement count here. Repeating a
frame, showing a graphics buffer, sliding the whole page and
resting break the sequence. The first exchange has no interval.
No individual frames, names or keys kept. Four classes separate a
single step, a planned double, a missed single and a longer gap.

The same six scrolls on the first silent 4K60 film gave these
means in milliseconds. Before runs from the last reply to the
time of the next loop. Paint includes other work that tick up to
the frame wait. Free includes scheduling delays while waiting for
the next writable frame. Write covers preparing the hidden buffer.
Slot includes a deliberate delay before posting. The processor
sample is just after painting.

| Step | Count | Before | Paint | Free | Write | Slot | Samples on CPU 0 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Single | 39 | 0.19 | 4.66 | 5.77 | 7.19 | 0.04 | 4 |
| Planned double | 11 | 0.20 | 5.34 | 8.01 | 10.76 | 7.59 | 3 |
| Missed single | 8 | 1.41 | 11.51 | 2.11 | 15.39 | 0.07 | 1 |
| Longer | 5 | 8.15 | 22.94 | 1.03 | 16.70 | 0.65 | 4 |

Writing took more than twice as long on the missed singles as
on the single steps. CPU 0 was sampled in four of the five longer
gaps. A sample at one instant cannot establish the cause. The
first opening waited 2.98 ms for rows. Back waited 135.17 ms over
six waits. The two Settings moves, six focus moves, six scrolls
and four page changes reached the intended destinations. Longest
key acknowledgement 24.5 ms. No failed exchange. All 2,400
movie pictures counted through FINISHED. The guard rose once
on the empty page. The TV returned to HDMI-5 with processing,
low latency, mute and login verified. No panel observation.

In the headless guest, 234 CPU steps in 294 intervals. The first
inverse stopped before login. The last console message 6.30 s
into that boot concerned the virtual wireless device. Cause
unknown. An isolated copy of the trial restored all 11 checked
files of `47585ba11194`, login and paired control included.

## Reopening the input chooser

Opening Input slides only the bottom of the screen. The writer
must finish the rows above it on the calling thread before the
first step. Both Input and Settings use the lower frame. After
Exit, idle preparation used to write Settings there again. A
file-backed test of the real drawing path needed 538,464 pixel
writes above the chooser on reopening. On `42f4fbf7ed2d` there
is no speculative renderer. Reopening needed zero such writes,
with both stores and driver calls. The timing report keeps the
preview fields at zero for existing readers.

The isolated ARM guest opened Input twice, Settings and Input,
with Exit and an idle wait between each. No speculative bands
or failed exchanges. All eleven files, login, pairing and
HDMI-5 survived the update and rollback to `e1abc12bd984`.

On the TV, leave HDMI-5 at 1080p120 SDR with low latency on.
Open and close five choosers, three Settings pages and two
choosers. Read the selected page and counters after 700 ms,
then leave another 2.4 s after each close. No polls during
movement. Preparation times in milliseconds, in order.

| Opening | `e1abc12bd984` | `42f4fbf7ed2d` |
| --- | --- | --- |
| First Input | 11.991 | 28.071 |
| Four more Inputs | 11.929, 11.873, 12.193, 11.892 | 0.901, 0.809, 0.811, 0.812 |
| Settings | 1.013, 0.972, 0.999 | 3.524, 0.783, 0.784 |
| Input after Settings | 11.868 | 11.091 |
| Input again | 12.334 | 0.812 |

The median of the five consecutive reopens fell from 11.929 to
0.812 ms. The control prepared 90 bands before each opening,
the trial none. Opening Input after using Settings still has to
erase the real page. The first Input and first Settings were
slower on the trial. It ran just after an update and the control
had already played a film. The first openings need a matched
cold comparison. Preparation covers work before the slide.
It does not measure time from a key to a visible picture.

On each version all 20 keys reached their destinations. All
230 steps took one refresh with no uneven or late step and no
failed exchange. Longest key replies were 8.3 and 11.5 ms.
The memory guard stayed level and HDMI-5, processing, login,
low latency and mute were checked afterwards. No viewer
observed the panel.

## One or two frames before speeding up

Keep Cast, Web Engine, row drawing and the film the same. After
two late frames Base draws for every second refresh. On A
(`d429e9fe61ab`) one frame ready early on that schedule lets the
next one try for a single refresh. On B (`d4dc3d67b602`) two
in a row have to finish early enough and reach their planned
slots. This isolates the decision on today's Base. Restoring the
two earlier releases would also remove later fixes.

On the host we tried 120 starting conditions for a 240 ms
movement. Every third frame needed 12 ms and the rest 20 ms.
With half the work before writing, A missed at most twice in a
movement. With 3 and 7 ms before writing and the remaining
9 and 13 ms in the writer, the maximum fell from four on A to
two on B. Across those cases late intervals fell from 409 to
240, uneven from 753 to 344 and singles from 782 to 453. That
trade needs a TV check. Two ARM builds matched. An isolated guest
passed the paired phone menu test and restored all eleven checked
files, pairing, login and HDMI-5.

On the TV, start on HDMI-5 at 1080p120 SDR with low latency on.
Play the same silent 24 s 4K60 HDR10 movie over Cast. Starting
four seconds after PLAYING, send one key every 840 ms. Open
Settings, move down twice and enter Picture. Move down six times,
then up six times. Back and Exit finish the visit. Read position
and graphics outside the movements. No live log reader or Cast
status queries. Install B after A1. Use its independent inverse
after B2. B1 and A2 are the first Cast visits after a restart.
A1 and B2 follow earlier plays.

Uneven counts a change in spacing within a movement. Late counts
an interval longer than Base planned. Both can apply to one step.
Compare both directions in both pairs and keep the existing rule
if the improvement in consistency does not hold up.

| Visit | Keys | Single | Double | Longer | Uneven | Late |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A1 | Settings | 3 | 9 | 3 | 8 | 7 |
| A1 | Picture down | 53 | 15 | 0 | 14 | 11 |
| A1 | Picture up | 76 | 1 | 0 | 1 | 1 |
| A1 | Pages | 44 | 2 | 3 | 6 | 5 |
| A1 | All | 176 | 27 | 6 | 29 | 24 |
| B1 | Settings | 3 | 7 | 5 | 8 | 7 |
| B1 | Picture down | 61 | 7 | 1 | 13 | 7 |
| B1 | Picture up | 66 | 9 | 0 | 8 | 4 |
| B1 | Pages | 45 | 1 | 3 | 4 | 4 |
| B1 | All | 175 | 24 | 9 | 33 | 22 |
| B2 | Settings | 11 | 9 | 1 | 8 | 4 |
| B2 | Picture down | 65 | 8 | 0 | 11 | 6 |
| B2 | Picture up | 70 | 5 | 0 | 3 | 2 |
| B2 | Pages | 60 | 0 | 0 | 0 | 0 |
| B2 | All | 206 | 22 | 1 | 22 | 12 |
| A2 | Settings | 10 | 9 | 0 | 3 | 5 |
| A2 | Picture down | 60 | 10 | 0 | 8 | 7 |
| A2 | Picture up | 74 | 2 | 0 | 4 | 2 |
| A2 | Pages | 49 | 1 | 2 | 3 | 3 |
| A2 | All | 193 | 22 | 2 | 18 | 17 |

The twelve Picture moves per visit gave 27/291 uneven intervals
on A (9.3%) and 35/292 on B (12.0%). A had fewer uneven steps
in both pairs. Late intervals fell from 21/291 to 19/292. On
the way down singles rose from 113/138 to 126/142. On the way
up they fell from 150/153 to 136/150. B also had one interval
longer than two refreshes during those twelve moves. Keep A.
These four visits give no consistent improvement on the TV.

Opening Settings has its own delay. Times in ms except the
number of immediate display calls. Row waits are cumulative
for that opening. The last column covers all 18 keys.

| Visit | Preparation | Row waits | Immediate calls | Slowest key reply |
| --- | ---: | ---: | ---: | ---: |
| A1 | 36.2 | 227.7 | 5 | 27.9 |
| B1 | 36.0 | 210.8 | 5 | 21.5 |
| B2 | 5.5 | 17.0 | 15 | 38 |
| A2 | 37.0 | 202.7 | 7 | 32.9 |

The first opening took over 200 ms in row waits alone on three
visits. Both builds had a long wait, including A1 after earlier
playback. Two adjacent held frames cannot remove this delay.

Every key reached its destination. No failed exchange or changed
setting. All four runs reported FINISHED and 1,440 of 1,440
pictures shown. Both restarts had one memory guard interrupt on
the empty Cast page and none during playback. We verified the
receiver, login, processing, low latency and original sound
settings on return to HDMI-5. These counters measure exchanges
and acknowledgements. Time to visible movement remains unmeasured.

## Processor choice for the slide writer

CPU 0 handled the network interrupts on the earlier 4K60
download. In `d83e19906ff4` the short-lived writer of a new
page can run on any of its allowed processors except CPU 0
when another is available. The first rows still belong to
the main thread. No change to priorities, interrupts, film
threads or other processes. Checked the writer's own placement,
the parent, a single processor and the slide tests on the host.
Two matching ARM builds. The guest navigated the menu and
verified all eleven files, pairing, login and HDMI-5 in both
directions.

Use the same Cast clip and keys as in the preceding comparison.
Require less waiting and better steps on opening, including
the first visit after a restart. Times are in milliseconds.
The first three step columns count refresh intervals during the
opening itself. The last column covers the whole visit.

| Build and visit | Prepare | Rows | Single | Double | Longer | Uneven | Late | Slowest reply |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Control A2, first | 37.0 | 202.7 | 4 | 1 | 2 | 3 | 3 | 32.9 |
| Writer, first | 40.0 | 180.7 | 4 | 2 | 2 | 4 | 4 | 87.6 |
| Control A1, earlier playback | 36.2 | 227.7 | 1 | 1 | 3 | 4 | 4 | 27.9 |
| Writer, second | 5.1 | 6.1 | 15 | 0 | 0 | 0 | 0 | 37.5 |

On the first visit the writer saved 22 ms of waiting but the
two long pauses remained. Uneven and late steps each rose by
one. The second opening had 15 single steps, as did the second
visit on the preceding trial without the processor change. A
fast second opening alone is insufficient to keep this rule.

Both visits reached all 18 destinations with no exchange failure.
Both counted 1,440/1,440 and finished. The guard rose by one
on the empty Cast page and held during both films. No camera.
The independent inverse restored `d429e9fe61ab`, HDMI-5 at
1080p120 SDR, login, processing, low latency and sound settings.

## Picture tips for the current input

The original name check could send a second picture mode right after
an input switch. Build `b0bacd3bd9fa` applies [the device name](../../base/README.md#tips-for-the-device)
before that first switch. Only Base and the release number changed
from `4736a8cc1c27`. A saved mode still wins. Tests cover film cadence,
1080p120, and the English, Spanish and French tips. No tips appear
above 60 Hz. The HDR tip describes what the inputs advertise.

In one ARM guest start a virtual phone selected HDMI-1, named HDMI-5
“PC” and returned to its 1080p60 source. The phone read Computer.
In Picture, Up from the first row selected the last row, number 17.
OK opened a read-only page. A second OK stayed there. Back returned
to the last row, then the Picture entry. Exit restored the picture.
The phone still read Computer. The reference image stayed unchanged.
This measures menu behavior. The real panel, HDMI-5 HDR and device
names from a physical console still need independent checks.

## First use of the lower frame

**December 29, file-backed check from `c2e9c7c`.** Base clears
the two frames that take turns during ordinary drawing. The third
starts with unknown contents. Both Settings and Input normally
slide in from this frame below the picture. Even the transparent
part had to be written before it could appear.

Leave the startup work unchanged. Over a bare, awake input with
the CPU canvas at rest, clear twelve rows of the unused frame per
refresh. Stop until idle again for a key, another display path or
screen off. The first real use of that frame ends the work for this
run of Base. The normal writer compares the actual page against
the completed rows and finishes the others. A failed driver write
leaves the entire frame for the normal fallback. No page is drawn
in advance. The [reopening fix](#reopening-the-input-chooser)
still applies.

With the actual view, slide and writer, mark each pixel touched in
an ordinary file. Count through the first 182 rows for Settings or
915 for Input, then count through the end. The first column covers
only the work after a key, before the slide's first exchange.
The total includes those first rows.

| First opening | Before first exchange | Whole frame | Same page reopened |
| --- | ---: | ---: | ---: |
| Prior, both pages and paths | 349,440 Settings or 1,756,800 Input | 2,073,600 | 0 |
| Settings, stores | 78,816 | 641,472 | 0 |
| Settings, driver calls | 79,104 | 642,048 | 0 |
| Input, stores | 72,364 | 248,888 | 0 |
| Input, driver calls | 76,608 | 261,344 | 0 |

All images reconstructed from the writes matched the canvas. The
cost before a key is up to 2,073,600 transparent pixels over 90
refreshes, about 1.5 seconds at 60 Hz. Total writes including the
clear increase. Opening Input halfway produced the same image on
both paths and no later clear. A refused call, stopping for screen
off and reopening after idle also passed.

The existing owner read of `graphics` reports `slide.cleared_rows`
for successful bands, from zero through 1080. The previous
`preview` fields stay at zero. Read the count after the first
visit. Keep a partial clear separate. Compare the first key,
row waits, intervals, movie counts and input chooser against the
[recorded control](#processor-choice-for-the-slide-writer).
For the [TV result](#first-settings-opening-with-the-idle-clear),
compare entry separately from focus movement. Revert the one-time
clear and its reporting together if it hurts startup or playback.

## First Settings opening with the idle clear

On `3b77b8530a63` the owner read showed 1,080 rows cleared and
zero earlier page preparations. Other films had already played since
the update. Open Settings 4.007 s after the player reports PLAYING on
the same silent 24 s 4K60 HDR10 loop. Use [the same 18 keys](#one-or-two-frames-before-speeding-up)
at 840 ms intervals. Check focus and display counters between movements.
No live log reader, Cast status polls or settings edits.

| Movement | Single | Double | Longer | Uneven | Late |
| --- | ---: | ---: | ---: | ---: | ---: |
| Settings opening | 11 | 2 | 0 | 4 | 2 |
| Two Settings rows | 6 | 11 | 0 | 1 | 6 |
| Picture down | 72 | 3 | 0 | 6 | 3 |
| Picture up | 68 | 5 | 0 | 6 | 4 |
| Enter Picture, Back and Exit | 43 | 1 | 0 | 1 | 1 |
| All | 200 | 22 | 0 | 18 | 16 |

Preparation took 12.441 ms. Six waits for rows totaled 97.082 ms,
compared with 227.7 ms and 202.7 ms on the earlier A1 and A2.
No opening interval exceeded two refreshes. These are separate visits.
An earlier repeat without this change waited just 17 ms. One run
cannot establish how much of the difference came from the clear.

The first Down press still took two refreshes on all seven steps.
The second had six singles and four doubles. All 18 keys reached
their destinations, the longest reply took 21.5 ms and no exchange
failed. Cast reached FINISHED. The TV counted 1,440 taken, decoded
and shown, none omitted. The guard stayed at one. HDMI-5 returned
at 1080p120 SDR with low latency and the original sound settings.
No camera. Key replies and exchanges cannot measure time to light.
Keep the clear and investigate those first two rows separately.

## A keyboard over an app page

On `6fde645`, letters from the selected row and its explanation
remained visible through the keyboard when entering a server address.
A host check placed the same editor over Watch and over a list.
Inside the key panel, 279,215 of 744,192 pixels changed just from
changing the page underneath. The region was 1224×608 at 1920×1080.
It includes the field, header and all five rows and excludes the
rounded corners.

Base now skips covered parts of the app page. The existing Settings
panel and the keyboard share the same drawing code with their own
corner radii. The keyboard keeps its normal translucency over TV video
alone. Volume and notices still draw above it.

With the change, the two keyboard interiors matched at every pixel.
Both underlying pages returned exactly on close. A host draw also
checked the address editor, a moving keyboard, menus, volume, notices
and partial repaints over changing pages. The render verifies
composition. Measure response and movement separately on the TV.
Reverting the Base change restores the earlier see-through overlay.

## Fading only the letters in Settings help

The [first Down press](#first-settings-opening-with-the-idle-clear)
on `3b77b8530a63` missed a refresh at every step. On the host,
1.46 million of the 2.05 million pixels marked during this move
were in the help area. Each step repainted room for four lines,
even with a short caption.

Base now keeps the bounds of the letters when it wraps the help.
The bounds follow the same kerning, rounding, accents and overhang
as drawing. The last step of the fade clears the old bounds before
the new words can replace them. An empty line has no pixels to mark.
The timing of the focus, fade and scroll stays the same.

On the host, sample 20 draws after each key, starting with Settings
at rest. The hashes of all 180 images agreed with the old version.
Count the pixels marked for repainting over each group of steps.

| Keys | Previous | With letter bounds |
| --- | ---: | ---: |
| First Down | 2,053,744 | 1,664,684 |
| Second Down | 2,053,744 | 1,030,561 |
| OK | 642,432 | 642,432 |
| Three moves in Picture | 6,053,040 | 4,755,394 |
| Three moves with scrolling | 13,974,240 | 11,284,175 |

Giving each line a separate rectangle cost more time on the host.
Keep one rectangle. Compare the first two moves and video counters
on the same 4K60 fixture. Host redraw counts alone cannot show the
cadence of the TV. Reverting this Base change restores the full
four-line rectangle without changing any settings.

## First 4K60 visit with letter bounds

On December 29 the TV kept `8debfe12f36f` on top of
`c4b5ddbd0bcd`. Two builds matched and only Base and the version
changed. One closed guest passed the two ARM render tests, login,
phone pairing, HDMI-5 and all twelve installed file checks.

The same silent 24 s 4K60 HDR10 loop and 18 keys as the
[earlier run](#first-settings-opening-with-the-idle-clear)
gave these refresh intervals. Settings opened 4.0 s after the first
PLAYING report. Key spacing was 840 ms. No live log reader or
Cast status requests ran during the movements.

| Movement | Single | Double | Longer |
| --- | ---: | ---: | ---: |
| Settings opening | 8 | 2 | 1 |
| First Down | 2 | 4 | 2 |
| Second Down | 1 | 4 | 0 |
| Picture down | 73 | 3 | 0 |
| Picture up | 71 | 5 | 0 |
| Enter Picture, Back and Exit | 42 | 0 | 1 |
| All | 197 | 18 | 4 |

All keys reached their targets. Longest acknowledgement 31.8 ms,
zero failed exchanges. The video finished with 1,440 shown,
none omitted. The guard rose once on the empty Cast page and stayed
there. HDMI-5 and silent output settings returned unchanged.

The first two moves had 3 single intervals in 13, previously
6 in 17. Four intervals took longer than two refreshes, two of
them during page changes. Six waits for rows during the opening
took 140.656 ms, previously 97.082 ms. Reducing repaint area has
no demonstrated speed benefit here. Check whether the delays follow
the first use of the menu or the early part of the film. A panel
observation would still be needed to measure time to visible light.

## Opening after the download

On the next visit to `8debfe12f36f`, let the sender finish
writing the same 71,559,413 bytes. That took until 9.17 s after
the first PLAYING report. Open Settings at 15 s, press Down twice
and Exit. Keep the same key spacing and read the existing counters
between movements. The display showed all 1,440 pictures by count.
HDMI-5, latency and the muted outputs returned unchanged.

| Movement | At 4 s, single / total | At 15 s, single / total |
| --- | ---: | ---: |
| Open Settings | 8 / 11 | 15 / 15 |
| First Down | 2 / 8 | 13 / 13 |
| Second Down | 1 / 5 | 7 / 8 |

The late opening needed 6.468 ms to prepare and waited once for
3.264 ms. The double interval during the second move included
2.258 ms painting, 7.421 ms waiting for a free buffer and 15.845 ms
writing it. On the seven single steps of that move, writing averaged
5.065 ms. All eight samples were on processor zero.

This puts the slower steps early in the first visit. The later
visit also had a previous menu opening and no file transfer left.
Compare those factors independently before choosing a fix.

## The first opening and the first seconds of playback

On `eb5d6195f17a` try the same four keys in the opposite order
of visits. Start with the first visit to Settings on this boot,
15 s into the film. On the second visit open at 4 s. For the last
test keep the same timing and stop writing the file on the PC from
29,360,128 bytes until the menu closes. All times below are from
the first PLAYING report. The Cast receiver and TV were unchanged
throughout. No live logging or status requests during playback.

| Visit | Open at | Last write | Open | First Down | Next Down | Exit | Slowest reply |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| First | 15 s | 8.84 s | 15/15 | 13/13 | 9/9 | 15/15 | 13.4 ms |
| Second | 4 s | 8.65 s | 15/15 | 5/9 | 3/6 | 15/15 | 14.7 ms |
| With a transfer gap | 4 s | 11.99 s | 15/15 | 5/9 | 1/5 | 15/15 | 10.7 ms |

Each fraction counts single refreshes out of all intervals. During
the last visit the PC stopped writing at 3.197 s with 3,840,256
bytes outstanding. The queue drained by 3.724 s and stayed empty
until 7.600 s. No further buffering was reported. The TV may still
have been working through bytes it had already received.

| Two Down movements | Count | Paint | Wait for frame | Write | Samples on CPU 0 |
| --- | ---: | ---: | ---: | ---: | ---: |
| First | 22 | 1.754 ms | 8.835 ms | 4.804 ms | 22 |
| Second | 15 | 3.549 ms | 4.437 ms | 12.268 ms | 0 |
| Transfer gap | 14 | 3.351 ms | 8.823 ms | 11.798 ms | 0 |

These are means per interval. Writes on the missed singles took
15.002 ms on the second visit and 17.469 ms with the gap. A single
processor sample per interval cannot explain that difference.
All three films reached 1,440 shown, zero omitted. All four keys
worked each time. HDMI-5, latency, processing and mute returned.

### Sharing the writes of a moving selection

On the host, count the area marked for each hidden frame as
Settings receives Down twice, at single refreshes. The moving
selection marked about 117,000 to 171,000 pixels, with a maximum
of about 102,000 pixels actually written through the file. Later
help fades marked 54,000 to 80,000. All fell below the 207,360
pixels required to use the existing helpers.

Use those helpers from 103,680 pixels for writes to screen memory.
Keep the existing threshold for drawing into ordinary memory. The
test for a reversing selection checks both ways of writing, against
the full canvas and the untouched visible frame. Compare the same
early visit on the TV. Require fewer missed steps while preserving
the film, keys and slides. Reverting the changes in `crew.rs` and
`frames.rs` restores the original thresholds.

### Result on the TV with shared writes

On `ef73e1adf61a` open Settings at +4 s after the first PLAYING
report. The first and last slides each gave 15/15 single steps.
Down gave 3/9 then 2/5. One interval longer than two refreshes
included 26.300 ms posting the frame. The four keys worked, the
slowest reply took 36.1 ms and the TV showed all 1,440 pictures.
Last file write +8.63 s. The guard held at one, HDMI-5 returned
with processing, low latency and mute as before.

For the 14 intervals in the two movements, painting averaged
3.381 ms, waiting for the buffer 7.700 ms and writing 12.175 ms.
That last figure is close to 12.268 ms on the earlier second
visit, which achieved 8/15 single steps. A first visit on the
earlier build had given 3/13. There is no clear benefit to waking
three helpers for this size of update. Restore the 207,360 pixel
threshold for both paths and keep the reversal test.

## Comparing whole blocks for display calls

The TV on `b23a9ba462ec` timed two pixels at 125 ns in a direct
store and 25 ns in the driver's write call during startup. It
chose calls. A store needs to know exactly which pairs differ.
A call sends whole 16-pixel blocks. Stop looking for individual
pairs once a block is known to need writing. Keep the same gaps
between calls and the same copy of the hidden picture. If the
driver refuses a call the remaining work still uses direct stores.

Check both writers against plain pixels over 6,000 row comparisons.
An area filled with one color may be held as a single value or as
a full set of pixels. Converting between the two representations
alone must never cause a write. Unknown memory still needs one.

In a temporary optimized host build, compare `7bb5e32` with the
new path in alternating order for each update to a hidden frame.
Include both finding differences and packing pixels for calls.
Leave out the driver, the exchange and the time to draw. Take the
median total per movement group over ten walks after one warm-up.

| Movement | Updates | Calls | Pixels sent to calls | Before | Blocks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Settings, two Down | 26 | 5,951 | 1,333,872 | 1.518 ms | 1.146 ms |
| Picture, three Down | 45 | 11,120 | 2,419,040 | 2.490 ms | 1.768 ms |
| Picture, three scrolls | 45 | 21,447 | 2,844,928 | 6.327 ms | 5.448 ms |

The totals for updates, calls and pixels matched. Compare the
[early Settings visit](#the-first-opening-and-the-first-seconds-of-playback)
on the TV. Check the two movements, slide, film and key replies
separately. Reverting the changes to `frames.rs` and `raster.rs`
returns driver calls to pair comparisons.

### First 4K visit with whole-block comparisons

On `d659bb402b6c` the TV chose calls again, 24 ns per pair against
125 ns for stores. Use the same video-only 4K60 HDR10 clip as the
[first visit with letter bounds](#first-4k60-visit-with-letter-bounds).
Open Settings at +4 s from PLAYING, 840 ms between keys. Read
focus and counts between presses. No streaming log or Cast status
polls during the walk.

| Move | Single | Double | Longer |
| --- | ---: | ---: | ---: |
| Open Settings | 2 | 0 | 2 |
| Down twice | 3 | 11 | 0 |
| Picture down | 68 | 6 | 0 |
| Picture up | 70 | 4 | 0 |
| Enter, Back, Exit | 45 | 0 | 0 |
| Total | 188 | 21 | 2 |

The earlier walk had 197/219 single steps and four longer than
two refreshes. The first two moves gave 3/13 single steps then
and 3/14 here. Here they averaged 4.142 ms painting, 9.626 ms
waiting for the buffer and 13.114 ms writing. Preparing the
opening took 10.661 ms and three waits for rows totaled 235.138 ms.
All 18 targets reached. Slowest key reply 26.5 ms. All 1,440
pictures shown by the counters. No observer. HDMI-5 restored.

There is no measured improvement to those first two moves on
the TV. Return to one comparison path for both writers. The host
saving of about 14 microseconds per Settings update does not
justify maintaining two paths. Investigate what makes the first
slide wait for rows while the movie is arriving.

## Keeping the first chooser separate from Settings

The [blank lower frame](#first-use-of-the-lower-frame) leaves
642,048 pixels to send when opening Settings with driver calls.
[Repeatedly preparing Settings](#reopening-the-input-chooser)
made the Input key pay to erase it. Use the same three frames and
the same one-time fill of twelve rows per idle refresh. While over
a bare input, let the upper and middle frames show the same blank.
The upper one is on screen. Two different openings are available.

* Input uses the middle frame. Its blank area is already empty.
* Settings can enter from the lower frame once the upper and middle
  match. The first step then has the same starting picture without
  asking the driver to show another blank. If a label or chooser is
  still in the middle, the ordinary slide takes precedence.

Draw the first Settings page into the existing copy of the unused
lower frame once. The first real slide makes a full comparison. The
unwritten rows of a partial fill are always due, even if the page
matches exactly. A new clock, input, language or a different page
can replace the entire image. On a refused write, mark the frame
unknown and use the ordinary direct stores.

In a file backed by the host, mark all writes and count pixels
through the first exchange and through the whole frame. Compare
against a blank with the same controls, including Cast in the
chooser. Prepare on HDMI, select Cast and advance the clock one
minute before opening Settings. Use the actual drawing code.

| First key and writer | Before first step, blank | Prepared | Total, blank | Prepared |
| --- | ---: | ---: | ---: | ---: |
| Settings, stores | 78,816 | 1,980 | 641,472 | 3,012 |
| Settings, calls | 79,104 | 3,792 | 642,048 | 5,456 |
| Input, stores | 26,044 | 26,044 | 284,432 | 284,432 |
| Input, calls | 26,720 | 26,720 | 297,888 | 297,888 |

The idle cost includes drawing the first Settings page and writing
2,073,600 pixels, the same count as clearing the lower frame. The
preview counters record this time again, for the first fill only.
Separate tests compared the rows at every slide step, including a
change to title, help and clock, screen off, interrupted preparation,
a failed driver call and a stale middle frame.

Compare the first [18-key walk](#first-4k-visit-with-whole-block-comparisons)
on the same 4K60 film. Check opening waits, the first two moves, key
replies and film counts separately. Check Input and a reopen. Undo
by restoring the blank lower fill and normal middle resting frame.

### The first separate frames on the TV

On `92df3b35e5df`, use the same 24 s video-only 4K60 HDR10
file and 18 keys as the [previous visit](#first-4k-visit-with-whole-block-comparisons).
First opening on this boot, 4.001 s from PLAYING, 840 ms key
spacing. The sender finished writing at +8.75 s. Read focus
and counts between keys. No live log or Cast status polling.

| Move | Single | Double | Longer | Uneven | Late |
| --- | ---: | ---: | ---: | ---: | ---: |
| Open Settings | 15 | 0 | 0 | 0 | 0 |
| First Down | 9 | 3 | 0 | 3 | 2 |
| Second Down | 1 | 4 | 0 | 1 | 3 |
| Picture down | 67 | 6 | 0 | 7 | 5 |
| Picture up | 72 | 4 | 0 | 6 | 3 |
| Enter, Back, Exit | 45 | 0 | 0 | 0 | 0 |
| Total | 209 | 17 | 0 | 17 | 13 |

Preparing the opening took 3.320 ms. Two waits for rows totaled
17.140 ms, down from 235.138 ms and 140.656 ms on the previous
two builds. All 1,080 rows were ready. The 90 idle bands took
65.488 ms in total. The slowest took 23.301 ms. No recorded
stall. The first two Down moves averaged 3.364 ms painting,
7.190 ms waiting for the buffer and 8.810 ms writing. All
destinations reached. Slowest key reply 33.3 ms. All 1,440
pictures counted as shown. None omitted.

Back on HDMI-5 at 1080p120, opened Input twice and closed it
with Exit each time. The two openings took 11.967 and 1.793 ms
to prepare. Row waits were 1.725 and 0.605 ms. All four slides
gave ten single intervals each. Slowest key reply 12.2 ms.
This covers Input after Settings. No panel observation.

Keep the prepared lower frame. One visit shows a shorter
opening wait and no intervals over two refreshes. Seven of 17
intervals still took two refreshes on the first two moves.
The second Down alone had four such intervals out of five.

## Using the time before a frame is free

On the [last TV walk](#the-first-separate-frames-on-the-tv), the
first two Down movements averaged 7.190 ms waiting for a writable
frame. Base can find the changed blocks and pack them in ordinary
memory during this wait. Leave the layer untouched until the same
release time as before. Use this only for driver calls smaller
than the work shared across processors. The temporary pixels fit
in 945 KiB, including rounding both ends of every row. Keep the
buffer for later steps. If a call fails, forget the entire copy
and rewrite the frame with stores. Count both parts of preparation
as work and only the intervening wait as time waiting for a frame.

In a file on the host, open the English Settings page over Cast
and press Down twice. Allow one step per refresh. The two movements
had 25 changed images. Each agreed with the full canvas. On each
step both paths had the same counts of writes, pixels and writes
up to 96 pixels above and below the list. In total 3,385 out of
5,951 calls wrote at most 96 pixels. Help took 783,712 of the
1,333,872 pixels. The additional counters were in this host
comparison only.

| Host, sums over 25 images | Before wait | After wait | Total work |
| --- | ---: | ---: | ---: |
| Ordinary calls | 0.116 ms | 7.228 ms | 7.344 ms |
| Packed ahead of time | 3.225 ms | 4.875 ms | 8.100 ms |

This trades more total work for less after the wait in one host
run. Check the first two moves during the same early 4K60 playback
on the TV. Compare all 18 keys, the film, opening and response.
Reverting this change restores comparison after the wait.

### Result with packed driver calls

On `41dabb806673`, same silent 4K60 HDR10 movie as the
[previous walk](#the-first-separate-frames-on-the-tv). First use
of Settings on this boot. Menu at +4 s, 840 ms between keys.
The last byte left the sender at +8.98 s. Only focus and counts
read between keys.

| Move | Single | Double | Longer | Uneven | Late |
| --- | ---: | ---: | ---: | ---: | ---: |
| Open Settings | 15 | 0 | 0 | 0 | 0 |
| First Down | 5 | 5 | 0 | 2 | 3 |
| Second Down | 0 | 1 | 3 | 1 | 3 |
| Picture down | 68 | 4 | 1 | 7 | 4 |
| Picture up | 74 | 2 | 0 | 4 | 2 |
| Enter, Back, Exit | 45 | 0 | 0 | 0 | 0 |
| Total | 207 | 12 | 4 | 14 | 12 |

The opening took 6.668 ms to prepare and waited once for rows,
7.650 ms. The first two Down moves averaged 5.639 ms painting,
2.621 ms waiting and 16.217 ms writing, including the work done
before the wait. All three longer gaps on the second Down had a
sample on processor zero. That sample cannot establish the cause.
Every key reached its target. Longest reply 33.9 ms. All 1,440
pictures shown by count. HDMI-5 restored. No panel observation.

The shorter wait came with only 5/14 single steps over the early
moves, previously 10/17, and three long intervals, previously none.
Restore the previous writer. Keep the separate Settings page that
saved time on the opening itself.

## The first page ready on HDMI and Chromecast

**December 30, not on the TV yet.** The [separate lower frame](#keeping-the-first-chooser-separate-from-settings)
was filled once per start of Base, and only over an HDMI input. Any use of
that frame ended it: a page of Hub, the menu itself, or Input after the
menu. So a film over Chromecast after a visit to Hub still paid for the
whole page after the key.

Now the first page of the menu goes into the lower frame whenever nothing has
been over the picture for 350 ms, on HDMI and Chromecast, twelve rows per refresh.
The frame's copy says what is in it, so only different pixels are written
and stopping halfway loses nothing. The page waits in a picture of its own
until it is written. Input always uses the middle frame while a page is
ready. The movement and its look are the same.

Pixels that a key has to write over Chromecast, with the actual drawing code in a
file on the host. Hub used all frames before, and the clock is the same:

| Opening Settings, stores and calls | Before the first step | In all |
| --- | ---: | ---: |
| Nothing prepared | 349,440 | 2,073,600 |
| After the pause | 0 | 0 |

One guest start each, over a still 1080p60 picture on HDMI-5. The guest has no
film load, so its steps can't show a gain:

| Opening Settings | Before: until the first step, waits for rows | After |
| --- | ---: | ---: |
| First after the start | 0.8 ms, 0.6 ms | 2.1 ms, 0.6 ms |
| Again after 6 s | 0.6 ms, 0.7 ms | 0.7 ms, 0.6 ms |
| After a page of Hub | 5.7 ms, 9.9 ms | 2.3 ms, 0.7 ms |
| After Input | 2.3 ms, 4.1 ms | 1.0 ms, 0 ms |

Every opening had 15 single steps in both. No exchange failed. Reopening Input
costs more than [before](#reopening-the-input-chooser), about 300,000
pixels in all and 26,720 before its first step, because the middle
frame is blank again at rest.

**To count on the TV.** Open a page of Hub, then start the 4K60 HDR10 film over Cast.
Read `graphics` 4 s into the film, press Menu, and read it again. `slide.cleared_rows`
has to grow by 1,080 before the key. Then compare `steps`, `slide.prepare` and
`slide.rows` with 15 single steps, 3.320 ms and 17.140 ms on
[the earlier visit](#the-first-separate-frames-on-the-tv). Open Input twice as well, and check
that no picture of the film was omitted during the preparation. Over a film in
Lumo Player the menu comes in from the left and is drawn in each step.
This change does nothing for that.
