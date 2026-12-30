# The last picture before switching titles

December 28, 2026. M60-D1, firmware 11.0.120.1-1. [Release issues](../issues.md).

## Control

The owner saw good pictures with `e6587645fdd2` and thought one of two
silent VP9 clips might have ended early. Both reported completion. The TV
counted every picture and the last half-second poll on the 4K clip saw
23.62 seconds. Those facts allow two explanations. Polling could miss
the end, or a new page could cover the last pictures while the decoder
was still busy. The source clips both run for 24 seconds.

## Change

Keep the existing picture route and the existing Web and Cast programs.
In Base, when the clock reaches the end, wait for the decoder to receive
the end and finish all submissions. For VP9, also count the pictures
handed to the display or explicitly omitted. Allow the measured picture
delay and the existing early handoff margin before reporting completion.
Keep servicing playback commands during the wait. Pause suspends the
deadline. This first version treated a second without any progress
as an error. See the correction below for a submitted end marker.

## Closed guest

The same two clips ran with a real receiver in a disconnected guest.
Heavy load can cause drops before the guest submits pictures. For that
reason compare the final counts to the submitted pictures as well as the
source. Each 4K omission below is a submitted picture still missing at
completion, including pictures that had yet to finish decoding.

| Build | Source | Submitted | Still missing from the display count | Final clock (ms) |
| --- | --- | ---: | ---: | ---: |
| Earlier | 1440p60 | 1,338 | 0 | 24,030 |
| Earlier | 2160p30 | 597 | 12 | 24,031 |
| Revised | 1440p60 | 1,340 | 0 | 24,258 |
| Revised | 2160p30 | 606 | 0 | 24,752 |

A paused seek after the end, replay, progressive and interlaced H.264,
HEVC and VP8 with hidden frames all reached completion. A separate Web
sink test held a drain response through a seek and verified that it
could not finish the new playback. That Web change is pending installation.

## TV

On `734c5f7a78cf`, the same sender sampled more often for the last two
seconds. At 1440p60 the TV counted 1,440 of 1,440. At 2160p30 it counted
720 of 720. Both reported 24.000 seconds twice before FINISHED. The
last responses preceded completion by 106 and 62 ms respectively.
Both had a startup buffering interval of about one second. These are
receiver and decoder measurements. The [later panel check](#panel-check-on-912e792d46c0)
compares the last picture with the source.

The guard counted one event in this first Cast session after a restart.
On the earlier build, the initial Cast page alone raised it from zero
to one. The two films that followed on that boot added none. The timing
and cause of the event on the revised build remain open.

The TV came back to HDMI-5 at 1080p120 SDR, low latency on, with the
processing marker absent and sound settings restored. Both builds of
Base agreed. The normal updater took the guest from the original release
to the trial and back. Use the prepared inverse of `734c5f7a78cf` from
outside Base to restore the exact `e6587645fdd2` archive.

## Panel check on 912e792d46c0

The owner filmed one uninterrupted run on December 28, 2026. The same
silent clips played on Google's default Cast receiver in the same order.
Both had a short buffering interval near the start. Each receiver clock
reported 24.000 seconds three times before FINISHED. Base counted
1,440/1,440 and 720/720 with zero omissions.

The recording ran at about 60 frames per second. Match landmarks on
the panel against the decoded source and measure the two halves
separately. A camera sample is an exposure, which can straddle two
refreshes. Adjacent exposures can also show the same refresh.

| Observation | VP9 1440p60 | VP9 2160p30 |
| --- | ---: | ---: |
| Camera samples during visible playback | 1,454 | 1,452 |
| First to last matched picture (s) | 24.255 | 24.224 |
| Median brightness correlation, upper / lower | 0.929 / 0.967 | 0.903 / 0.941 |
| Motion matches in first 4 s, out of 120 | 120 | 109 |
| Motion matches after 4 s, out of 590 | 590 | 590 |
| Closest source picture at the end, counting from one | 1,440 | 720 |

For motion, track the panel edges to allow for hand movement. Where
the controls hide the bottom edge use the nearby measured panel height.
Compare changes in local detail over 320 ms at intervals of 1/30 s.
Count positive correlation with the same source interval. The windows
overlap. They test for the previously observed long stalls. They cannot
count individual repeats or drops. Eleven early windows in the 4K
clip remain inconclusive.

Neither half went flat green or gray. The last scene changes appeared
at the expected points, 23.08 and 21.30 seconds into the clips. Compare
the last six camera exposures with every picture in the final second.
With two spatial filters and with ordinary brightness, the best average
match was the last picture of each clip. Neighboring frames are similar.
This supports both visible endings, without certifying each refresh or
color accuracy. The phone recording and all analysis copies were deleted.

The memory guard stayed at one throughout. HDMI-5 returned at 1080p120
SDR, low latency on, speakers off, soundbar mute off, picture processing
restored and login working. These are local Cast file tests. Selecting a
stream in a service and two independent phone senders still need checks.

## Short counts after a submitted end

On this TV the hardware sometimes finishes with fewer pictures taken
than submitted. A stalled input queue still times out. Once the decoder
has accepted the end marker, the playback clock has reached the last
timestamp and the count has advanced at least once, allow a full second
of active playback without progress to settle the end. The count stays
visible in diagnostics. Pause, seek and a new title discard an old wait.

On December 28 the owner’s M60-D1 ran the three historical cases on
`82755e92e9b3`. Each hit that condition and the receiver completed
each title. Successive loads on the same page worked.

| Clip | Taken / submitted | Decoded | Shown | Last position | Receiver |
| --- | ---: | ---: | ---: | ---: | --- |
| HEVC 2160p60 | 479 / 480 | 479 | 479 | 8.005 s | FINISHED |
| Profile 8.1, HDR10 base layer 2160p60 | 481 / 482 | 481 | 481 | 8.088 s | FINISHED |
| VP8 720p30 | 239 / 240 | 240 | 239 | 8.008 s | FINISHED |

These muted runs measure completion. The panel was not recorded.
The memory guard counted one interrupt on the empty Cast page and
two more during this sequence. There was no matching diagnostic
message. HDMI-5 at 1080p120 SDR, low latency and sound settings
returned. The normal updater in a headless guest verified the exact
inverse to `e80ea572e979` from outside Base.

## H.264 reference pictures at narrower widths

The M60-D1 decoded 240 frames of every film here. It did not
always show all of them. These are Cast counters on the TV with
Base from `a6404f418535` at 24 fps. The clips had one silent video
track, progressive pictures, a 48-frame key interval and at most
two B pictures between references. Check the reference count in
the sequence header. Each film ran for ten seconds and reported
FINISHED. Each change to the Cast launcher kept the same media
library and Base. No one watched the panel.

| Coded size | References | Shown out of 240 | TV version |
| --- | ---: | ---: | --- |
| 1440×1088 | 8 or 9 | 240 each | `a6404f418535` |
| 1440×1088 | 10 | 236 twice | `a6404f418535` |
| 1280×960 | 16 | 240 | `a6404f418535` |
| 1600×960 | 16 | 232 | `da453b02d206` |
| 1536×960 | 16 | 240 | `00d2c3286dea` |
| 1552×960 | 15 or 16 | 235 and 233 | `00d2c3286dea` |
| 1536×1088 or 1552×1088 | 9 | 240 each | `00d2c3286dea` |
| 1536×976 | 10 | 240 | `00d2c3286dea` |
| 1664×960 | 12 | 240 | `00d2c3286dea` |
| 1664×1088 | 9 | 240 | `00d2c3286dea` |
| 1536×976 | 16 | 240 | `00d2c3286dea` |
| 1536×1040 | 10 | 240 | `00d2c3286dea` |
| 1664×960 | 14 | 235 | `00d2c3286dea` |
| 1664×1040 | 10 | 240 | `00d2c3286dea` |
| 1536×1008 | 16 | 236 | `00d2c3286dea` |
| 1792×1088 | 9 | 240 | `00d2c3286dea` |
| 1792×960 | 11 | 240 | `00d2c3286dea` |

1088 coded rows here include eight cropped rows. The two runs
at 1440×1088 with ten references both missed at least one picture
by the 97th packet. An earlier decoder check played 1920×800
with 16, yet the same number of pixels at 1600×960 lost eight.
The tests do not isolate the cause or establish the exact limit
of every intermediate size.

The [development table](../../line/src/cast/h264/limits.json)
lists width, height and references. A stream must fit all three
bounds in a single row before the visible crop is applied. This
keeps the full-width limits and adds measured narrower cases.
For instance, it admits 16 references at 1536×976 and 11 at
1792×960. Choosing the largest value in each column independently
would wrongly admit 1920×1088 with 16, a case where the TV showed
nothing.

The Rust reader and the Web sink both implement this rule.
With a one-second 1440×1080 test film at 25 fps, the host Web
sink refused ten references before sending a picture. The same
player then sent all 25 with nine. The measurements above used
the previous Base to characterize the hardware. The next trial
measured the Cast fallback separately. Server conversion on
the TV still needs an independent check.

## Reference checks before the decoder

On the M60-D1, `deb66499e290` checked each sequence before
opening the decoder and before a later header could change
the requirements. Cast received an immediate refusal for
each unsupported opening and used its software decoder. Four
silent ten-second films played in one Cast visit. There were
no status requests or live log readers. All four reported
FINISHED. Software totals exclude repeated redraws.

| Coded size | References | Decoder | Distinct pictures of 240 |
| --- | ---: | --- | ---: |
| 1920×1088 | 16 | Software | 180 |
| 1920×1088 | 4 | Hardware | 240 |
| 1440×1088 | 10 | Software | 223 |
| 1440×1088 | 9 | Hardware | 240 |

The first case used to show nothing. Of 240 packets, four
were skipped before decoding, ten decoded frames were stale,
and 46 were passed over on display. The third case, measured
twice at 236 on the chip, lost two before decoding, two stale
and 13 on display. Both next films played to the end, but the
same decision made that third film worse. We restored
`c58959836964`. The limit for a server choosing a conversion
remains the stricter one from the table.

On `7d82fd6c703e` only Cast takes the hardware path for
1440×1088 at ten references. The sender is recorded for each
new movie. Only this measured combination gets the exception.
The server conversion limit is still nine. No wire protocol
changed. The ARM check sent a permitted header followed by an
oversized one in the same packet. The latter was refused before
decoder use and gave a clean error after a previous opening.

On the TV, the same 4,498,478-byte ten-reference file showed
238 of 240 in hardware. Two were omitted. The following
4,502,745-byte file with nine showed all 240. Both reached
FINISHED in the same session. The last pictures were reported
11 and 26 ms early. Nobody observed the panel.

Two more files on this version exercised the refusal path.
At 1920×1088 with 13 references the TV drew 185 different
pictures. At 1920×1040 with 16, a size where the decoder
stopped after 63, software drew 202 of 240. One additional
exchange repeated a picture. The next title at 1920×1040 with
eight used hardware and showed all 240. All three played to
FINISHED. The software runs still had gaps of 167 and 150 ms.

## When the rate changes inside an AVC film

### Physical control on 6443e396ba76

The same Cast receiver played four silent 720p AVC films. Every one
reported FINISHED after nine seconds and decoded every picture.
The display counters tell a different story.

Each section lasts three seconds. Within a pair, a host check matched
every presentation timestamp and every decoded picture checksum.
There are no B pictures. Each one-second group starts with a key
picture. In the timed version the sequence headers describe the
current rate. In the other version they omit the clock.

| Frames per second | Header clock | Shown | Explicitly omitted | Outside both counts | Converter (Hz) |
| --- | --- | ---: | ---: | ---: | --- |
| 24 → 60 → 24 | Yes | 307/324 | 15 | 2 | 48 → 60 → 48 |
| 24 → 60 → 24 | No | 216/324 | 108 | 0 | 48 |
| 30 → 60 → 30 | Yes | 358/360 | 0 | 2 | 60 |
| 30 → 60 → 30 | No | 270/360 | 90 | 0 | 60 |

The two large losses exactly equal three seconds at the difference
between the fast and opening rates. The converter can stay at 60 Hz
even when the decoder gives it just 30 pictures per second. A
converter reading alone cannot establish what played. On the timed
24 fps film the picture processor reported visibility again 164
and 346 ms after the signal changes. The two pictures missing from
both counters on each timed film could include a tail or a counter
reset. Their position is unknown. These are TV readings. Panel
motion and frame order still need a separate observation.

### 30 fps starts on 2745e6b7f7c4

Base now requests the full supported AVC rate when 60 is a multiple
of the opening rate. The fallback leaves 24 and 25 fps alone. In
the closed guest the ARM estimator and fallback agreed on the
expected result for all nine rates, including rounded timestamps.

On the TV the untimed 30 → 60 → 30 sequence went from 270 to
**360 of 360 shown**. The processor reported 60 throughout. On
the timed sequence it reported 30 at the start and counted
358 of 360 again, zero marked omitted. Neither film triggered a
second visibility wait. Both ended normally. This corrects the large
loss in the untimed case. It leaves two pictures to trace on the
timed one. The previous package is `6443e396ba76`.

### Following faster sections on 83b97f471aa0

An ordinary 24 fps film can repeat each picture twice at 48 Hz.
Choosing 60 Hz for every film makes these repeats uneven. Start at
the measured rate and raise the limit when presentation timestamps
show a faster section. The check sorts the last nine times to
allow pictures sent out of order. Three short intervals establish
60 fps. Other rates need six agreeing intervals.

| Silent AVC film | Header clock | Previous shown | New shown | Omitted | Outside both counts | Converter (Hz) |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| 24 → 60 → 24 | No | 216/324 | 315/324 | 8 | 1 | 48 → 60 |
| 25 → 60 → 25 | No | 225/330 | 324/330 | 5 | 1 | 50 → 60 |
| 24 → 60 → 24 | Yes | 307/324 | 307/324 | 15 | 2 | 48 → 60 → 48 |
| 25 → 60 → 25 | Yes | 321/330 | 322/330 | 6 | 2 | 50 → 60 → 50 |
| 24 with B pictures | No | First run | 144/144 | 0 | 0 | 48 |
| 25 with B pictures | No | First run | 150/150 | 0 | 0 | 50 |

The 24 fps control is from `6443e396ba76`. The 25 fps control
and the inverse package are `2745e6b7f7c4`. All inputs were
decoded. After each untimed switch the visibility flag took 211
or 193 ms to return. At the second slow section the untimed films
still used 60 Hz. Each film has one picture outside both counts
per rate change. The location of those pictures and whether the
last picture reached the panel remain open. The steady examples
had 66 and 72 backwards steps in *submission* order. These are
expected with reordered pictures. The TV reported the correct
rates throughout.

### Reading a presentation timestamp

The decoder keeps a running count of pictures handed to the
display and the timestamp of the most recent one. For AVC, sample
this record on the normal playback loop. Take another look at
close. If the count changes while reading the timestamp, leave
that observation for the next pass. The first picture of a seek
can be preceded by older pictures with time zero. Exclude these
from the timestamp samples. Account for the decoder clock's
1,000 ms origin and 32 ms lead. All reported times are relative
to the stream start.

* The opening and final observations each give the timestamp
  in ms, the running number handed to the display and the
  number explicitly omitted. The opening ends before 4,000 ms.
* The two intervals describe the largest **average timestamp
  step per picture** during and after the opening. Each gives the
  starting timestamp, the time spanned in ms and the increases in
  the two counts. Several pictures between readings make the gap
  less precise. The first-to-second observation interval measures
  wall time, including any wait before the movie starts moving.
* A backwards timestamp means two observed handoffs were out of
  order. When fewer timestamps were sampled than pictures handed
  over, the unseen ones could still be out of order. The figures
  cannot establish how long the panel actually held a picture.

Only these totals and relative times are logged. There is no new
device command or capture of images, sound or media identifiers.

### What reached the display on 4d4a19428c85

All five clips reported FINISHED. The final decoder timestamps
match their source tails to within 1 ms. No sampled timestamp went
backwards. Every test left some handoffs unsampled. The table gives
the largest steps as start + span in ms. A divisor indicates
multiple handoffs across that span. Down means 60 → 30 → 24.
The other films have the stated rate, 60 and the opening rate.

| AVC | Sampled / shown | Omitted | Last before 4 s (ms) | Final (ms) | First two (ms apart) | Largest opening step | Largest later step |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Timed 24 | 289/308 | 14 | 3983 | 8958 | 425 | 3183 + 167 | 6458 + 250 |
| Untimed 24 | 298/314 | 9 | 3983 | 8958 | 534 | 3183 + 167 | 6041 + 42 |
| Timed 30 | 342/358 | 0 | 3983 | 8966 | 270 | 66 + 34 | 5983 + 83 / 2 |
| Timed down | 318/335 | 5 | 3966 | 8958 | 262 | 2983 + 83 / 2 | 6458 + 250 |
| Untimed down | 330/342 | 0 | 3966 | 8958 | 305 | 3066 + 34 | 6041 + 42 |

For both 24 starts, the opening observation covered 132 source
pictures. There were 122 shown, nine omitted and one unaccounted
for. The nine omissions correspond to the gap after 3,183 ms. On
the timed 24 film the second gap after 6,458 ms accounts for the
other five explicit drops. The timed descending case had that
second gap too. Even with a constant 60 Hz output the timed 30
start had a count shortfall of one by 3,983 ms and two by the
end. The last PTS and normal completion alone cannot establish
that a transition was smooth.

The first observed handoff can happen while the display is
covered. Its time to the next observation includes 262–534 ms
of elapsed time in these tests. It does not measure how long
the first frame stayed visible on the panel.

### Does monitoring change playback?

The same TV on `4d4a19428c85` played the timed 24 → 60 → 24
clip eight times. In the first four, the sender requested status
on the middle two, and the log was read once after all four had
ended. In the second four, a live log reader ran throughout and
the sender requested status on the outer two. No extra guard
reads ran during these films. The no-poll sender still served the
video, answered Cast heartbeats and received unsolicited events.
Each run decoded 324 pictures and reached the final timestamp.

| TV log | Status requests | Pictures shown, two runs | Time from first PLAYING to FINISHED (ms) |
| --- | --- | --- | --- |
| After playback | None | 307, 308 | 10,076 and 10,111 |
| After playback | 18 | 307, 308 | 10,136 and 10,063 |
| Live | None | 308, 307 | 10,091 and 10,068 |
| Live | 19 then 18 | 309, 314 | 10,041 and 10,088 |

All eight had a gap after 3,183 ms. In the last run the TV
reported no explicit omissions on the return to 24 fps. One
other run had three pictures outside both counters. A single
extra picture cannot establish an improvement. Neither external
measurement produced a consistent loss in this small sample.
Read the logs after playback and skip status requests unless
the test needs them. Internal timestamp sampling was enabled
throughout. This comparison cannot tell how it affects play or
whether the panel displayed each picture.

### Hold the clock during a display change

In `5c23f08c6c20` a previously visible AVC movie can stop
its clock while the picture processor covers the display. The
decoder remains active. This uses the same clock and output
controls that wait for incoming data. Base tells the sender that
playback is held. The safety limit is half a second because the
longest measured cover was just over 400 ms. After a timeout
the picture must become visible again before another hold.

On the TV, silent films played without status polling. Only read
the TV log after closing Cast. In the 24 → 60 → 24 film with
header timing, the clock waited 119 and 365 ms. The untimed
version had a single 96 ms wait. The timed 60 → 30 → 24
film waited 376 ms on the return to 24. The 30 → 60 → 30
film stayed on the same output rate and had no wait.

| AVC | Sampled / shown | Omitted | Last before 4 s (ms) | Final (ms) | First two (ms apart) | Largest opening step | Largest later step |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Timed 24 | 307/320 | 2 | 3983 | 8958 | 436 | 3183 + 50 | 5983 + 100 / 2 |
| Untimed 24 | 309/320 | 3 | 3983 | 8958 | 548 | 3183 + 67 | 6041 + 42 |
| Timed down | 324/340 | 0 | 3966 | 8958 | 271 | 2983 + 83 / 2 | 5966 + 117 / 2 |
| Timed 30 | 342/358 | 0 | 3983 | 8966 | 322 | 66 + 34 | 5983 + 83 / 2 |

The 24 fps tests recovered 12 and 6 pictures compared with
`4d4a19428c85` above. In both, the largest early step still
started after 3,183 ms. No missing tail by timestamp. An extra
clock hold can extend a movie. Its effect on the sound and the
picture seen during the switch still needs a listening and
panel check.

A second group added a 12 s 1080p60 AVC movie and two 25 fps
starts. The 1080p60 movie got 720/720 with no wait. The timed
25 fps case reported 328/330 after 75 and 180 ms holds. The
untimed one reported 329/330 after a 140 ms hold. All three
reached the last timestamp and had zero explicit omissions.

### Playback with internal sampling disabled

`522edc671aba` moves the per-picture timestamp sampler behind
the optional Base feature `avc-timestamps`. The standard build
leaves it out. The presence and absence of its report were
verified on the two ARM executables. The ordinary counters at
close stay in both builds. Use the external inverse
`5c23f08c6c20` for the comparison with sampling.

The same seven silent movies ran in the same order, the first
four after a restart and the last three in a second Cast visit.
Neither set used status requests or a live log reader. Each time
the TV decoded all the inputs and Cast reported completion.
Clock hold totals sum the individual waits rounded to milliseconds.

| Test | Shown with / without | Explicit drops with / without | Clock held ms with / without | PLAYING to FINISHED ms with / without |
| --- | ---: | ---: | ---: | ---: |
| 24 timed | 320 / 322 | 2 / 0 | 484 / 507 | 10551 / 10603 |
| 24 untimed | 320 / 323 | 3 / 0 | 96 / 169 | 10236 / 10313 |
| down timed | 340 / 340 | 0 / 0 | 376 / 377 | 10178 / 10220 |
| 30 timed | 358 / 357 | 0 / 0 | 0 / 0 | 9916 / 9932 |
| 60 sustained | 720 / 720 | 0 / 0 | 0 / 0 | 12885 / 12912 |
| 25 timed | 328 / 328 | 0 / 0 | 255 / 307 | 10104 / 10239 |
| 25 untimed | 329 / 329 | 0 / 0 | 140 / 111 | 10128 / 10041 |

Four counts were unchanged, including 720/720 at 1080p60. Two
improved, one declined. On the two 24 starts the first wait
changed from 119 to 163 ms and from 96 to 169 ms respectively.
Longer holds leave the decoder more time to change rates. These
observations cannot separate that effect from sampling overhead.
Zero explicit omissions still leaves one to three pictures
outside both counts in the mixed films. The panel and timestamps
of individual frames were unobserved with the sampler off.

## Dolby Vision timing inside the movie

An internal profile 5 movie faster than 30 pictures per second
can show one moving green half above a stale half. This applies
to the movie path. HDMI has its own timing and remains unchanged.

Two rates matter. In a closed guest the processor selected 4K60
for a movie with 30 fps presentation times and a 60 fps HEVC
header. Changing the HEVC timing to 30 while keeping the same
presentation times gave 4K30. Both cases used the same 482
compressed pictures in the source file, the same resolution and
the same Dolby Vision level. For the guest we sent the opening
192 pictures including the change after four seconds. The
converter reported 60 in both modes. Its refresh rate alone
does not identify the processor's movie rate.

The [HEVC reader](../../line/src/cast/video/hevc.rs) checks the
timing in each sequence before the first slice. A clock frequency
can describe several ticks per picture. Use the duration for the
full temporal layer, or the stated timing per picture order step
when available. See [H.265, Annex E](https://www.itu.int/rec/dologin_pub.asp?id=T-REC-H.265-201304-S%21%21PDF-E&lang=e&type=items#page=293).
Check a declared rate before opening the decoder and on new headers.

A film can also speed up without a new header. Seven pictures
in arrival order can miss even a sustained 31 fps when each
reference precedes two B pictures. Keep the last 23 distinct
timestamps, allowing 16 pictures for reordering. Look for six
successive presentation intervals covering less than 199 ms.
The one ms allowance covers timestamps rounded to milliseconds.
A repeated submission after a full queue counts only once.
A new movie or seek begins with an empty window. Missing times
and gaps can still delay detection.

The first trial, `c558ddf27d3f`, handled the later increase but
allowed the 60 fps header through. We withdrew it without a TV
installation. In the warm guest `c58959836964` refused that
header after 72 ms. The matched 30 fps opening reached 4K30.
At the later change to 60 the player reported a measured rate
of 33 and stopped after 3825 ms. The next 24 fps title finished
with all 194 decoded and 38 omitted. The final handoff was 783 ms
late. The machine running the guest was busy. The cause of those
omissions is unknown.

### Silent TV check on c58959836964

Default Cast receiver on the M60-D1. We preserved both local
profile 5 sample files and made private video-only copies. The
30 fps controls used the same 482 packets, codec level and
presentation times. The HEVC header differed. No media status
polls, live logs or SSH connection during playback. Read the
TV's counters after the sender stopped. Time from LOAD is the
sender's measurement, with about 10 ms resolution.

| Trial in order | Processor | Sender | Last TV count |
|---|---|---|---|
| 30 fps times, 60 fps header | Refused before opening | ERROR at 0.96 s | No film frames |
| 30 fps times and header | 4K30 | FINISHED at 17.71 s | 482/482 shown |
| 30 fps header, times change to 60 at 4 s | 4K30 until refusal at a measured 33 | ERROR at 4.46 s | 123 submitted, 102 decoded, 93 shown |
| Ordinary 24 fps film immediately afterwards | 4K24 | FINISHED at 9.86 s | 194/194 shown |

The first refusal came 119 ms after the sender had already
received PLAYING at zero. Treat that event as a player state,
never as proof of a visible frame. Both supported titles also
reported a short wait near zero, 0.53 and 0.47 s respectively.
Neither reported an omission. For the 30→60 case the clock
had not displayed the faster segment when the error arrived.

The guard interrupt counter advanced once on the empty Cast
page and stayed there for all four clips. HDMI-5 returned with
1080p120 SDR, low latency on and the prior processing. Sound
stayed muted at the checks. No observer checked the screen.
Brightness at startup and after a seek, color, exact switch
timing, unannounced fast material and Web selection remain open.
The Cast and Web binaries did not change in this trial. Undo
from outside Base to `52b9ec5eabc8` with the paired updater.

### Both halves at 24 and 30 fps

On `d429e9fe61ab`, start on HDMI-5 at 1080p120 SDR with low
latency on. Play the silent 4K profile 5 pair over Cast, 24
first, then 30. These are the two supported samples above.
No live log reader or status polling. Base reported 4K24 and
4K30 and the converter reported 48 and 60 Hz. Both finished
with 194/194 and 482/482 by count.

A phone captured 811 video frames over 27.082 s. The median
interval was 33 ms and the longest 41 ms. Locate the display
using features from a local software rendering of the same
packets. Use one perspective transform for both clips, fit a
single time offset per clip and compare luminance above and
below the middle independently. Exclude the edges. The panel
covered about 8.5% of the camera image.
| Rate | Camera samples in fitted interval | Median correlation above / below | Last exposure above / below |
| --- | ---: | ---: | ---: |
| 24 | 241 | 0.891 / 0.684 | 0.89 / 0.78 |
| 30 | 480 | 0.541 / 0.764 | 0.20 / 0.20 |

At 24 the closest matches in the last camera sample were
source pictures 194 and 192 counting from one. At 30 the best
matches moved forward in both halves through much of the film.
Near the end matches were too weak to decide. The screen looked
very bright to the camera. Colors disagreed with the software
rendering and timing near startup was uncertain. This comparison
can miss single drops. It cannot verify color or the brightness
step. The recording, phone helper and analysis copies are gone.

**First use of internal Dolby Vision.** The memory guard counted
one interrupt on entry to Cast and 2,619 after the pair. Twelve
rate-limited messages named the same picture-processing group.
They started 8.1 ms after the 24 fps mode announcement and
spanned 25.9 ms. This matches the group and timing seen earlier
while the display was preparing its first Dolby Vision buffers.
The log cannot date all 2,618 additional interrupts. This is
distinct from the single unexplained one on the empty Cast page.

The count held at 2,619 on subsequent reads. We verified login,
the installed version, HDMI-5, processing, low latency and the
original sound settings. No guard or firmware changes. Leave
internal Dolby Vision qualification open until the first-use
problem can be avoided. HDMI uses a separate path.

### How short can a successful end be?

On `c5a8c110df6f` a count stuck at 1 of 480 could qualify
for the same exception as 479 of 480. Other checks can stop
an overloaded decoder first. Of 96 older runs with end counts,
86 matched, seven were within two, two were 44 or 45 short
on VP8 above the supported rate and one had no picture.
Those readings alone cannot identify which check would fire.

With `0fff12f4f319`, once all packets have been submitted and
the film clock has reached the end, allow at most two missing
pictures after a full second without progress. Any advance
starts that wait again. Keep the positive count requirement
and the usual wait for the last picture to reach the screen.
Host cases three, nine, 44, 45 and 479 short timed out. So did
zero of two. A move from 237 to 238 of 240 got another second
before succeeding. The ARM guest checked the same cutoffs
including 45 short. Its external rollback restored the control.

On the TV, Cast played two eight-second silent remuxes. The
video packets and their presentation times matched the sources.
There were no sender status requests or live log reads.

| Format | Packets decoded / sent | Reported pictures / expected | Last sender position | Result |
| --- | --- | --- | --- | --- |
| HEVC 2160p60 HDR10 | 479/480 | 479/480 | 8 s | FINISHED |
| VP8 1080p30 with hidden pictures | 255/256 | 238/240 | 8 s | FINISHED |

Neither showed explicit omissions. The one and two picture
differences remain in the report. Whether either film lacked a
visible final frame is unknown. The guard count rose from zero
to one on the empty Cast page and to two by the end of the pair.
HDMI-5 returned at 1080p120 SDR with low latency on and processing
restored. Use the paired updater to return to `c5a8c110df6f`.

## VP9 pictures before the seek target

On December 29, `d64ff51d8f74` played an 18 s WebM file in native
Player. The 1080p24 SDR film had a key picture every two seconds.
A paused jump to 12,516 ms started decoding at 12 s. Thirteen of the
144 submitted pictures had times earlier than the requested one.
The decoder accepted and decoded 144. It reported 133 handoffs and
zero omissions. Base waited for all 144 to reach the display and
timed out. Player offered Resume even though the sample server had
recorded the film as finished.

For a seek the decoder receives timestamp zero for pictures earlier
than the requested position. Count only the leading zero timestamps
of committed VP9 pictures meant for display. Hidden frames, omitted
repeats and partial writes cannot inflate that count. Start fresh on
a new stream.

The first repair on `95079e2568e0` required an empty display queue.
Another paused jump, this time to 12,536 ms, ended with the same
counts. The display reported the expected final time of 6,454 ms
and one waiting even at the timeout. Player again offered Resume.
That counter alone cannot tell us what remained on screen.

The [end check](../../base/src/media/stream.rs) requires all pictures
to decode, the gap to fit within the prefix and the display to confirm
the highest submitted timestamp in milliseconds. With one still
waiting, the last visible input must also have that time to itself
and follow every other visible input in time. Two waiting or an
ambiguous last handoff get no such credit. Keep the original counts,
the normal display delay, the small allowance after one second
without progress and the playback clock unchanged.

The host accepted 131 and 133 handoffs for 144 pictures with 13
before the target. It kept waiting at 130, with 143 decoded, or
when the last timestamp was absent or early. The second case checks
the TV's 6,454 ms reading, an earlier handoff, two waiting and tied
or out-of-order final pictures.

On `d3581bef086b` the same paused jump landed at 12,517 ms. All
144 decoded. There were 133 handoffs, no marked omissions, 13
pictures before the target and one waiting. The last time read
6,472 ms against 6,473 ms submitted. The exact match failed and
Player offered Resume again. Resolve this millisecond difference
without crediting the preceding picture. No panel observation.

### An isolated final timestamp

A regression test with that 12,517 ms seek failed on the
previous comparison, returning 133 of 144. For a handoff one
millisecond below the highest submitted time, count the end only
if the last visible input was a single picture and at least three
milliseconds later than every preceding one. Even allowing one
millisecond on either side cannot confuse the two. Require all
inputs decoded, the gap within the zero-time prefix and at most
one waiting, as before. Keep the reported display and omission
counts unchanged.

The host now accepts the recorded 6,472 ms handoff and exact
6,454 ms case. It refuses a handoff two milliseconds short or
one late, two waiting, incomplete decode, a gap beyond the
prefix and ambiguous earlier timestamps. The 22 stream and end
checks passed. The new comparison also passed on ARM. Revert the
end comparison and its gap field together to undo.

### The paused VP9 jump on Cast

On `8ef7fd46b6e7` use the same generated 18-second 1080p24 WebM
as in Player, this time through Cast. That reaches the shared
end check without changing a saved server account. The file has
432 VP9 profile 0 pictures, a key every 48 and no sound track.

The receiver paused at 1.596 s after a short startup buffer. It
confirmed a paused seek to 12.517 s, then reported FINISHED 5.90 s
after resuming. No status requests between resume and finish.
The decoder log was read after the end.

| TV reading after the jump | Earlier Player | Updated Base through Cast |
| --- | ---: | ---: |
| Decoded | 144 of 144 | 144 of 144 |
| Before the target | 13 | 13 |
| Shown / marked omitted | 133 / 0 | 133 / 0 |
| Last handoff / submitted time | 6,472 / 6,473 ms | 6,472 / 6,473 ms |
| Waiting | 1 | 1 |
| Result | Timeout | Finished |

The same one-millisecond shortfall now allows completion. The
guard went from zero to one on the empty Cast page and stayed
there through HDMI-5 return. The original Cast level and picture
settings returned. Sound remained muted. The final picture on
the panel and the choice of Play or Resume in Player need their
own checks.

## Writing a large VP9 picture once

Base on `0fff12f4f319` prepared a whole VP9 message, handed
over at most 128 KiB, then prepared the same message again on
every turn. That write limit leaves time for sound and control.
Keep the limit. On `cfc8ad4f0a30`, after a partial write, keep the
prepared bytes with the changes they will make to the decoder's
references. Backlog holds the original packet until the last turn.
Only that turn advances the write cursor and commits the references,
timestamp and picture count. A full queue with no write in progress
can still skip ahead. A seek discards the unfinished message.

### Cost on the build computer

An optimized host test used ordinary anonymous memory and eight
timed operations after a warmup for each size. Time includes the
application copies into that memory. A TV has uncached writes
to a separate processor. Predicting a TV frame rate from these
times would give the wrong answer.

| Input bytes | Turns | Payload bytes assembled before | After | Median time before / after (µs) |
| ---: | ---: | ---: | ---: | ---: |
| 65,533 | 1 | 65,533 | 65,533 | 1 / 1 |
| 131,073 | 2 | 262,146 | 131,073 | 4 / 2 |
| 2,097,153 | 17 | 35,651,601 | 2,097,153 | 583 / 69 |
| 6,287,360 | 48 | 301,793,280 | 6,287,360 | 4,245 / 199 |

The 17-turn case wrapped partway through the ninth turn. The
host checked the whole result at each of the four byte alignments,
including the next picture and space on both sides. In the ARM
guest the first 16 turns left the count and cursor unchanged.
The bytes at the wrap matched. A one-byte repeat instruction
stayed out of the queue. All readbacks here use ordinary test
memory. The TV's queue remains uncached and write-only.

### Applying the same test to the two recorded films

With the video-only VP9 packets from the [earlier comparison](#panel-check-on-912e792d46c0)
and an initially empty 12 MiB queue on the host, 65 packets at
1440p60 and 58 at 2160p30 took multiple turns. Packets 833
and 409 respectively crossed the boundary. Multiply each framed
size by its number of turns to estimate the previous work. The
total falls from 122,780,897 to 44,522,135 bytes. This estimate
excludes alignment bytes and attempts that find a full queue.
The largest framed packet was 1,258,547 bytes.

### TV check on cfc8ad4f0a30

After the guest returned to the control, the M60-D1 took the
normal update from `0fff12f4f319`. The Cast receiver and Web Engine
stayed the same. No status requests, SSH session or live log reader
during either film. The sender measured from the first PLAYING
message to FINISHED. That interval includes startup buffering.

| Silent Cast film | First PLAYING to end | Buffering near zero | Submitted, decoded and shown by count | Last stamp |
| --- | ---: | ---: | ---: | ---: |
| 1440p60 | 25.241 s | 1.02 s | 1,440 | 9 ms early |
| 2160p30 | 25.527 s | 1.00 s | 720 | 11 ms early |

Both matched the earlier counts. Zero reported omissions. The
guard count went from zero to one on the empty Cast page and
stayed at one. The noise store returned in 54 ms. HDMI-5 came
back at 1080p120 SDR with low latency on and both quiet checks
passed. The paired updater restores `0fff12f4f319` from outside
Base. No new panel observation or TV processor timing. A VP9
picture larger than 2 MiB crossing the end on hardware is still
unverified.

## Checking the first packet at a different size

An HLS discontinuity on `f83d9e7c7ee9` [changed from landscape
to portrait](cast.md#which-cast-failures-should-change-the-input).
The HEVC decoder stopped after accepting pictures from the second
section. The display was still on the first section. Its known
dimensions and cadence are a poor test for the next packet.

On `e1abc12bd984` the last announced dimensions apply on the first
new picture. If no rate is supported at that size, reject it
before either the backlog or decoder takes the bytes. Preserve
the current display timeline. A stream that has yet to produce
its first picture can still take the normal fallback. After
startup, report failure. This check needs an announcement from
the sender. The existing rate checks still apply separately.

The negative test on the control reached the absent decoder.
After the change the packet and queue remained untouched on both
sides of startup for HEVC, AVC, VP8 and VP9. Replacing an unused
announcement worked too. The isolated ARM test covered the
rejection and a legal change to 1440×3120. The guest restored all
eleven files of `f83d9e7c7ee9`, the pairing and HDMI-5.

On the muted TV the 3840×2160 section supplied 240 pictures at
30 fps. The incoming 2160×3840 section triggered the new check
at precisely 240 submitted. Base counted 218 decoded and 210
shown before closing. The tail of the first section was still
in flight. No decoder stop or unsupported processor mode was
reported. The receiver tried again at 6.82 s, reported buffering
and had yet to give a terminal error 38 s after LOAD.

With a longer observation, Base again refused the change at 240
submitted, 219 decoded and 210 counted shown. The retry stalled at
6.952 s. After a minute a supported HLS title in the same session
reached PLAYING in 6.67 s and FINISHED in 15.00 s. Base counted
240/240. The guard rose once over the first visit, with no sample
between selection and playback. It stayed level on the second.
HDMI-5 at 1080p120 SDR, low latency, normal processing and mute
were restored. No visible picture check.

## Which AVC fallback shows more pictures

Base `42f4fbf7ed2d` used the software decoder on Cast for five
more combinations at 24 fps. The earlier hardware runs had
decoded every picture and omitted a few at presentation. A
client with a server can request conversion. Cast has only
local alternatives for these files.

Compare the same five silent, ten-second scenes in the same
order. Check the coded sizes and reference counts in the
headers, 240 packets per file and matching file lengths. No
live log collection or status requests. Each column counts
distinct pictures, excluding redraws. Gaps over 50 ms are
available only on the software path.

| Coded size | References | Earlier chip | Software | Software gaps | Chip in `995ac55aab36` |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1600×960 | 16 | 232 | 222 | 77 | 230 |
| 1552×960 | 15 | 235 | 225 | 75 | 234 |
| 1552×960 | 16 | 233 | 230 | 77 | 233 |
| 1664×960 | 14 | 235 | 232 | 74 | 235 |
| 1536×1008 | 16 | 236 | 232 | 75 | 236 |

The chip decoded 240 on every file. All ten plays reached
FINISHED. Across the five new runs the hardware count was
1168/1200 and the software count 1141/1200. Keep just these
additional combinations on the chip when the movie comes from
Cast. The ARM check rejected a neighboring 1568×960/16 and a
later out-of-range sequence header. The strict table still
applies with a server. The paired guest restored `42f4fbf7ed2d`.

Time from the first PLAYING report to FINISHED increased on
every film, from a median 10.557 s to 11.298 s. That interval
includes a second BUFFERING report near the start. It does
not measure time to the first visible picture. Keep startup
and completion overhead open for investigation.

Single runs under each policy do not establish a repeatable
gain at every size. No one observed the pictures. These counts
cannot rule out artifacts or establish smooth motion.

## Allocation during rate estimation

On December 29, we compared the [rate estimator](../../base/src/media/pace.rs)
at `e21caff` with fixed storage for the opening 32 timestamps and a
rolling set of four. The original collected two temporary vectors
even after reaching 60 fps. The new code stops updating the peak at
the fastest rate it recognizes. It still completes the opening sample.
Both versions choose the median positive distance between sorted,
distinct times and use the same tolerance for familiar rates.

On the host, 2,048 sequences of 96 timestamps included nine frame
rates, whole milliseconds, reordered, repeated and missing times,
jitter and both signed time limits. Comparing both answers after
every input matched all 196,608 times. A separate allocator count
over 432,000 timestamps and one read of the opening rate fell from
864,006 calls to zero at both 24 and 60 fps. The estimator itself
grew from 64 to 304 bytes on this computer and has no separate
buffers.

In an optimized build without the allocation counter, alternating
the order over seven pairs of runs gave these medians for the whole
432,000 timestamps.

| Rate | Original | Fixed storage |
| --- | ---: | ---: |
| 24 fps | 16.04 ms | 14.34 ms |
| 60 fps | 19.36 ms | 0.37 ms |

The ranges overlapped at 24 fps. These host costs are tiny compared
with the playback interval. They give no evidence of a cause for
dropped pictures, stalls or panel judder. This change leaves the
AVC switch policy and the optional timestamp sampler alone. The
physical baseline remains [playback without the sampler](#playback-with-internal-sampling-disabled).

## A seek into reordered pictures

On a paused seek to 9.950 s in a ten-second AVC film, the last
picture to display was due at 9.958333 s. The decoder also needed
an earlier picture at 9.875 s, sent after it in file order.
Of 48 submitted by Player, Base needed 25 for this seek. It saw
the last reference as old and treated the whole group as having
nothing left to show.

Base now remembers if any picture sent to the decoder can appear
at the chosen time or later. Only a group made entirely of earlier
pictures can skip the wait for a first picture. When the input is
closed, finishing the last decode can release a picture that came
before it. The test for a group still receiving pictures is the
same as before.

**December 29, host check against `68f52c4`.** We used six 24 fps
films with limits of 0, 1, 2, 3, 4 and 6 consecutive B pictures.
For each we checked the opening decision at every millisecond
from zero through ten seconds. The old decision missed 42 targets
each with the limits of 3 and 6. The new decision missed none in
60,006 comparisons against the timestamps of retained pictures.
The threshold while still receiving pictures matched at every
step. After a real seek through the Player reader to 9.950 s,
FFmpeg decoded the original final image in all six cases from
the retained packets. These are host results. The paused image
on the panel remains unverified. Undo by restoring the earlier
opening counters in Base.

## HEVC color processing across a format change

**December 29, source after `3940ece`.** The opening picture selects
whether the decoder must use a second queue for Dolby Vision light
information. A change of streams can keep the same size and timing.
Only an opening in profile 5 had further Dolby Vision checks. A
later profile 5 picture in a normal HEVC film could therefore reach
the decoder without its color processing.

Check before either queue accepts a new HEVC picture. A change into
or out of profile 5 needs another decoder setup. Before the first
picture is ready, tell the sender it may try another form. After that,
stop the incompatible film. Keep a normal HEVC film playing across
HDR10, HLG and compatible profile 8.1 pictures. A packet with only
parameters has no image to check. A retry at the head of the picture
queue retains its decision because its light information may already
have left the packet.

The host reader agreed with the previous metadata ranges and the
original MP4 unit headers for 1,830 pictures. Both profile 5 films
needed the extra processing for all 676 pictures. None of the other
1,154 pictures needed it. Searching 86,479,948 bytes for every picture
took 3.13 ms at the median of seven optimized runs on the host.
Applying the previous search to all pictures would take 11.50 ms.
The previous release checked only the opening in ordinary HEVC.
The comparison measures search cost alone. CPU cost on the TV is
unknown.

An ARM test used the first real 4K packet of each film. It refused
HDR10 and 8.1 switching to profile 5, profile 5 switching to HDR10,
and the change in profile 5 from 24 to 60 fps. HLG to 8.1, 8.1 to
HDR10 and 24 fps profile 5 continuing at 24 passed. A profile 5
description at the end of a 6,287,360 byte picture caused a refusal
before playback. A following HDR10 picture passed in a new stream.

No panel or decoder trial. The [first-use memory warning](#both-halves-at-24-and-30-fps)
remains unresolved. The HDMI path and the advertised rate limits
are unchanged. Undo by reverting the Base checks and their build
dependency together.

## Checking a VP9 block before delivery

On `7e7649f` only Base could check VP9 frame dependencies. Use
[one reader](../../line/src/cast/video/vp9.rs) and the same
[decoder reference rules](../../line/src/cast/video/vp9/kept.rs)
for both Base and Player. Base still checks and adjusts the bytes
at the decoder. A file reader can now check the proposed block
without changing any bytes, before it hands them to Base.

For a file with one timestamp per block, require an independent
first picture and just one new visible picture at the end of each
block. Follow hidden references before that picture. An unsupported
profile, reference or repeat can require conversion. A truncated
header is still a read error. A failed block leaves the preceding
state intact.

In 16 reader checks and 28 Base queue and stream checks on the host,
the new check and the decoder agreed on the saved references after
a hidden picture and a visible one. The checks include the previous
limits on probability sets, repeats, partial writes and seeks. No
Cast capability or hardware limit changed. Revert the shared reader
change after reverting any client that uses it.
