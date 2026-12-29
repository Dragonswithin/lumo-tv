# Review of Cast and menu graphics on the TV

**December 26, 2026 · M60-D1 · Independent review by Claude, for the sessions
working on Cast, the menu and Web**

This page explains where the time went in the two Cast timing runs on the TV
and lists proposed changes in order of expected effect. It is a review of the
source and saved measurements, without access to the TV. Section 3 has a few
checks on a PC, and section 6 a change in the base. Each section separates what
was measured from what is inferred. Driver evidence is in the private
`lumo-tv-vizio/docs/graphics-review.md`.

## Summary

Updated December 27 with the follow-up measurements below.

1. The [Cast worker](cast.md#reading-controls-outside-the-presentation-thread)
   moved page reads and scans off the presentation thread. On the TV the
   720p30 clip went from 151 to 195 fresh exchanges out of 300. The original
   260–300 ms per page was an estimate. The worker measured 85 ms reading
   and 34 ms scanning on average.
2. The [large shade test](#follow-up-from-cast) now exercises frequent
   changes to the receiver's controls in the guest. Keep it in comparisons.
3. The [Level 3.1 trial](#level-31-in-the-disconnected-receiver) left
   direct MP4 playback unchanged and blocked a working 720p30 MediaSource
   stream. Keep the current answer until a sender demonstrates fallback.
4. The driver's native pixmap route is a dead end. Stop looking there.
   Another route worked in the emulator, and Cast no longer
   [needs either](#4-the-drivers-pixmap-route).
5. Opening Settings on the TV [missed fewer refreshes](web-graphics.md#settings-over-hdmi-5)
   with the GPU. Focus moves ran on the CPU without a late interval in
   either walk. Entering Picture and returning still cost time.
6. The restart in the chip decoder trial does not fit a blocked chips thread
   alone. Restart reporting and kernel protection passed separate guest
   checks. Both stayed out of the Web, menu and Cast comparisons on the TV.

## 1. The cost of a page change

### Measured on the TV

Same ten-second 720p30 clip, release `f410fb5604b2`:

| Counter | Value |
| --- | ---: |
| Pictures drawn and exchanged | 151 of 300 |
| Page changes (`controls`) | 20 |
| Bytes of controls | 110,991,360 |
| Paint, mean / maximum | 56.1 / 340.0 ms |
| Gap between pictures, mean / maximum | 64.7 / 350.0 ms |
| Mean difference between consecutive gaps | 64.7 ms |

That is **5.5 MB per page change**, about 723 full-width rows. In the guest a
change was 166 KB.

### Worked out from those numbers

Total paint time was 151 × 56.1 ms = 8.47 s. The offscreen measurement for a
720p picture on this GPU was [18.4 ms](web-graphics.md#prior-tv-measurements).
Allow 18–25 ms for each of the 131 draws without a page change. The remaining
5.2–6.1 s would belong to 20 page changes, or **about 260–300 ms** each. The
340 ms maximum and the large differences between gaps agree with that. The
split between the steps below has not been measured.

### Where it happens

[`Movie::prepare`](../../cast/src/gpu/movie.rs) does all of this in sequence
while the next picture waits:

| Step | Why it is slow on the TV and fast in the guest |
| --- | --- |
| `device.read_exact_at` of the whole 8.3 MB page | The CPU reads display memory without a cache. An earlier [GPU readback](web.md#real-tv-rendering-and-media-checks) of the same size took 102–105 ms. That is a different path, so time this one. |
| `controls()` looks for alpha in every row | Up to two million separate byte tests |
| `controls()` divides three times for each translucent pixel | The Cortex-A9 has no integer divide instruction. Each division is a library call. This could cost as much as the read when the page has a large translucent shade. |
| 5.5 MB through a socket | Copied into the kernel and out again |
| `glTexSubImage2D` | About 11 ms at the measured upload rate. **Probably the smallest part.** |

The CPU renderer has the same readback in [`paint.rs`](../../cast/src/paint.rs)
and then repaints the old and new footprint of the controls. It probably
explains much of the 83 ms mean in the
[previous run](cast.md#video-timing-on-the-tv). That run has no page counter.
Its 93 exchanges for 93 pictures do not rule page changes out, because `listen`
combines a page and a picture that are ready together.

### Proposed changes, one at a time

1. **Time each step.** Add separate totals for page read, scan and conversion,
   send, and upload to [`timing.rs`](../../cast/src/timing.rs). Every later
   comparison needs them.
2. **Stop converting to straight alpha.** The page is already premultiplied.
   `player_controls()` in the [compositor](../../web/gpu/compositor.c) already
   blends premultiplied pixels with `GL_ONE, GL_ONE_MINUS_SRC_ALPHA`. Give the
   Cast page an operation of its own with that blend and delete the divisions.
   Leave `CONTROL` alone. The TV's own controls use straight alpha there.
3. **Take the page off the presentation thread.** One worker reads and scans a
   page while pictures continue with the previous controls. The next draw picks
   up the finished result. Keep these rules:
   * Acknowledge the receiver's flip only after the read has finished. The
     receiver may draw into that memory after the reply. It is also a natural
     limit of one page in flight.
   * Set a minimum interval between page reads during playback, for example
     200 ms. A progress bar does not need more.
   * Drop a finished page if a clear, seek, hidden layer or exit came first.
   * While the movie is paused or has not started, show a new page at once.
   * Drain and the final exit wait for the worker, with the existing limit.
4. **Send only what is lit.** One rectangle around a title at the top and a bar
   at the bottom covers most of the screen. Use the two strips of
   `PLAYER_CONTROLS` or the rows of `PLAYER_ROWS`. Both are premultiplied and
   exist already. In the guest, [rows](web-graphics.md#player-controls) cut
   receive time from 37 to 4.7 ms. Their limit is 540 rows, so keep a path for
   larger pages.

**Expected result.** Without page work, a draw of 18–25 ms with an overlapped
exchange is close to the 33.3 ms that a picture may take. That is the target
for 720p30, with little to spare. If steps 2 and 3 leave the count near 151,
this explanation is wrong. The step timers will show which part is.

### Reproduce it in the guest

The fixture's page is too quiet. Add a case to
[`clip.html`](../../cast/tests/clip.html) that changes a translucent shade of
1920 × 720 or more at least twice per second during the whole clip. The guest
does not charge the TV's price for uncached reads or divisions, so also check
the counts: page reads on the presentation thread must be zero while a movie
plays. Count and structure carry over to the TV. Guest milliseconds do not.

### Follow-up from Cast

The [three guest comparisons](cast-presentation.md#updating-the-receivers-controls-during-a-movie)
now isolate the scan from the page read and the draw. On the 1920 × 756
shade, keeping premultiplied color reduced mean guest scan time from
98.34 to 1.71 ms. In the worker version all twelve reads ran outside
the presentation thread. Both variants delivered all 150 pictures in
those trials. In a busier qualification run the worker delivered 145,
with all nine shade changes observed on the panel. The final control
upload and first use of a new texture can still delay a picture.
Only one page can be in flight. There is no fixed throttle on
interactive controls.

The [subsequent TV run](cast.md#reading-controls-outside-the-presentation-thread)
measured 85.3 ms reading and 33.7 ms scanning per page off the
presentation thread, then 39.0 ms sending and 31.0 ms waiting.
The TV exchanged 195 of 300 fresh pictures. The same source produced
24 page changes in this run. Reducing tile traffic remains useful.
The 60 fps run also exposed a sound stall while compressed pictures
were blocking the shared connection. [Limiting outstanding video](cast.md#keeping-audio-flowing-under-decoder-load)
let the same 60 fps clip finish with 278 fresh exchanges of 600. Peak
video delay was still 4.623 s. Check the last fresh frame and wall
clock in addition to the sender result.

## 2. Copies of each picture

In the same run, `send` averaged 6.9 ms and `receive` 6.0 ms for 1.38 MB. A
decoded picture is copied into the shared file, into the helper's `Vec`,
through a socket, into the renderer's buffer and then into the textures.

After section 1, let the renderer map the player's picture file read-only and
upload from it. Pass the descriptor once at the start. The existing receipt
already protects the file from reuse. It would have to follow the texture
upload instead of the helper's copy. This removes two or three copies. It also
gives the renderer one more file, so review its sandbox with that change.

**Trial in the guest.** The launcher creates one 3,110,400-byte unlinked
file before accepting media. The player alone receives write access.
The renderer accepts a single read-only descriptor after startup and
checks the type, access, link count and size. It releases the picture
only after the plane uploads return. A clear can arrive before any
browser page. The offline control, large shade, small stream, change
of resolution, seek and external stop all passed. The first HTTP run
exchanged all 300 pictures, with 292 of 300 mixer intervals exactly
two refreshes. Check the 60 Hz panel separately.

**TV follow-up, December 27.** In the [matched silent trials](cast.md#shared-pictures-on-the-tv),
only the launcher and version changed. At 720p30 the player exchanged
247 of 300 new pictures, up from 202. At 720p60 it exchanged 370 of
600, up from 285. Mean receive plus paint fell from 46.89 to 33.68 ms
and from 47.46 to 32.69 ms respectively. The newer receive time
includes the plane upload that used to count toward paint. These
measurements overlap other work and cannot predict the panel rate.
The 30 fps test recorded zero peak decoder lag but still had 53 gaps
longer than 50 ms. The next comparison should count the bytes spent on
partial control changes and the corresponding long gaps.

## 3. What the TV promises to senders

`plays_video` in [`lib.rs`](../../cast/src/lib.rs) ignores its level argument.
An app that adapts its quality may therefore choose 1080p, or 720p at 60 Hz.
**In the 720p60 test on the TV the decoder did not keep up.** It needed 21.9 ms
per picture, and there were 16.7. That is about 46 pictures of 720p per second,
while the browser and the display also used the processor. 1080p has 2.25 times
as many pixels, so about 20 per second would be left. That is a calculation.

**Proposal tested below.** Advertise H.264 up to Level 3.1 to encourage
apps to choose a lighter stream. Chrome 84 can ask about an explicit
codec level before it opens the media.

* The level is ten times its number, so 3.1 arrives as 31
  ([interface](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/chromecast/public/media/media_capabilities_shlib.h)).
* `isTypeSupported` and `addSourceBuffer` can use the level in the codec
  name. The app decides whether to try a different stream after refusal.
* For a plain MP4 the browser does not know the level and passes
  [the lowest one](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/media/base/media_types.cc).
  The level in the file can differ from the one in this initial query.
* Compare `level > 31` and nothing else, and leave `supports_video` for
  `SetConfig` as it is.

### Level 3.1 in the disconnected receiver

**December 27, 2026 · M60 guest, divisor 1.** The control library
rebuilt from the archived `fcdfe79587ee` source matched the saved
library byte for byte. In a second fresh guest, only the capability
answer changed. Both builds used the same base, software decoder,
CPU presentation and guest loopback server. Neither included the
separate restart or kernel protection changes. The reference card
matched after each run.

| Request | Control | Advertise through 3.1 |
| --- | --- | --- |
| Direct HTTP MP4, 720p30 High 4.0, AAC, 2,996,301 bytes | End at 10.005333 s | End at 10.005333 s |
| MediaSource, 720p30 High 3.1 (`avc1.64001f`) | End, 30 pictures | End, 30 pictures |
| MediaSource, 720p30 High 4.0 (`avc1.640028`) | End, 30 pictures | `addSourceBuffer` threw `NotSupportedError` before the file request |
| Native HLS, one MPEG-TS segment with AAC, High 3.1 or 4.0 | Both playlists fetched, no segment, media error 4 | Same result |

The direct MP4 sent all 300 pictures and the emulated speakers produced
all ten cues in each run. Both returned to HDMI-5 with no watchdog reset.
For the MediaSource comparison, encode one second of 1280 × 720 at
30 fps at each declared level in fragmented MP4. Check the level with
`ffprobe`, create the matching source buffer, then fetch and append
the segment. For explicit Levels 3.2 and 4.0, `canPlayType` changed
from `probably` to an empty answer and `MediaSource.isTypeSupported`
changed from true to false. Native HLS used a playlist URL directly
on the video element. An app that parses playlists itself and uses
MediaSource could behave differently.

**Decision.** Keep the current capability answer. The proposed filter
would reject the codec requested by [the existing fixture](../../cast/tests/clip.html)
even for 720p30. It would leave the direct MP4 path open. Test an app
with two real alternatives and confirm its selection before revisiting
this proposal. These guest checks establish neither physical throughput
nor phone playback. The trial library and generated files were discarded.

### Decoder build and filtering

**Checked and closed: the decoder's build.** It uses the fast vector unit of the
processor. The build with [`cast-decoder.sh`](../../tools/cast-decoder.sh) has NEON
on and 139 such routines, among them motion, transforms and the smoothing filter.
FFmpeg learns the processor's abilities from the start data of its own process,
without a file that the player's sandbox could hide.

**Small, for later.** `skip_loop_filter = AVDISCARD_NONREF` leaves the smoothing
out of pictures that no other one is built from. On a PC that saved 4 % of the
time at 720p30, 9 % at 720p60 and 13 % at 1080p30, with hardly visible
differences (62 dB on average). Use it only while the decoder is late. It does
not make 1080p possible.

### How many late pictures can the decoder skip?

**December 27, 2026 · PC only.** In a separate test, the
candidate asked FFmpeg to skip
whole pictures that no later picture needs. The ten-second 720p60
file matched the [TV control](cast.md#keeping-audio-flowing-under-decoder-load)
byte for byte. We passed all 600 compressed pictures to the same
[decoder](../../cast/codec.c) in decoding order with their original
presentation times. The reference release for that test,
`fcdfe79587ee`, had no such policy.

| Test clock or policy | Requests to skip if safe | Pictures decoded | Median PC CPU time |
| --- | ---: | ---: | ---: |
| Decode everything | 0 | 600 | 637 ms |
| Running clock starting at 100 ms and advancing 16.5 ms per packet | 249 | 470 | 516 ms |
| Give the policy a fresh reading of 10.005333 s for every packet | 379 | 402 | 446 ms |
| Ask FFmpeg on every packet, to measure the limit | 600 | 401 | — |

The third row calls `Quality::request` directly to force late input.
With the normal clock checks, an unchanged reading went stale and
skipped nothing. An on-time clock also skipped nothing. In every run
checked for picture content, the retained I420 checksums matched the
full decode at the same timestamps, including the first picture and
the last one at 9.983333 s.

Times are process CPU for the full clip, seven interleaved runs per
timed case without copying pixels, calculating checksums or drawing.
Even in the most favorable case only 199 pictures can be omitted.
The saving on the TV and the delay after the last sound still need
measurement. The tests used a disposable copy of the source.

## 4. The driver's pixmap route

The driver advertises `EGL_KHR_image_pixmap`. Its DirectFB validation
callback rejects native pixmaps. The emulator team confirmed the result
in a disconnected ARM guest with the archived driver. Eleven of seventeen
configurations advertised pixmaps. With each of two window adapter
handles and both pixmap creation calls, all 44 attempts using those
configurations returned `EGL_BAD_NATIVE_PIXMAP`. The other 24 returned
`EGL_BAD_MATCH`. Creating a native pixmap image returned
`EGL_BAD_PARAMETER`. This rules out that route for the
[Cast buffers](cast-presentation.md#can-a-decoded-buffer-go-straight-to-the-gpu)
with the tested driver. No physical test was needed.

One other route has no copy at all: show the receiver's page on its own
display layer above the movie, and let Lumo's menu take that layer when
needed. The [layer test](web-graphics.md#updating-controls-without-drawing-video-again)
showed two layers in the guest. Two questions are open: who owns the layer
during a change, and how the layer blends premultiplied pixels, because it is
known to expect straight alpha. Consider this only if section 1 is not enough.

**December 27: Cast works this way now.** The chip decodes the movie and shows
it below the page, so nobody copies the page. The receiver's own graphics
context divides each color by its opacity. On the TV, fading controls ran at
29.97 pictures per second over a 1080p30 movie. Before, it was 3.55.

**A copy by the GPU** also exists as a route. The second program opens a finished
window of the first one for reading and copies it into a texture of its own. In the
emulator all 108 pictures of six runs were right. It depends on the order in which
this one driver asks for its frames, and one unexpected change of memory in an early
trial was never explained. No TV has tried it. It would only help with a movie that
the chip cannot play, or if Lumo had to blend pages of two programs itself.

## 5. The menu

Measured on the TV at the start of the base: 127 ns for eight bytes in a single
store, 25 ns in a `write` call and 29 ns with all processors.

* A full 1080p frame therefore needs at least 26 ms to write. One refresh
  lasts 16.7 ms. **The CPU cannot move the full screen at 60 Hz**, however
  fast the drawing is.
* Four processors did not write faster than one. The bus is the limit. During
  a movie the extra threads only take time from the decoder. Compare one writer
  with four on the TV.
* On the GPU, a full-page upload took 17 ms and a full-screen draw 15 ms. If
  every step uploads a page, the GPU loses. It wins when the textures stay and
  only their positions change.

**Proposal.** Keep the CPU path for focus moves, volume and other small
changes. Use retained textures for full-screen fades and scrolling, with the
three-slot overlap. Before switching anything, record the new
`{"order":"graphics"}` counters for one fixed walk through the menu, on the
current CPU path on the TV.

### CPU baseline on the M60-D1

**December 27, 07:25 UTC.** The TV kept `817ba47a89c3`. The
[control](../../web/gpu/tests/menu-baseline/) adds only timing to
the Base from `f410fb5604b2`. The release changed one executable
and the version. Cast had its own GPU renderer, Web and the native
menu kept their CPU paths. HDMI-5 supplied 1080p120 SDR. The menu
uses a separate refresh estimate of 16,683 µs.

The paired remote sent Menu, Down, Down, OK, Back and Exit. Between
keys the owner read `lumo-base graphics`. Each row gives differences
of cumulative counters. The display call includes writing and waiting
for the layer to exchange. The counters cannot separate those costs.

| Action | CPU exchanges | Draw total, ms | Display total, ms | Intervals | Gap total, ms | Gaps ≥1.5 refreshes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Open Settings | 6 | 31.473 | 177.261 | 5 | 169.997 | 5 |
| Move to Backlight | 15 | 21.146 | 231.733 | 14 | 230.018 | 0 |
| Move to Picture | 16 | 14.058 | 261.627 | 15 | 250.001 | 0 |
| Open Picture | 11 | 63.453 | 200.928 | 10 | 249.978 | 5 |
| Return to Settings | 11 | 61.086 | 193.139 | 10 | 239.961 | 4 |
| Close | 3 | 4.527 | 96.170 | 2 | 69.995 | 2 |

There were no exchange failures, gaps of 2.5 refreshes or more, or
60 ms stalls in the walk. Scene preparation took 136.703 ms across
191 calls including unrelated events and polls between keys. The
displayed intervals measure software completions, not panel samples
or the delay from pressing a key. The same guest walk had zero missed
refreshes in 64 intervals. Guest throughput cannot predict this TV.

**Decision.** Keep focus updates on the canvas. Measure retained GPU
textures for opening, closing and changing large panels against this
walk. Recheck the final picture, reversal and interruption by overlays.
One run does not establish the in-room appearance or a reliable FPS
for other screens. All picture settings read back unchanged.

### GPU opening on the M60-D1

The [later comparison](web-graphics.md#settings-over-hdmi-5) used a
fresh CPU control after the Web update. It repeated the same ten keys
on each build, including three openings. Late intervals during opening
fell from 13 of 20 to one of 16. Closing had only three measured
intervals on the new build. Entering Picture and returning still used
the CPU and had 12 late intervals out of 16. The next change made the
CPU fast enough for all of them, so the GPU no longer draws Settings.

### The canvas at the pace of the panel

**December 27, 2026, 18:57 UTC. Kept.** Release `0f4e97db91b3` over
`7f1c52ff7732`. Only `lumo-base` changed. The slide between the pages of
[Lumo Hub](hub.md) came with the same release.

**Why the old one was late.** Lumo asked the driver to wait until the
panel had taken a picture. The driver looks for that only at its timer
tick, so the answer came 0 to 10 ms late. With two frames, nothing could
be written before it. About 7 to 10 of 16.7 ms were left, and a page
change needs more.

**The change.**

* The exchange returns at once. The panel takes the new frame at its
  next refresh. Counters and a film on the TV show no torn picture.
* `refresh.rs` keeps the panel's clock. A refresh takes 16,681.48 µs.
  The panel and the system clock run from one crystal, so one good
  reading is enough for hours. After a rest, or if a reading does not
  fit, the driver waits once more and the clock is set again.
* `pace.rs` says when the hidden frame is free, when to exchange it and
  for which moment to draw. A movement follows the time at which the
  picture is seen.
* Three frames instead of two. A picture can be written while the last
  one still waits for the panel.
* A panel is drawn once and then moved. Large areas are shared between
  the four processors.

**Measured on the TV.** The control was `3d063de822b2` with the GPU
opening. Both had a 1080p120 signal on HDMI-5 and got the same 24 keys
twice. An interval is late at 1.5 refreshes or more.

| | Pictures | Late intervals | Mean interval, ms |
| --- | ---: | ---: | ---: |
| Settings, before | 167 | 21 of 133 | 19.61 |
| Settings, after | 256 | 1 of 207 | 16.76 |
| Input choice, before | 46 | 0 of 36 | 16.67 |
| Input choice, after | 96 | 0 of 78 | 16.68 |
| Watch, before | 18 | no movement | |
| Watch, after | 245 | 0 of 194 | 16.68 |

No interval reached 2.5 refreshes and no exchange failed. OK and Back
inside of Settings went from 18 late of 37 to 0 of 51. A phone filmed the
control keys at 60 pictures per second. It followed 12 openings and
closings. In 11 of them, every picture of the film shows the panel at the
calculated place. The other one has the one late step that Lumo counted
itself. Page changes, the input choice and focus moves were only counted,
not filmed.

**Without a signal** (HDMI-3, release `2bc8219717f0`), Settings, Picture
and the input choice took 220 of 223 steps in one refresh, and one of the
others was late. The first picture came 8 to 13 ms after Menu. So no
renderer has to be kept warm for the first key. That would cost 27.5 MB.

**Not at 60 in this release:** the keyboard for a name (about 30), the
page Sound (4 of 9 steps in one of two runs), and Settings over Lumo Hub.
The last one has [a change of its own](hub.md#the-menu-over-hub).

That release included the earlier archive under `rollback/`. Use the
[fixed fallback](../alone.md#one-update-for-the-ready-changes) for current updates.

### The keyboard as a page, and fewer pauses

**December 27, 2026. On the TV since release `0a13c963d935`,** the cheaper
answer in the last point since `742de03fd53b`. The keyboard has a letter in nearly every
row. The TV needed about 20 ms to draw and write one picture of it on its way,
so it came and went at half the pace or less.

* The keyboard is drawn once. Then the panel moves the whole screen by the
  start row of the layer, as between two pages of Lumo Hub. The menu goes
  up meanwhile and comes back from above. Over a page of Lumo Hub, which
  stays where it is, the keyboard still moves alone.
* The help below a list begins when the bar has arrived. Before, it waited
  for the slow end of the bar's way, and one picture in each step of the
  focus showed no change.
* Programs only ask the base for something many times a second. Chromecast
  asks for the input every 200 ms. The base answers in the same loop that
  draws, and it put the whole scene together again after each answer. On an
  open page that takes the TV about 1 ms. Now an answer that changes nothing
  leaves the scene alone.
* The answer itself took longer still, if it had all settings. A phone asks
  for them with each poll, and `lumo-cast` every five seconds. For the word of
  one value the base made a list of all words of that setting, and for each
  setting it put the whole tone of the TV together. In the guest at about the
  TV's speed the answer now takes 4.3 ms instead of 11.3. A picture has 16.7.
  Answers do not wait for the end of a movement, because one thread serves all
  programs in turn and keys would wait behind them.

**In the guest,** with its processors slowed down to about the TV's speed,
drawing and writing took these times. A guest cannot say how long the TV
needs. It only compares two versions.

| | Before | After |
| --- | ---: | ---: |
| Keyboard comes | 11 pictures of 15 ms, the longest 19 | 1 picture of 22 ms |
| Keyboard goes | 11 pictures of 15 ms, the longest 20 | 1 picture of 21 ms |

**Measured on the TV,** by Lumo's own counters, with a 1080p120 signal on
HDMI-5. Nobody filmed it. A step is the time between two pictures that the
panel showed.

| Steps in one refresh | `2bc8219717f0` | `0a13c963d935` |
| --- | ---: | ---: |
| Keyboard comes, one time | 2 of 6 | 15 of 15 |
| Keyboard goes, one time | 0 of 5 | 15 of 15 |
| Settings, its pages and the keyboard, 43 keys | 445 of 472 | 475 of 476 |
| Settings and the input choice over Lumo Hub, 18 keys | not measured | 216 of 216 |

The one step of two refreshes came with Back, while Chromecast's receiver
used the processor. No exchange failed and no setting changed. The first
picture came 11 to 14 ms after the key.

The cheaper answer, on the TV with HDMI-5 and 16 page changes in each run:

| | `36a81c7e7a79` | `742de03fd53b` |
| --- | ---: | ---: |
| One answer with the state of the TV | 13.2 ms | 5.5 ms |
| One answer with all settings | 35 ms | 16 ms |
| Late steps while a program asks for the state four times a second | 12 of 204 | 2 of 222 |
| Late steps while nobody asks | 5 of 214 | 3 of 218 |

**Undo.** Install the release before.

### Menus over a Cast movie

**December 28, 2026. On the TV: the priority since release `8334685717fe`, the
pages that come from below since `129372eabf8e`, the level that stands alone and
the choice of the input since `e6c94c776f70`.** Over HDMI and Lumo Hub the menus
were smooth. Over a movie from Chromecast they were not, and with 4K at 60
pictures a second they were far from it. Two things are short then:

* **The memory.** A menu that is painted anew for each picture writes most of
  its panel each time. The chip reads and writes the movie in the same memory.
  Painting took 15 to 18 ms for each picture instead of 5.
* **The processor.** The threads that feed the movie, and the page of
  Chromecast, pushed the thread that draws off its processor in the middle of
  a picture.

**The change** has three parts, two for the memory and one for the processor:

* Over the picture of an input, Settings and each page below it are floors, as
  the pages of Lumo Hub and the keyboard are. A page is painted once. Then the
  layer moves the whole screen by its start row, and no pixel is written for
  that. Settings now comes up from below and leaves the same way. A page comes
  from below its list, and with Back the list comes down again.
  A level that stands alone low in the picture
  is the floor below its list.
* The choice of the input moves the same way if nothing else is on the screen.
  The screen then moves only as far as the cards are high, because the rest of
  the way would show nothing. So the cards are there with the first picture.
* The threads that draw go before all other programs (nice value -10). What
  they start later has the usual place again.

Over a page of Lumo Hub everything still moves by itself, because the page has
to stay where it is.

**Measured on the TV,** by Lumo's own counters, muted, with films of our own
through the real receiver. "First" means that the drawing threads had the value
-10, in two runs from outside and in the others by the release itself. Nobody
filmed it. The numbers count the steps that took one refresh, so that the menu
moved at 60 pictures a second.

| | H.264 1080p60 | First | HEVC 2160p60 HDR10 | First |
| --- | ---: | ---: | ---: | ---: |
| Settings and pages, before: painted anew | 223 of 265 | 420 of 430 | 4 of 123 | 65 of 249 |
| **Settings and pages, now: `4fa3d5c9a5be`** | | **240 of 240** | | **235 of 237** |
| Keyboard, painted once and moved | 180 of 180 | 180 of 180 | 178 of 179 | 180 of 180 |
| The focus goes to another row | 229 of 242 | 665 of 667 | 156 of 207 | 535 of 612 |
| A level stands alone and goes back to its list, before | not measured | 140 of 231 | not measured | 6 of 145 |
| **The same now: `e6c94c776f70`** | | **90 of 90** | | **90 of 90** |
| Choice of the input comes and goes, before | 36 of 37 | 38 of 38 | 4 of 20 | 6 of 23 |
| **The same now: `e6c94c776f70`** | | **60 of 60** | | **60 of 60** |
| Its focus goes to another card | 16 of 16 | 16 of 16 | 16 of 16 | 16 of 16 |
| A notice comes and goes | not measured | 19 of 19 | not measured | 17 of 18 |

**How long it takes.** Settings needs 15 refreshes to come or to go, 0.25
seconds, and before it was 10. A page and the way back need 15 instead of 14, the
choice of the input 10 as before. On HDMI-5 the movement begins about as soon
after the key as before. That is worked out from the time of the last picture:
the counters of `lumo-base graphics` count the first pictures of a slide only when
the whole new page is written, and as one picture.

In the run with `e6c94c776f70`, Settings opened four seconds after the movie in 4K
had begun. Then 55 of 57 steps of Settings and its page took one refresh. On
HDMI-5 all 338 steps of that run did, four minutes after a start. No picture of
a movie was left out in any run.

**In the guest,** 138 of 147 pictures at rest are the same before and after. In
eight of the others the words "No signal" stand elsewhere, because they wander,
and one was taken in the middle of a change of the input. A page change has 15
steps of one refresh each and the choice of the input 10, also when keys follow
each other quickly.

**Still open.**

* **The focus in the first ten seconds of a movie in 4K at 60.** The page of
  Chromecast and the start of the movie use the processors and the memory then.
  38 of 75 steps took one refresh. Most of the others are an even 30 pictures a
  second, which is what `LATE` in [`pace.rs`](../../base/src/pace.rs) is for. Five
  were longer. They belong to rows for which the long list on the page "Picture"
  moves, so that all of it is painted anew. That takes 16 to 26 ms for each
  picture then, and 3 ms at other times. This stays as it is, as a known limit.
* Beside something else, such as the volume or a notice, the choice of the input
  is still painted anew for each picture.
* The volume was not measured over a movie, because the TV had to stay silent.
  It is about as large as a notice.
* Once, about three minutes after a start and with HDMI-5 on the screen, writing
  into the screen memory took two to three times as long as usual, and Settings
  came at 30 pictures a second or less. Four minutes later it was right. The
  reason is not known. The new pages need far fewer of these writes.
* Nobody has watched the new movements on the TV.

**Undo.** Install the release before.

## 6. The unexpected restart

The likely cause is now known, and the decoder works. See [the chip's decoder
and the memory guard](#the-chips-decoder-and-the-memory-guard). What follows is
the earlier search. It was right that the whole system stopped at once.

[Playback prerequisites](playback-prerequisites.md#hardware-risks-from-the-earlier-player)
looks mainly at a blocked chips thread. The times do not fit that alone. In
the trial build the main program went on sending signs of life for up to
20 s after the last news from the chips. The power controller then waited
another 29 s. A restart by that path comes **about 44–49 s** after the block.
Network and login are separate programs and would keep answering until then.
In the trial, the sender lost its status 20 s after the first `PLAYING`, and
login and remote stopped answering too.

This suggests that the whole system stopped, for example in a driver or on the
bus. It is an inference from the recorded times. Check the raw times of the
login and remote failures first.

**An earlier version of this page was wrong.** It proposed to log why the
controller had started the TV. Its answer is the same after an ordered restart
and after a missing sign of life. That was tried with the controller's own
program in the emulator's model of the chip.

**In the base, on the TV since December 28.** [`restart.rs`](../../base/src/restart.rs)
leaves a word on the card before each restart that Lumo orders, and as soon as
the base holds the signs of life back because the chips are silent. The next
start compares it with the controller's answer and writes one of these lines
into the kernel's log:

| Line | Meaning |
| --- | --- |
| `the power controller has restarted the TV, as ordered` | A person, a phone or an update wanted it. |
| `…, because the chips did not answer` | Lumo itself still ran for at least 20 s. |
| `…, and Lumo did not expect it` | Lumo had no time for a word, so look for something that stops the whole system. Restore mode and the first restart from an older release say this as well. |

Read it as root with `dmesg` soon after the start. The log is in memory and older lines
go first.

* Test driver and memory setup separately from playback in any future plan:
  opening the input, reserving memory, attaching the buffer, then the first
  picture.

## The chip's decoder and the memory guard

**The chip's own video decoder works on the TV, up to 4K at 60 pictures per
second.** On December 27, 2026, from 16:08 UTC, a test program of ours fed it
whole clips without showing or sounding anything. The kernel reported nothing
and the TV did not restart.

| Clip of ten seconds | Taken in step with the clock | Processor time to hand over one picture |
| --- | ---: | ---: |
| H.264 720p30, 2.6 Mbit/s | 300 of 300 | 0.55 ms |
| H.264 1080p30, 5 and 6 Mbit/s | 300 of 300 | 1.0 and 1.2 ms |
| H.264 1080p60, 8 Mbit/s | 600 of 600 | 0.84 ms |
| HEVC 1080p60, 6 Mbit/s | 600 of 600 | 0.67 ms |
| HEVC 2160p30, 15 Mbit/s | 300 of 300 | 3.5 ms |
| HEVC 2160p60, 25 Mbit/s, 8 bits | 600 of 600 | 2.9 ms |
| HEVC 2160p60, 25 Mbit/s, 10 bits | 600 of 600 | 3.6 ms |

The decoder also counts what it shows. By its firmware, it hides the first five
pictures after every start and still counts them. In a second round, 300 of 300 pictures of
720p30 were shown, 599 of 600 of H.264 1080p60, and all 600 of HEVC 1080p60 and
2160p60, 8 and 10 bits, at an even 60.0 per second. Writing in steps of 32 bytes
instead of 4 brought 2160p60 down from 2.9 to 1.2 ms for each picture.

**On the screen:** at 16:43 UTC on December 27, a test program played ten seconds
of 720p30 and ten of 1080p60 on the TV itself. The decoder counted 300 of 300 and
599 of 600 pictures as shown, at an even pace. The owner watched it and found it
much better than anything that Lumo TV had shown before. No installed release
plays this way yet.

**HEVC and HDR10 are right on the screen, with the decoder's switches.** The owner's
phone filmed two rounds of clips in 1080p60, each different in one thing. At 17:11
UTC, H.264 and HEVC with 8 bits were clean, and HEVC with 10 bits was scrambled, with
ordinary colors and with HDR10 alike. At 17:23 UTC the decoder got two switches that
lay the pictures out in longer rows:

| Clip with 10 bits | On the screen |
| --- | --- |
| With the switches | Clean |
| HDR10 with the switches | Clean, right colors |
| Without them, at 60 per second | Scrambled |
| Without them, stopped or at half speed | Clean |

So the pictures were right in memory, and only reading them at full speed failed with
the short rows. The decoder had counted every picture of every clip as shown. A count
says nothing about how a picture looks, so look at the panel before you trust it.

**4K and VP9.** Measured behind the PC's picture, so nobody has seen these yet:

| Movie | Shown |
| --- | --- |
| HEVC, 4K, 60 per second, 10 bits, 150 seconds | 9,000 of 9,000 |
| VP9 like YouTube's, 1440p, 60 per second | 299 of 300 |
| VP9 like YouTube's, 4K, 30 per second | 238 of 240, twice |
| The same with the switches that HEVC needs | 220 of 240 |

VP9 in 4K at 60 is too much for the decoder. At 18:26 UTC a real YouTube video of that kind
came out whole, 720 of 720 pictures, but only 32 per second. A picture took 29 ms whether it
had 600 bytes or 800,000. The chip's own software does not know VP9 with 10 bits, the form in
which YouTube sends HDR.

A VP9 movie may contain pieces of one byte that only say "show an earlier picture again". On
December 27 at 18:09 UTC such a clip hung the decoder, and the TV restarted by itself. The
YouTube videos read so far have none: 24 seconds in 1440p and 12 in 4K of one video, and 27
seconds of a film. No player may hand such a piece to the chip.

**What a person misses at the start.** In the same film the screen was dark for 0.56
seconds between the page and each movie. The first picture to be seen was number 25,
so 0.42 seconds of the movie stay hidden, and 0.68 seconds after the input was just
selected. Keeping the decoder open between movies is to shorten that.

**4K needs one more step.** It uses more lines to the panel than 1080p, and only
Lumo's base can announce that. The test program could not show it.

**Not measured yet:** 4K on the screen, a change of size during a movie, sound,
VP9, protected movies and hours of playback.

**Open:** in two early trials with the clock faster than the decoder could
follow, the chip's own firmware tried to write outside its memory. The guard
stopped it at least 128 times and nothing else happened. No run at normal speed
did this. The count was the same before and after each. Since the calls were
corrected, it has not happened again, also not at 1.5 and 2 times the normal
speed. So it is no reason to hold back a release. Read the count in every trial
and look for the cause beside the other work.

In software the same processor needs 90 to 145 ms for a 1080p picture with four
threads, and 44 to 66 ms for one with 720p. Four cores have 133 ms for each
picture at 30 per second. So software stays a fallback for small pictures.

**Why the earlier player restarted the TV.** The chip guards its memory. A table
says which of its processors may read or write each part. Ours may write the
buffer for compressed pictures, but it may not read it. The earlier player used
the ordinary mapping of the driver, which goes through the cache. A cached write
first reads the rest of its line. The guard stops that read, and the whole system
with it. The sound path had already moved to an uncached mapping that only
writes, and it works on the TV. The old mapping was not tried again. The cause
is a conclusion from the table, the driver and the trials above.

**Rules for a player**, from the behavior of the chip:

1. Map the buffer uncached and only for writing. Never read it, and never ask
   for the right to execute.
2. The two counters of the time table only go up. They do not start again at the
   end of the table. The earlier player reset one, so it would have failed after
   6,300 pictures, 210 seconds at 30 per second.
3. For H.264 the times lie in the order of display and the byte ranges in the order
   of decoding. HEVC has both in the order of decoding.
4. Start the clock at least 30 ms before the time of the first picture.
5. Tell the chip the rate of the movie. Otherwise it assumes one.
6. Stop, wait until the decoder has stopped, give the buffer back, then close.

The processor runs at the same 800 MHz as with the original software, which never
raised it. Its video was smooth because this decoder did the work.

### The first real Casts

Release `a2f1d5030b80` went onto the TV at 17:09 UTC on December 27. It hands the
movies of the Chromecast input to the chip's decoder. `e01f2d497adc` followed at 17:25.
It starts sound and picture only when the movie is visible. A PC cast silent H.264
clips of 12 to 15 seconds through Google's own receiver page:

| Clip | Shown | Left out | Black before the movie, on `e01f2d497adc` |
| --- | --- | --- | --- |
| 480p at 30 | 450 of 450, twice | 0 | 819 ms |
| 720p at 30 | 450 of 450, twice | 0 | 805 ms |
| 1080p at 24, line at 48 Hz | 360 of 360, twice | 0 | 813 ms |
| 1080p at 30 | 450 of 450 | 0 | |
| 1080p at 60 | 900 of 900, twice | 0 | 535 ms |
| 1080p at 60 after a pause and a jump | 840 of 840 | 0 | |

Before, with the decoder in software, 1080p60 ran at 0.86 to 0.89 of its speed.

**Pages over the movie:** at 17:32 UTC the same page and the same 1080p30 movie as in the
morning were compared on the panel's own layer:

| Over the movie | Morning, per second | Now | Processor, four cores, now |
| --- | --- | --- | --- |
| Small moving box | 5.52 | 29.97 | 17 % |
| Progress bar | 3.87 | 29.97 | 31 % |
| Controls that fade | 3.55 | 29.97 | 17 % |

Each of the 150 intervals was 33.4 ms long. The movie alone takes 10 %. In the morning
the processor was at 82 to 91 %. 30 per second is the receiver's own setting, and 60
is being built.

**On the panel itself:** a phone on a table filmed the TV at 60 pictures per second while
a clip with an evenly moving bar was cast. The distance of the bar from an even
movement, in time:

| Shown | Typical | Worst |
| --- | --- | --- |
| Chromecast, 1080p60, first run | 0.5 ms | 1.7 ms |
| Chromecast, 1080p60, second run | 1.1 ms | 5.5 ms |
| Chromecast, 1080p60, Game Low Latency on | 0.5 ms | 1.1 ms |
| Chromecast, 1080p60, Film Mode off | 3.0 ms | 14.5 ms |
| Control: the same clip played by the PC on HDMI-5 | 2.0 ms | 18.0 ms |

At 30 and 24 pictures per second no step was longer than one picture of the movie, so
none was shown twice or left out. Do not measure with squares that change between
black and white. A camera sees the bright ones early and the dark ones late, and even
the control then looks uneven.

Still open: a change of size inside a movie is black for about as long as a start.
HEVC, VP9 and HDR are not offered to phones yet. Not tried on the TV: a long movie and
a Cast from a phone. No sound was played.

## Order of work

This was the original plan. See the [summary](#summary) and the
individual comparisons above for the results and remaining checks.

1. Step timers and the guest case with large page changes.
2. Premultiplied blend.
3. Page worker with the late acknowledgement.
4. One TV run with the same clip. Compare with 151 of 300.
5. Check sender fallback before considering a level limit again.
6. Strips or rows, then the shared picture file.
7. Menu baseline on the TV, before any GPU menu.

Record what was accepted, rejected or disproved here, and move results to
[Cast playback](cast.md).
