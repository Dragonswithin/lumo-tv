# Web graphics on the M60-D1

**December 27, 2026 · Reference TV and separate ARM guests**

**Installed and checked at 15:29 UTC.** The M60-D1 kept viewer 3,
the two configured TV apps and the GPU Settings panel. The Web support
update changed Base, the Web controller and the version. The separate
menu update changed only Base and the version. The receiver and FFmpeg
notice stayed intact. The ordinary viewer has no Web media pipeline.

The [Web Engine plan](../web-engine-plan.md) defines the normal visit.
[Playback checks](playback-prerequisites.md) use a different, disposable
browser and controller. They cannot enable sound or media in the ordinary
viewer.

### Original CPU viewer

On December 27 the original CPU viewer took 6.71 s from launch to the
first observed Screen check frame. Right, OK, Left and OK took 7.32,
9.07, 8.92 and 9.83 s to the next observed frame. These are command to
status measurements including remote transport and polling. Across the
four exchanges the final canvas took 68 ms to draw and 189 ms to write
to the layer. Improving the final write alone cannot recover those
seconds. The [earlier on-set comparison](web.md#where-litefin-spent-time)
separates the original software renderer from direct headless output.
Litefin and Immich Lite took 11.14 and 9.36 s to the first reported
picture. Neither visit included a login or a household library.

The new guest comparison keeps the same receiver and starts with the
original viewer and both configured apps. A closed M60 network exercised
the support update, the one permitted engine layout change and each app
replacement. All ten binary files, the paired phone and original input
were checked again after reversal. Undo to viewer 0 was blocked with
the newer apps present. Reversing the apps first restored the original
engine and inventory. The interactive guest checks below use synthetic
libraries in place of private content.

## Silent checks on the reference TV

After the guest reversal, the owner allowed installation and silent
testing. HDMI-5 was the retained PC input. The TV speakers were off,
the PC HDMI sink muted and the optical soundbar muted independently.
The phone control remained paired through both restarts. The combined
status request returned `URI_NOT_FOUND`. Individual readbacks gave the
input, sound settings, foreground app, display counts and update state.

The first update left menus on the CPU. The controller verified the old
engine with the upgrade check, installed the new files and verified the
result. Litefin and Immich Lite were updated and checked separately.
Both retained their server presets and online access. Each package
requests its own saved session. Neither had a login on file.

| Command to first observed frame | Original viewer | Installed viewer 3 |
| --- | ---: | ---: |
| Screen check | 6,708 ms | 2,957 ms |
| Litefin | 11,137 ms | 5,562 ms |
| Immich Lite | 9,356 ms | 3,810 ms |

Screen check reported the graphics worker starting at the first frame
and ready before the next key. Right, OK, Left and OK took 261, 420,
449 and 603 ms to the next observed frame. The motion counts rose by
0, 4, 4 and 4. Back returned to the same Apps tile. The comparison
changes the whole viewer, including the CPU paint path, and includes
command and polling time. It cannot assign the improvement to Mali
alone or measure a physical refresh.

Litefin reported new frames after Right, Left, Down and Up in 263,
243, 243 and 247 ms. None of those moves used a motion flip. The first
attempt to reach the keyboard after that sequence did not open it.
Immich Lite reported a change after 2,602 ms on Right. The next key
interrupted the walk before a complete four-key comparison. A changed
counter alone cannot confirm where focus landed. Exit restored HDMI-5.

### Settings over HDMI-5

The phone sent Menu, Down twice, OK, Back, Exit and two more Menu and
Exit pairs. After each key the owner sampled `lumo-base graphics` after
a 1.1 s wait. The same sequence ran on the second build after its own
restart. A late interval spans at least 1.5 nominal menu refreshes.
The counters compare consecutive completions on the same path within
a burst. They exclude transitions between paths and the first exchange.

| Operation | CPU build exchanges | Late / intervals | GPU build exchanges, CPU + GPU | Late / intervals |
| --- | ---: | ---: | ---: | ---: |
| Open Settings three times | 23 | 13 / 20 | 4 + 19 | 1 / 16 |
| Move focus twice | 32 | 0 / 30 | 31 + 0 | 0 / 29 |
| Enter Picture and return | 17 | 11 / 15 | 18 + 0 | 12 / 16 |
| Close three times | 13 | 2 / 10 | 3 + 6 | 2 / 3 |

Both walks had zero exchange failures and zero measured 60 ms stalls.
The opening result favors retaining the panel texture. Closing still
has gaps and too few intervals to establish a gain. Picture and Back
remain the costly CPU paths. Keep the focus animation on the canvas.

After the menu update, Litefin opened in 5,528 ms. Six settled samples
showed nine frames. Down once, a pause, then OK opened the TV keyboard
in 533 ms from OK. Back dismissed the empty keyboard and kept the app
open. Exit restored HDMI-5 and all browser workers closed. The normal
Hub service, menu graphics supervisor and Cast supervisor remained.
All ten executable files, the running receiver library, the engine
and both enabled app packages verified again. No household login,
private browsing, playback or in-room assessment took place.

## Which work moves to the GPU

* WPE WebKit 2.54.6 still lays out and paints page content with the CPU.
  Its headless renderer sends changed rectangles. The TV retains a full
  page made of shared bands. An unchanged band costs no new pixel buffer.
  Ordinary keys can update a focus indicator directly.
* For a supported remote scroll or scene transition, a script in a
  separate top-frame world reports one clipped rectangle and displacement.
  Each trusted key carries a one-use number. A scroll must follow within
  400 ms. A new photo or Details page can take up to five seconds to
  arrive, including up to 1.5 seconds for its first qualifying paint.
  The damage must cover at least a third of the affected area.
  Litefin rows, Immich Lite's grid, opening details or
  a photo, and changes in Screen check have specific observers. A
  diagonal move, a jump larger than the viewport or a changing viewport
  stays on the direct path.
* The separate [Mali compositor](../../web/gpu/compositor.c) keeps a
  page texture and a rectangle from the next WebKit paint. It draws a
  clipped scroll or fade over 150 ms, including upload time. Elapsed time
  determines progress. A newer key, an intervening page or an overlay
  can supersede the animation. Follow-up artwork can finish the same
  full-page fade without restarting its timer. Only the picture actually
  presented receives an acknowledgement. Page scripts never obtain the
  GPU device. A full-screen transition already has the complete next
  page in its second texture. Swapping the texture roles on completion
  saves an 8,294,400-byte upload even when a key cancelled the fade.
  A partial transition updates just its rectangle.
* A full-screen video picture travels as planar, 8-bit I420. Three
  textures carry luma and chroma. When both dimensions need at least
  2× magnification, the shader converts at source resolution and scales
  the result with a single bilinear texture sample. This needs at most
  960 × 540 × 4 extra bytes. A repeat can reuse that result. Larger
  sources and an incomplete intermediate framebuffer use one pass
  directly into the display slot. The renderer centers any bars and uses
  the luma weights of [BT.601](https://www.itu.int/rec/R-REC-BT.601/en)
  or [BT.709](https://www.itu.int/rec/R-REC-BT.709/en) and an explicit
  [full or limited range](https://gstreamer.freedesktop.org/documentation/video/video-color.html).
  This path accepts square-pixel SDR frames through 1920 × 1080.
  Decoding the compressed stream is a separate operation.
* The TV can add its own translucent volume and notice artwork to the
  current video. A changed control on a paused movie redraws the retained
  YUV textures. Menus, the keyboard and pairing preempt the GPU surface.
  The old page remains available on stop. A return to an identical page
  shares the same bands without another full upload.

## Display ownership

The [memory contract](../../line/src/graphics.rs) checks the five saved
Mali reservation parameters at startup. The existing menu has two frames
at the start of the framebuffer reservation. Cast uses three at 32 MiB.
Web has three at 64 MiB and stays below the software receiver's
96 MiB boundary. Each picture uses 1920 × 1080 × 4 bytes, pitch 7680.
Layer 2 belongs to the TV. The renderer receives no display-control
handle, page, URL, text entry, credentials or network access.

The controller checks the private build receipt and both local socket
peers. A supervisor holds the installed tree and exclusive renderer lock
until its child exits. A new producer can wait briefly for that lock off
the TV loop. Only the isolated child loads the private ARM driver. See
[the build instructions](../../web/gpu/BUILD.md). Never publish that
driver, the owner's system archive or a private test payload.

Before the first visible exchange, the presenter checks four points on
each of four rotating color patterns in the worker's own completed
buffers. This covers all three slots and reuse of the first one. It then
closes its read descriptor. No frame is copied back into the browser.
DirectFB completion and the command reply use separate sockets. The
worker waits for the TV to grant permission to write the next slot.
If a second skipped picture would wrap onto the visible slot, the TV
first restores its retained frame.

The Cast comparison found that a late reader could see the fourth
calibration pattern in place of the first. Waiting in the callback alone
can leave the driver free to queue work. The presenter now sends `Q`
on the drawing socket after each successful inspection, as described in
[the window protocol](../../web/gpu/BUILD.md). A deliberate 730 ms delay
after the first callback returned all 16 correct samples in both Web
runs. Only the independent late Cast reader reproduced the race. The
revised window passed there too. In the optimized Web guest, three
Screen check transitions made nine visible exchanges. Back and reopen
restored the original image. Exit mid-transition left no Web worker.

During continuous video, A can be on screen and B finished while C is
free. The TV can allow a single draw into C while it waits to exchange
A for B. This requires three consecutive slots, three distinct samples
in the same segment, no overlays and an on-time completion. Neither
slot A nor B can be reused until the TV processes the next offer.
Permission for C gives no credit for a displayed frame. Only a successful
exchange counts. On failure the visit cancels the new job, disconnects
the worker and returns to the retained TV image. A skipped slot, a pause,
a control change or a new segment takes the ordinary path.

Each visit has at most one in-flight job. A 350 ms late transition
resolves to the page. Skip a late superseded movie picture when a
visible sample of the same clip can survive another draw. At the
rotation boundary, accept the next completed sample of that clip so
faster decoding cannot starve the display. A current paused picture
can still complete. The two-second
job limit retires a stalled renderer for that visit. The worker monitors
both idle sockets and reaps even a renderer that dies between keys.
An app cannot change the layer or delay the main loop while it waits.

## Prior TV measurements

The earlier [readback comparison](web.md#real-tv-rendering-and-media-checks)
cost over 100 ms for a single 1080p read. The new offscreen experiment
used the owner's ARM driver, OpenGL ES 2.0 and a 1920 × 1080 pbuffer.
It never exchanged a live display layer. A separate diagnostic build
checked 132 sample points across 11 draws, including both matrix choices
and both ranges. The largest channel error was 1 out of 255. Alpha
matched exactly. Five malformed or incomplete inputs were rejected.

[The measurement client](../../web/gpu/measure.c) timed each command
through its completion reply. The draw includes a finish barrier. Video
also includes the socket transfer, plane upload, scaling and color
conversion. The first allocation at each video size is excluded. All
four Mali pixel processors were active. Inputs were generated.

| Operation | Samples | Median ms | P95 ms | Maximum ms |
| --- | ---: | ---: | ---: | ---: |
| Initial full page upload | 1 | 78.26 | — | — |
| First draw | 1 | 19.91 | — | — |
| 1696 × 448 shelf upload | 6 | 22.22 | 24.45 | 24.45 |
| Shelf scroll step | 24 | 17.11 | 17.78 | 21.05 |
| Shelf fade step | 24 | 16.13 | 16.43 | 16.48 |
| Commit shelf to page texture | 6 | 13.80 | 13.82 | 13.82 |
| 640 × 360 video to 1080p | 24 | 11.84 | 12.00 | 12.09 |
| 1280 × 720 video to 1080p | 24 | 18.43 | 18.54 | 18.62 |
| 1920 × 1080 video to 1080p | 24 | 28.55 | 29.32 | 30.57 |

These measurements exclude compressed decode, presentation, audio,
WebKit layout and remote delivery. At 24 fps a frame lasts 41.7 ms.
The median 1080p step alone uses about 69% of that interval. These
numbers cannot establish sustained playback, HDR, 4K or panel latency.
The new overlay and window changes have only guest evidence.

## Isolated M60 display tests

The control was the last verified receiver release with updated Web
sources selected separately. Tests used disposable copies of the same
reference card, the standard headless M60 engines, no network and only
generated content. Commands used the base's local remote key interface.
A guest clock divisor of four gives the host four seconds per virtual
second. This changes scheduling. It cannot estimate hardware speed.

* The pbuffer matched the prior color results. The extended test covers
  both scaling paths and overlapping transparent TV controls, including
  removal on a paused film. All 264 points on 22 frames matched within
  one channel step. An [additional test](../../web/gpu/tests/player_overlay.py)
  covered the player's own strips, trusted TV controls on top and
  redraws without another decoded picture. All 96 points in eight
  frames matched exactly. Nine malformed streams were rejected.
* On this window driver a finish barrier before swap produced no first
  completion within 5 s or 35 s. Flushing, swapping and waiting for the
  real flip callback produced slots 2, 0, 1, 2 with the expected pixels.
  The blocking point remains a guest observation.
* Screen check opened from Hub. Right, OK, Left and OK returned to the
  exact starting image. At normal guest speed each full fade produced
  one GPU exchange before the direct path completed the page. At a
  divisor of four the development build finished all three transitions
  in nine GPU exchanges with no cancellations. A later optimized support
  build completed three transitions in twelve exchanges with no
  cancellations. Back, immediate reopen, rapid remote presses and Exit
  during a transition left no workers or rejected GPU operations.
* In the publisher's Litefin 2.12.0 with a generated library, eleven
  Right presses, opening Details, Back and eleven Left presses returned
  to the original shelf. A run at divisor one recorded five scroll
  exchanges forward, four fade exchanges and six in reverse. One
  animation was superseded. Immich Lite 0.3.2 opened a generated image,
  moved to the next photo and returned to the matching grid selection.
  The two fades used three and four exchanges with no cancellations.
  Earlier grid-edge navigation scrolled in both directions. Neither
  test used an account, private library or live server.
* Back and OK arriving before the previous navigation finished were
  delivered in order. Input queued before an on-screen keyboard reply
  could not move a password to a second field. Separate checks covered
  cancelling and reopening a field. The viewer bounds the pending keys
  and drops detached scroll targets after 400 ms.
* A local WPE fixture with Litefin-style rows scrolled right, down,
  left and up. It returned to the original pixels in eight GPU exchanges
  at divisor one and twelve at divisor two. These were synthetic rows.
  Stopping the guest graphics supervisor between keys changed the state
  to unavailable. Right still produced the correct next page. Back and
  Exit closed the visit.
* The [H.264 fixture](../../web/gpu/tests/README.md) decoded a silent
  320 × 180 clip in an isolated ARM process. All twelve decoded pictures
  appeared in sequence when stepped through the Hub display path. The
  guest verified the full 1,036,872-byte record stream before accepting
  it. Raising volume while paused changed only the volume indicator's
  rectangle. It disappeared to the identical movie pixels. Left
  restored all four page quadrants. In timed playback at divisor two,
  three of twelve source pictures reached the layer including the last.
  This test substitutes a fixed frame producer for the web viewer.

### What changed when browsing

In two separate runs of the same Litefin library, the viewer had 162
identical ordinary files. The graphics build added four files and changed
the receipt. After Down, eleven Right and eleven Left presses each got
at least 740 ms to settle. The observer sampled a shelf crop without the
clock, from the host key request to the first and last visible changes.
Both builds answered 22 of 22 moves and had identical crop hashes at the
far end and on return.

| Build | First change median / p95 ms | Last change median / p95 ms | Visible changes | Highest sampled PSS KiB |
| --- | ---: | ---: | ---: | ---: |
| Direct | 120.8 / 303.7 | 120.8 / 415.8 | 23 | 157,464 |
| GPU | 118.0 / 270.5 | 118.0 / 425.1 | 31 | 195,480 |

Twenty presses only moved focus. Two crossed a shelf edge and each
produced five GPU exchanges, with no cancellations or rejections. The
GPU showed intermediate motion. The small median difference gives no
clear evidence of faster responses. The key exchange itself took a
median of about 61 ms. Summing proportional memory across the active
Web, Hub and base processes at three stops gave about 37 MiB more in
the largest GPU sample. Peaks between samples remain unknown.
The timing includes guest scheduling and host observation.

### Covering each shelf pixel once

The next guest comparison changed only the opaque shelf draw in the
[renderer](../../web/gpu/compositor.c). The previous draw shaded a whole
old page, moved a strip of it, then drew the incoming region. The new
draw clips the background outside the shelf and fills the shelf with
two adjoining strips. For a 1696 × 448 shelf displaced by 384 pixels,
fragment coverage fell from 3,421,184 to 2,073,600 pixels per step.
The fade and translucent player controls keep their blend operations.

The [host comparison](../../web/gpu/tests/scroll_clip.sh) matched every
byte of 224 full frames, including both texture channel orders. The
private M60 comparison used the same CPU menu, GPU Web build, original
Litefin client and generated library on both sides. After the initial
picture, the virtual phone sent Down, eight Rights, OK, Back, five
Lefts, Up and Exit. All 18 settled RGB capture fingerprints through
Up matched. Both returned to the original input and closed their
workers with zero GPU rejections. Motion exchanges were 21 and 22,
GPU passes 25 and 26, rectangle groups 71 and 104. The reduced area
cost extra draw calls. This establishes visual agreement and bounds
the work per step. It gives no speed measurement on the set. Revert
the draw alone to repeat the control.

The first version still drew the old background under a partial shelf
on the final step. The endpoint now follows the same clipping rule.
At 1696 × 448 this avoids another 759,808 covered pixels on that step.
At either limit of a full-width or full-height shift one strip can
be empty, including after rounding a small displacement. Skip the empty
draw. Full-page endpoints still use one draw. The test checks a positive
area for each clipped draw and one screen of total coverage, including
partial endpoints, against the original pixels.

On M60 engine `721563b79e095835` the Litefin comparison used Down,
seven Rights, OK, Back and seven Lefts. All 18 settled 1920 × 1080
RGB captures matched in three guests. The first used the prior
poster code and renderer, the second batched the posters, the third
also clipped the endpoint. Their pass counts were 23, 22 and 22, with
zero rejections. The median queue-to-display times for the 15 moves
were 106, 124 and 119 ms. The readback includes scheduling on a busy
host. The optimization reduces redundant shading. It does not reduce
the final output size or demonstrate a faster trip through WebKit.

### Counting a completed scroll

In the Litefin walk above, one short poster update could arrive after
the last successful shelf exchange and before the renderer reported
that its texture was committed. The display worker still gives the
newer picture priority. Its counter now distinguishes a cancelled
intermediate step from work retired after the destination reached
the screen. Tests cover both orders, including a queued completion.
This correction changes the diagnostic count only. The frozen Web
comparison kits predate it. Compare the actual settled picture and
motion exchanges before interpreting a cancellation in those builds.

### Batching poster work

The [poster cache](../../web/tv/covers.js) takes one snapshot of each
eligible poster's size and fit before inserting canvases for that batch.
The [host test](../../web/tv/tests/test_covers.js) counted one animation
callback for a burst of 18 images, down from 18. The earlier sequence
interleaved writes and subsequent layout reads 17 times. The batch had
none and drew the same 18 rectangles. This counts JavaScript operations,
not the browser's internal layout passes. The 32-poster and 12 MiB
bounds still apply. Rebuilding all seven TV layout variants of Litefin
and the Immich Lite timeline changed only the script inside the entry
page and that page's package metadata.

### Removing unchanged margins from ordinary uploads

The next guest change kept the clipped shelf renderer and varied only
[Base's upload selection](../../base/src/graphics/renderer.rs). For
an ordinary rectangle of at least 1 MiB, Base compares the target to
the last page actually staged in the renderer. It drops identical
rectangles and trims unchanged rows and columns at the edges. It
always sends small focus updates directly. Animation textures and
the first page need their complete source pixels.

The same Litefin walk ran in the order below. Both private variants
counted bytes after the renderer acknowledged each upload. The
ordinary upload time includes transfer and the reply. It excludes
the search for unchanged margins and cannot measure key latency.

| Base | Ordinary uploads | Ordinary bytes | Ordinary transfer ms | Scroll and fade bytes |
| --- | ---: | ---: | ---: | ---: |
| Original | 30 | 84,684,288 | 220.3 | 15,428,800 |
| Trim | 22 | 35,810,576 | 152.4 | 15,428,800 |
| Trim | 24 | 35,845,776 | 138.6 | 15,428,800 |
| Original | 28 | 92,929,344 | 273.7 | 15,428,800 |

Across the two visits per build, ordinary bytes fell 59.7% and
combined bytes fell 50.8%. The number of page paints varied. The
18 settled full-screen fingerprints matched in every visit. Each
run returned to the previous input and shut down its Web workers
without a graphics rejection. The original Base restores the control.
Both this change and shelf clipping follow the staged system kits.

### Sending fewer pixels from WebKit to Base

This is the earlier of the two page transfers. WebKit can report
a large rectangle even when only a few rows changed. We tried two
ways to avoid sending those unchanged pixels to Base.

* Send up to 16 disjoint WebKit rectangles in one new message.
  This saved little on Litefin and would require support in every
  step between the viewer and Base.
* Compare large repaints with the last successfully sent page. Remove
  unchanged margins and send a single rectangle using the existing
  protocol. A byte-identical large paint still sends one endpoint
  pixel so a pending motion can complete. Small regions under 1 MiB
  take the regular path.

These private guests used the same Base reader for both message
formats. Each line counts the actual updates that occurred during one
walk. The original column is the payload for those same updates before
trimming. The byte columns exclude headers, animation commands and
the separate Base-to-renderer transfer.

| App | Viewer | Paints | Original bytes | Sent bytes | Saved | Viewer PSS KiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Immich Lite | Original | 49 | 258,192,416 | 258,192,416 | 0% | 25,370 |
| Immich Lite | Disjoint | 48 | 262,632,000 | 214,653,640 | 18.3% | 25,350 |
| Immich Lite | Trim | 51 | 258,232,212 | 203,479,716 | 21.2% | 33,442 |
| Litefin | Original | 31 | 100,113,088 | 100,113,088 | 0% | 25,880 |
| Litefin | Disjoint | 31 | 100,113,088 | 96,878,272 | 3.2% | 25,679 |
| Litefin | Trim | 30 | 91,818,688 | 44,775,716 | 51.2% | 34,004 |

The independent M60 guests used `b4d9a871fe406118` at divisor one.
The original, disjoint and trim runs were in that order for Immich
Lite and in original, trim, disjoint order for Litefin. The
[photo walk](../../web/gpu/tests/immich/) waited 8.5 seconds on
each open photo to let the controls disappear. Earlier fixed captures
had sometimes caught the controls even on the original viewer.
All 16 photo and 18 [library](../../web/gpu/tests/litefin/)
checkpoints matched their original RGB pixels in both variants.
All visits exited cleanly with zero GPU rejections. Scheduling and
paint counts varied. The byte counts do not predict remote latency.

The [viewer](../../web/runtime/region.h) uses the trim approach.
It requests one optional 8,294,400-byte page only for motion-enabled
visits and retains no WebKit buffer. PSS is the larger of two
measurements of the viewer process alone after loading and before
Exit. The other processes and GPU memory are excluded. With no copy,
send the normal damage rectangle. A first, skipped, uncertain or
post-video paint forces a complete page before trusting another
delta. Restoring the original viewer removes this comparison. The
two sets of savings apply to different transfers and cannot be added.

For a separate latency check we timestamped the Base key queue,
the viewer, the receipt of a changed region and the Base exchange
inside the same guest. Screen Check received Right, Right, Left, Left
five times and then OK four times. All 24 keys and all 25 viewer
updates were accounted for in each build. Both launch captures and
all 24 settled screens matched exactly between builds. Within a
single run the same selection could differ by up to six channel
levels at three antialiased button edges, including in the original.

| Median during the 20 focus moves, ms | Original | Trim |
| --- | ---: | ---: |
| Base queue to viewer | 1.8 | 1.9 |
| Viewer receipt to dispatch | 8.1 | 9.6 |
| Dispatch completion to WebKit damage | 55.1 | 59.1 |
| Start of write to complete receipt | 20.5 | 24.8 |
| Applying the update to completing the display call | 23.0 | 24.9 |
| Entire queue to completed display call | 115.8 | 124.9 |

The host was busy during both runs. The original ran first. The
measurements exclude the phone, network and panel scanout. On this
simple page the largest interval came before the WebKit buffer
arrived. Saving upload bytes alone did not improve key latency here.

We then removed both experimental readers and rebuilt the ARM viewer
with the single-rectangle change. The original Base from the staged
Web update consumed the existing messages. All 18 Litefin and 16
Immich Lite screens again matched the original RGB pixels at 1920 ×
1080. The guest counted 27 and 60 GPU passes respectively, zero
rejections and no remaining Web workers after Exit. The
[host test](../../web/runtime/test_region.c) reconstructs sent pages
and exercises a missing reference, interrupted writes, skipped paints
and the first update after video. These checks do not change the
staged update or establish a speedup on the TV.

### Does repainting overlapping regions explain the wait?

Each reused drawing buffer may have several dirty rectangles. In a
private build of WPE WebKit 2.54.6, we skipped an earlier rectangle
only when one later rectangle fully covered it. This applied to
non-composited CPU drawing at scale one, looking at the first 64
rectangles. It left the reported damage and both Lumo transfers
unchanged. The control matched the [platform receipt](../../web/gpu/tests/wpe-build/platform.sha256).

On December 27, eight disconnected M60 guests used engine
`721563b79e095835` at divisor one. The table gives medians in
milliseconds for the 20 Screen Check focus moves and 15 directional
Litefin keys in each visit. “Paint” runs from dispatch completion to
the next WebKit damage report. “Display” runs from the Base key queue
to the completed display call. These intervals overlap. The last
column reports the slowest directional key for Litefin.

| Order | Screen paint | Screen display | Litefin paint | Litefin display | Litefin maximum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Original | 50.9 | 104.9 | 66.1 | 98.4 | 416.2 |
| Skip covered | 40.2 | 101.9 | 58.0 | 86.9 | 438.1 |
| Skip covered | 43.4 | 102.3 | 55.0 | 104.4 | 393.4 |
| Original | 42.9 | 97.1 | 56.0 | 92.9 | 433.0 |

All 25 settled Screen Check frames and 18 Litefin frames matched
their respective 1080p RGB references in every visit. There were no
GPU rejections. Host CPU contention affected 23–32% of elapsed time
as measured by the system pressure counters. Reversing the order
reversed the apparent benefit on both apps. Keep the ordinary
platform. This test cannot establish a speedup, pixel equivalence for
every other page or key-to-panel latency on the set.

### Waiting for the new photo

Settled pictures hid a visible problem. A pixel inside the previous
photo dropped from RGB (49, 141, 144) to (14, 42, 43) during loading.
Later the GPU faded back to the same image. The replacement then
appeared in one step. Keeping the old photo at full brightness fixed
the dimming. The fade still ran on the old image. Waiting for the
image load event missed all four transitions in another control.

In two new M60 guests on `721563b79e095835`, the same synthetic
[Immich Lite walk](../../web/gpu/tests/immich/) sampled a fixed point
through two opens and two adjacent-photo moves. Both runs held the
loading opacity steady. In the control, WebKit reported a large
repaint 442 to 741 ms before painting the replacement. All four
changes jumped directly to the final color at the sampled point.

The [viewer](../../web/runtime/region.h) now checks the trimmed pixel
bounds when deciding which paint starts a fade. An unchanged photo
produced a 1 × 1 update. A caption change occupied 1439 × 353. Both
were below the existing one-third threshold. The replacement images
occupied 1440 × 1080 or 1440 × 788. All four transitions had three
intermediate colors in the new run. Both visits had 50 GPU passes,
zero rejects and identical RGB at all 16 settled checkpoints.
Delivery still took up to three seconds in that run. The change
corrects which image animates without speeding up decoding.

The [test](../../web/runtime/test_region.c) repeats the empty paint,
caption and new image sequence. Scrolling still uses the original WPE
rectangle because identical pixels can be part of a displaced shelf.
If the reference page is unavailable, the ordinary damage report
still drives both the animation and the upload. Restoring the old
viewer restores the previous behavior without changing the protocol.

### Cost of detecting a scroll

In a second comparison the viewer kept the original damage rectangles
and the same CPU paint path. One variant armed the motion observer on
each eligible key. The other omitted that step. Four fresh M60 guests
ran the same Litefin walk in enabled, disabled, disabled, enabled order
on engine `b4d9a871fe406118`. Each walk included 15 directional keys,
OK and Back. All 18 settled 1080p pictures matched across all four runs.

| Median for the 15 moves, ms | Enabled | Disabled | Disabled | Enabled |
| --- | ---: | ---: | ---: | ---: |
| Dispatch completion to first WebKit damage | 76 | 95 | 82 | 83 |
| Base queue to completed display call | 117 | 136 | 129 | 124 |
| Total GPU passes for the visit, including four checks | 22 | 4 | 4 | 23 |

Arming took about 8 ms in each enabled run. The seventh move included
the shelf animation. From applying that update to completing the display
call took 185 and 168 ms with motion, 18 and 30 ms without it. That
interval includes the planned 150 ms animation. Disabling motion did
not consistently shorten the rest of the walk. Keep the observer and
measure painting and input handling separately on the set. Host load
varied and these times exclude panel scanout.

### Preparing the next key in advance

In a disposable viewer we prepared the motion observer's next reference
while the page was idle. Compare a fresh reference on every key with
that cached reference, using the same ARM viewer, app and display path.
On `721563b79e095835` the guest accounted for every key and matched
all 25 Screen Check and 18 Litefin settled RGB captures.

| Median for directional moves, ms | Screen Check | With cached reference | Litefin | With cached reference |
| --- | ---: | ---: | ---: | ---: |
| Viewer receipt to dispatch | 8.59 | 0.56 | 7.69 | 0.65 |
| Base queue to completed display call | 115.16 | 112.13 | 95.1 | 100.6 |

The cache was usable for 13 Litefin moves. It cut the work before
dispatch, but the measured whole response went in opposite directions
in the two apps. Keep the normal observer. Neither the extra page
state nor the diagnostic logs are in the release candidate.

### Player controls

In the offline Litefin viewer, a transparent WebKit background and
transparent video container exposed the publisher's title, gradients
and controls as premultiplied BGRA. Alpha samples in the unobstructed
middle of the video were zero. The [viewer](../../web/gpu/tests/gst/strips.h)
keeps the first 180 and last 360 rows at full resolution. This covers
the measured controls on the pinned client. It does not cover arbitrary
centered menus or subtitles. Repeated paints coalesce for 125 ms and an
unchanged pair of strips costs no new transmission. The viewer copies
an early paint before returning WPE's buffer and defers transmission
until the first movie record. Hide and exit cancel any pending redraw.

One `LWO1` record supplies two little-endian 16-bit heights, then the
top and bottom pixels in that order. Both heights zero clears the app
layer. The receiver requires an active movie, limits the sum to 540 rows
before allocation and rejects any color channel above alpha. The largest
update is 4,147,200 pixel bytes. A screen update shares the movie's
decoded sample. Repeating a paused image redraws only from retained
textures. The presenter distinguishes a redraw from a new sample even
after temporarily covering the movie. Stale controls cannot authorize
sound. An explicit clear precedes a return to an unchanged page.

The viewer also sends `LWO2` when a row's edges share one colour.
The same heights precede all eight-byte row descriptors and then
their literal spans. Each descriptor contains a little-endian 16-bit
left offset and width and a four-byte BGRA fill. Validate every row
before reading the literals. An empty span starts at zero. Reject
an empty update, a total as large as the raw body or any colour
channel above alpha. The renderer uses command 13 and expands in
place with a 4,320-byte descriptor table. Dense updates and clears
still use the original format. No prior screen contents are needed.

In one 320 × 180 Litefin rewind run, six updates carried 248,512 to
484,632 bytes each in place of 4,147,200. Median receive and validation
time fell from about 37 ms in the raw control to 4.71 ms. This excludes
WebKit paint, packing, expansion and texture upload. The observer saw
414 of 420 numbered frames. The ARM pbuffer compared 96 samples over
eight frames exactly and rejected all 12 malformed compressed streams.
The raw tests passed another 96 samples and nine malformed streams.

We also held the Litefin and renderer builds fixed across the
emulator's premultiplied alpha optimization. The median draw time
with the player bars visible fell from 83.48 to 18.54 ms between
`c4db4e13cf1679b2` and `499b4fa15a259f4b`. Without bars it changed
from 14.72 to 15.07 ms. The observer saw 379 of 416 and 411 of 420
numbered frames respectively, including the rewind. With compact
rows on the latter engine, draw medians were 18.06 ms with bars and
15.82 ms without. The first comparison measures a change to the host
model. The smaller row messages also reduce actual guest traffic.

In a paused Litefin test, all frames 0–29 appeared, then three redraws
kept number 29. The first Back hid the controls without losing the
picture. The second returned to Details and the third to the original
library row. Before tracking actual player exit, the viewer released
the video on the first Back and showed a white screen.

### Where the emulator spends time

The M60 GPU model runs one host pixel worker. On the first build the
general interpreter handled the three-sampler shader. To separate conversion and scaling from
decoding, fill all three planes with 128. Submit four fresh BT.709
frames and four repeats at each size. Measure the interval between
DirectFB completions, including the previous command reply, discarding
the first interval after a change. These are guest clock medians at
divisor one. Every run kept the same 1080p window.

| Source | Destination | Fresh ms | Repeat ms |
| --- | --- | ---: | ---: |
| 320 × 180 | 1920 × 1080 | 24 | 10 |
| 640 × 360 | 1920 × 1080 | 66 | 12 |
| 960 × 540 | 1920 × 1080 | 128 | 15 |
| 960 × 540 | 1918 × 1080 | 460 | 469 |
| 1280 × 720 | 1920 × 1080 | 453 | 441 |
| 1920 × 1080 | 1920 × 1080 | 434 | 425 |

The two 960-wide runs send the same 777,600 bytes per fresh picture
and none on repeat. Removing two columns from the destination changes
the shader from 518,400 conversions followed by a bilinear copy to
2,071,440 conversions each time. An independent guest reproduced the
step at 128/16 ms and 456/456 ms. Both observed 52 correctly rotated
slots, 64 passes, 36 general draws and no rejected GPU operations.
This isolates the cost of executing the shader in this model. Use the
separate on-set measurements above for the earlier ARM driver.

As an end-to-end control, the [resolution fixture](../../web/gpu/tests/gst/resolution.sh)
changes input size while retaining 72 numbered frames, three seconds,
24 fps and the same quiet AAC cues. All four paths delivered 72 decoded
I420 pictures and 141 PCM blocks with 576,000 bytes. Both tracks ended
at 2,999,999 µs. The silent trial used one guest at a time at divisor
one, with no other simulator process present at the start of each run.

| Input | Decoded | GPU video exchanges | Distinct panel numbers | First to last visible ms |
| --- | ---: | ---: | ---: | ---: |
| 320 × 180 | 72 | 63 | 63 | 2972.5 |
| 640 × 360 | 72 | 31 | 31 | 2962.9 |
| 1280 × 720 | 72 | 4 | 4 | 3117.2 |
| 1920 × 1080 | 72 | 4 | 4 | 3152.1 |

All showed 0 first and 71 last, in order. Neither HD run showed a
flash. The presenter skipped three late draws in each HD run. Under
competing simulator load the four counts were 44, 39, 4 and 5. Guest
throughput varies with host scheduling and shader implementation. The
simple marker movie also costs less to decode than many real movies.
These numbers qualify neither the TV's GPU rate nor a streaming format.

### Same video with the updated GPU model

The emulator team added a faster evaluation of the same three-plane
matrix operation. Their comparison against the interpreter matched
52,992,000 color pixels over 36 draws and the same work budget. The
update retained display clocks and completion interrupts. In their
independent 52-slot control the warm fresh/repeat medians for the six
rows above became 18/12, 21/16, 33/23, 19/15, 26/17 and 29/19 ms.

We kept the WPE build, application, generated movies, window, divisor
and presenter fixed and changed the guest engine from
`3a458065afc1a7ba` to `c4db4e13cf1679b2`. Separate runs again emitted
72 I420 pictures and 141 PCM blocks. The 320-wide row uses a fresh
repeat after other guests stopped.

| Input | GPU video exchanges | Distinct panel numbers | First to last visible ms | Visible frames in each flash |
| --- | ---: | ---: | ---: | --- |
| 320 × 180 | 72 | 71 | 2934.6 | 3, 3, 3 |
| 640 × 360 | 72 | 72 | 2902.4 | 3, 3, 3 |
| 1280 × 720 | 72 | 71 | 2922.4 | 3, 3, 3 |
| 1920 × 1080 | 63 | 63 | 2943.4 | 2, 2, 2 |

Every run showed 0 first and 71 last, with no reversals, cancellations
or rejected GPU operations. A display exchange can miss a scanout. At
720p the panel observer missed number 66 despite 72 exchanges. At
1080p the model counted 63 general shader draws and all 63 appeared.
The other nine source pictures were already absent at draw submission.
This comparison isolates an emulator cost. It cannot establish hardware
decode, real-time 1080p streaming or acceptable latency on the set.

### Overlapping video and display work

A disposable instrumented base read the nine-bit sample numbers from
the same 1080p fixture. In one control run the median job took 50.05 ms.
Submission through the completed-buffer callback took 29.91 ms and the
layer exchange blocked for 16.57 ms. The separate release and completion
steps took another 1.79 and 0.68 ms at their medians. These measurements
overlap the arrival of the next picture. The nominal source period is
41.67 ms. With the previous schedule, a second arrival during one job
could replace the waiting picture before a new draw started.

| Schedule | GPU draws out of 72 | Distinct visible | Third-slot grants | Median from start of base read to exchange completion |
| --- | ---: | ---: | ---: | ---: |
| Wait for exchange | 59 | 59 | 0 | 86.08 ms |
| Allow independent next slot | 72 | 69 | 20 | 64.69 ms |
| Wait for exchange, repeat | 60 | 60 | 0 | 81.58 ms |
| Allow independent next slot, repeat | 71 | 70 | 22 | 68.67 ms |

The guest engine, display, movie and tracing were the same, with
different background host loads. Each run kept both endpoints in order
and reported zero GPU rejections. The two overlapping runs observed all
nine flash frames. They still missed some numbered pictures at scanout.
The timing starts downstream of WebKit and excludes initial decoding.
The timings come from temporary instrumentation absent from a release.

Read `graphics`, `motion_flips`, `video_flips`, `video_redraws` and
`cancelled` from Web status during a visit. The video count includes
redraws of a paused picture. The page frame number is the sequence of
the last confirmed picture. Neither is by itself a playback rate.

### Updating controls without drawing video again

The [platform comparison](web-platforms.md) motivated a second disposable
path. The [layer test](../../web/gpu/tests/gst/planes/) presented 1080p
RGB output from the same Mali converter on the lower layer of the
internal route. The two normal menu buffers carried controls on top.
One screen owner handled both layers, using three Web slots as before.

On emulator `499b4fa15a259f4b` at divisor one, packaged WebKit and
the generated 320 × 180 clip paused at number 43. Showing one card,
changing its colours and clearing it raised the upper exchange counter
from 49 to 52. The lower counter stayed at 43 and the GPU pass counter
at 90. The centre sample stayed visible, the opaque sample matched
exactly and the half-alpha patch matched within rounding. Playback
resumed, sought forward to 8 seconds and back to 3, then ended at 287.
The observer saw 337 pictures across all segments. Both virtual
outputs matched 14 flashes. The lower layer made 339 exchanges.
The GPU rejected no operations.

A repeat with [muted audio startup](playback-prerequisites.md#sound-left-in-the-speaker-path-after-a-rewind)
paused on 42. Three card changes advanced the upper counter from 51
to 54. The lower counter stayed at 41 and the pass count stayed at 86.
Both seeks completed with 337 lower exchanges, the last visible
picture was 287, and the 14 flashes matched on both audio routes.
The normal screen was restored. Exit left no Web worker.

The first controls were generated. In a separate run, Litefin's own
title and transport bars used the upper layer. Left on frame 123 produced
a jump from 124 to 0. The first new video packet took 1,207 ms. The
lower layer exchanged 412 times for 413 source packets. The panel
observer saw 411 distinct frames through 287. Both audio taps matched
all 17 flashes and no GPU operation was rejected. This is a functional
test, with no measured speed advantage over the combined path.

In a separate pause test, Back hid the controls. The upper exchange
count went from 74 to 75. The lower count held at 23, GPU passes at
54, and the centre of picture 24 stayed identical. Two more Back
presses returned to Details and the library. A second OK ends this
bounded audio experiment. It cannot yet resume a household movie.

Killing the renderer while paused originally uncovered a black loading
page. Base now closes an unpresentable movie for that visit, releases
audio and returns to Apps. The repeated loss test restored Apps with
Litefin selected, no remaining Web worker and no stale video. An
ordinary page can continue on the canvas after a renderer loss.
Only this guest maps its initial input to the internal route with
no receiver. Keep that mapping out of releases.

### A smaller movie surface with full-size controls

Two private [clocked layer builds](../../web/gpu/tests/gst/planes/)
keep the 1920 × 1080 menu, three reserved GPU slots and 1080p60 SDR
output fixed. The movie uses one dedicated EGL window. The second
build changes its size, pixel stride and matching layer description
to 1280 × 720. The display processor scales that layer. Browser
pages in this comparison stay on the CPU canvas. The guest requires
all four hidden window checks before reporting the renderer ready,
even when no page has been uploaded.

The M60 emulator was `7d0915080d30a8e3` at divisor one. Both runs
used the same generated three-second 1280 × 720, 24 fps clip and
24 ms lead. The counters exclude the initial four GPU passes.

| Movie window | GPU passes | Lower exchanges | Panel tags | GPU output bytes | Median speaker / optical offset, ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1920 × 1080 | 72 | 72 | 72 | 597,196,800 | −10.1 / −12.6 |
| 1280 × 720 | 72 | 72 | 72 | 265,420,800 | −6.2 / −13.6 |

Both upper layers exchanged three times. Each tap matched all three
flashes with no wrong channel or reader loss. The 720p layer latched
with a 5,120-byte stride. Neither run had a rejected GPU operation
or a 2D blit. Both returned the original layer and left no Web worker.
This removes 55.6% of GPU output writes in this case. It does not
measure decode, upload, display reads, total bandwidth, or a physical
frame rate. It also does not establish support for switching windows
during a visit, sharing the layer with Cast, UHD or HDR.

With Litefin's controls on the upper layer, Back ended the generated
title at picture 97. OK in the same visit resumed at 96 and reached
287. The panel observer saw 289 numbers for 290 exchanges. All
12 markers matched on each audio tap. This exercise used a generated
library without a user account.

A separate pause test exposed a timing fault. Video could resume,
deliver its first picture and wait for the clock before the audio
stream reported its return. The old reader discarded that picture
and waited until the two-second limit. The guest now records each
stream's play counter on pause. It can hold a newer video picture
while sound catches up. Both counters must advance before a grant.
Stale pictures and another pause during that wait have regression
tests. Three fresh 720p-window runs with pause, resume and a seek
in each direction reached picture 287 and released their workers.

With a 320 × 180 generated film paused at picture 51 in that window,
five card requests (1, 1, 2, clear, 2) caused four upper exchanges,
zero lower exchanges and zero GPU passes. The repeated card cost no
exchange. All 1920 × 1080 pixels matched the expected composition
within one level per channel. Clearing restored the original bytes.
On resume the first 44 lower exchanges left the upper layer alone.
Both audio taps matched all 12 channel markers. These cards exercise
the independent layers, leaving the TV's volume overlay as a
separate check.

The first volume test interrupted the lower layer around frame 39 and
the picture freshness check closed the visit after 350 ms. The clocked
guest now [composes native artwork](../../web/gpu/tests/gst/planes/notices.rs)
with the current controls on the upper layer. The TV can redraw
volume, mute and notices independently. It retains at most one previous
pair of app strips while a new pair waits for its corresponding frame.
It does not use a control redraw as proof of a fresh movie picture.

With Litefin paused near frame 48, volume up, volume down and dismissal
produced 21 upper exchanges, no lower exchange and no new GPU passes.
The right edge changed with the volume bar and the unobstructed middle
rows returned to their original pixels. Playback resumed and reached
287. All 12 markers matched at both taps. A separate pause during a cue
showed an extra onset at the raw speaker tap. Optical had none. See
the [speaker delay observations](playback-prerequisites.md) before
interpreting a raw tap as sound through the amplifier.

### Measuring the volume bar

In the later [partial update comparison](../../web/gpu/tests/gst/planes/README.md#volume-mute-and-notices),
each of the two hidden control pages remembers its own previous artwork.
Inspect the union of the old and new locations in 16-pixel spans.
First use and app artwork replacement still inspect the full layer.
Across 34 warm host actions that cut the number of pixels compared
from 70,502,400 to 2,720,640. The 10,705 writes and 6,577,344 bytes
written were identical. The change saves CPU comparisons.

On guest `721563b79e095835` the full and partial variants both held
the paused Litefin movie near picture 56. The volume sequence changed
the controls 19 and 21 times respectively. Neither ran another GPU
pass or exchanged the movie layer while paused. Both finished at
picture 287, with 288 visible pictures and all 12 cues at each tap.
Changing and dismissing translucent test cards also passed. The two
visits had different numbers of redraws, so this gives no direct
timing comparison.

## Sharing the final picture buffer

The previous step reduced the GPU's output area. This comparison
holds that area fixed and removes a transfer between Base and the
renderer. The [four-slot experiment](../../web/media/pool/README.md)
uses a read-only mapping in the renderer and no new browser handles.
The decoder and GPU still perform their original work. A renderer
receipt and the last picture reference both have to release a slot.

The control and candidate used the same M60 guest model
`721563b79e095835`, a three-second 1280 × 720 H.264 test at 24 fps,
the 720p movie layer, 1080p controls and software decode. Both
produced 72 GPU passes, 265,420,800 GPU output bytes and no rejected
draws. Every one of the 72 full 1920 × 1080 captures matched. The
speaker and optical taps each matched all three channel cues.

| Last handoff | I420 payload | Picture bytes on the renderer socket | Total time sending 72 pictures |
| --- | ---: | ---: | ---: |
| Socket | 99,532,800 B | 99,532,800 B | 127.2 ms |
| Shared | 99,532,800 B | 0 B | 8.4 ms |

The timed pair omits the extra panel capture. Sender totals include
the command, first descriptor exchange if needed and body writes.
They exclude the previous read, texture upload, final renderer receipt
and display wait. This measures work avoided on the guest sender.
It cannot predict the TV's frame rate. The command socket still
carries control information.

Three plays yielded three consecutive sets of 72 pictures, with
nine cues per tap. The [fragmented test](web-streaming.md#media-source-extensions)
finished with 288 of 288 pictures. In the [direct Litefin test](web-streaming.md#litefin-direct-play-and-resume)
Back left picture 96, OK resumed at 95 after one partial reply and the
last picture was 287. All 290 exchanges appeared on the virtual panel.
Each 12-second test matched all 12 cues on both outputs. All three
checks used shared pictures throughout. Exit closed all workers and
restored the original input.

### Was another upload ready before the display callback?

A temporary observer on M60 build `721563b79e095835` watched the
four-slot mapped path. It recorded when the command socket answered,
when the first eligible newer picture entered Base and when the
window offered a completed slot. It consumed no extra records and
left the grants unchanged. In the three-second 1280 × 720, 24 fps
test the reply came first 72 times. No newer picture was ready in
that interval. The panel showed all 72 numbers, both taps matched all
three flashes and no graphics work was rejected. The movie layer
used 265,420,800 GPU write bytes under 1080p controls.

There was no opportunity in this visit to overlap the next upload
with the previous display callback. This measurement covers one
scheduled Web stream on a guest. It cannot rule out overlap at other
frame rates, on the hardware or in the separate Cast player.

## Scheduling pictures from the sound worker

The [disposable Web playback build](../../web/media/README.md) uses
the unmodified WPE media sources, a private GStreamer plug-in, the
Mali window and the Base sound worker. The following figures use a
frozen M60 model and generated SDR media. Timing is the onset of the
sound minus the corresponding visible flash. A negative value means
that the observed sound arrived first. Both taps are virtual. Host
scheduling and panel observation can shift the readings.

### Clock selection

Sending measured speaker progress back to the browser alone left
both sinks on `GstSystemClock`. With more than 960 replies the
browser still never requested the new clock. All 288 pictures were
visible, but the 12 bursts on each output missed the 250 ms matching
window. Pairing by order put them about 309 ms late at the speaker
and 299 ms late at optical. The audio endpoint also saw unread
replies at shutdown.

The nested audio bin needs a
[clock availability message](https://gstreamer.freedesktop.org/documentation/gstreamer/gstbin.html).
The sink now announces its clock after the parent READY to PAUSED
transition. It retires the feedback side and bounds the final drain.
An instrumented control announcing just before the parent transition
confirmed that both sinks selected the audio clock. The current order
showed 288 of 288 pictures and all 12 matching bursts on each tap.
Median offsets were −22.0 and −30.3 ms at the speaker and optical.
Switching back to the tracks-only build removes the clock feedback.

### First picture after a seek

The second seek exposed a race. The first visible picture preceded
the silent primer by 74 ms. The worker needed another 276 ms to open
the new route, already consuming the full 350 ms display allowance.
Changing the video lead from 0 to 24 ms did not fix it. The guest now
keeps only the latest pending movie frame while receiving controls
and PCM. At 32 ms of measured progress it releases that picture.
Opening sound still requires a fresh exchange in this playback epoch.
The same startup and display deadlines apply. Omit `--sync-start`
to repeat the early presentation.

| Virtual phone exercise | Distinct panel tags / offered | Matching bursts per tap | Median speaker / optical ms | GPU passes / rejects |
| --- | ---: | ---: | ---: | ---: |
| Generated controls, 0 ms lead, pause and resume then forward and backward | 290 / 290 | 13 | −14.0 / −23.2 | 584 / 0 |
| Litefin 2.12.0, 24 ms lead, its own controls and Left seek | 421 / 423 | 18 | +12.1 / −4.0 | 861 / 0 |

The first run held picture 51, rewound from 137 to 119 and ended
at 287. The four starts took 180, 178, 171 and 171 ms from the
first exchange to readiness. Litefin returned from 134 to 0 and
reached 287. Both counts include replayed portions. These exercises
use different players and key sequences. They cannot select a common
latency adjustment. No network, household media, hardware decoder
or physical sound route participated.

### Changing just the decoded dimensions

The [resolution pattern](../../web/gpu/tests/gst/resolution.sh) holds
the 24 fps sequence, stereo track, fullscreen destination and 24 ms
presentation lead fixed. Every three-second run delivered 144,000
sample pairs, 72 video pictures and 72 display exchanges. Each tap
matched all three flashes. The guest GPU reported no rejection. A
number counted at the panel has passed a separate sampling step.

| Decoded size | Observed panel numbers | GPU passes including qualification | Median speaker / optical ms |
| --- | ---: | ---: | ---: |
| 320 × 180 | 72 | 148 | +14.6 / +13.2 |
| 640 × 360 | 72 | 148 | +9.2 / +8.0 |
| 1280 × 720 | 72 | 76 | −9.0 / −15.0 |
| 1920 × 1080 | 69 | 76 | −49.3 / −55.7 |

The first 1080p run shared a busy host. Three repeats on the same
model with fewer competing jobs showed 72 of 72 each. Their median speaker
offsets were −22.5, −27.2 and −17.9 ms. Optical offsets were
−35.3, −27.9 and −23.2 ms. These are short low-complexity cards.
The count change alone cannot distinguish panel sampling from a
missed refresh. It says little about sustained decoding on silicon.
Discard the private card and restore the original reference after
each run.

### Playing again after a natural end

The first three-second clip finished normally. A second OK sent
WebKit through a new pair of sockets and Base rejected the first
new segment, returning to Apps. A flushing replay can instead keep
the original sockets with new segment numbers. The
[host regression](../../web/media/sink/test_clock.py) covers both
forms with the same URI and also opens a second URI.

Base now requires both previous end records, fresh track or segment
identities, a matching pair and another remote OK. It retires the
old sound output before starting the next one. Stop and loss of
the route still revoke the visit. The fixed ARM guest played the
320 × 180 card three times in one visit. WebKit offered 218 pictures
including two superseded prerolls. There were 216 exchanges, all
216 panel numbers, nine matching cues at each tap and zero graphics
rejections. Median offsets were +6.9 ms and −5.8 ms. Exit closed
all Web workers. Replacing the private Base with the earlier one
restores the single-play behavior.

A separate worker test held a sound timer reply for 380 ms while
video continued to advance. The old worker wrote a third packet
using that stale position. Both startup modes now reject replies
at least 350 ms old at the first opportunity, close sound and stop
at two packets. The worker cannot interrupt a call still inside
the driver. These checks use a simulated target.

### One continuous four-minute timeline

The [long card](../../web/media/drift.sh) repeats the same 12 seconds
of numbered 320 × 180 pictures twenty times. It keeps one continuous
H.264 track, encodes AAC once, and checks all picture hashes, packet
durations and decoded audio cues. No seek or clock reset occurs at a
number wrap. The guest used the same 24 ms lead as the resolution
control, plus the replay and late timer checks. The Web Engine
receipts were identical to the short cue build.

The sink and renderer counted all 5,760 pictures and 11,520,000
stereo pairs reached the reader. The panel observer caught 5,759
numbers, including all 19 wraps. Both taps matched 240 of 240 cues
on the expected channels with no lost samples. The GPU recorded
11,524 passes and no rejections. Exit closed all Web workers.

| Tap | Median offset ms | p95 absolute ms | First / last 30 median ms | Fitted change ms per minute |
| --- | ---: | ---: | ---: | ---: |
| Speaker before amplifier | −3.85 | 19.3 | +1.45 / −1.90 | −0.59 |
| Optical | +4.50 | 15.2 | +2.45 / +6.50 | +1.54 |

These are fits to 240 host observations on one run, including
scheduling noise. They do not establish physical lip sync or the
speed of a high-bitrate movie. Replace only the fixture with the
12-second card to repeat the short control.

### Interrupting Web playback

In the headless M60 guest, opening Settings at picture 34 left two
pictures before the next chirp on the 24 fps card. Waiting for the
menu redraw before withdrawing the sound grant let that chirp reach
both taps. The first amplifier mute came 189 and 216 ms after the
test controller requested the key. Withdrawing immediately reduced
the interval to 57 and 87 ms but still allowed part of the cue.

The private Base now also wakes the sound worker when a menu covers
an active Web player. That notification carries no grant. Three
repeats muted the virtual amplifier after 27, 30 and 25 ms. Neither
tap observed the second cue. These times include console dispatch
and host scheduling. The speaker tap samples before amplifier gain.
Opening Settings during this experiment closes the movie. Back
returns to Apps. There is no automatic resume.

Separate checks exercised volume up and down, mute and restore,
pause and resume, seeks in both directions, Exit, selecting HDMI and
Quick Start standby and wake. The volume run matched 12 cues per tap
and recorded 10 controls redraws. The pause and seek run matched
13 cues per tap and 290 panel pictures. Closing the app restored the
original input and left no viewer or renderer. Quick Start was set
and reversed in a disposable guest because Eco shuts down its test
console. None of these playback controls are enabled on the set.
Replace the guest Base to remove the wake and repeat the control.

### Back and Play inside Litefin

With the publisher's client and the same generated library, Back
returned to the title page but Play then closed the app. Both sinks
had sent STOP. Reopening created a fresh pipeline, distinct from the
flushing seek and natural end paths. The old Base rejected its first
segment. A private [visit](../../web/media/visit/timeline.rs) can
now retire that pair without replacing the app's authority. Back,
two STOP records and the return page actually reaching the display
are all required. The first STOP or withdrawal cuts the old sound.
Another foreground OK and an independent display fence are required
for the new player. Merely hiding controls leaves playback alone.

One early run then hit the 350 ms display cutoff after its first new
picture. Litefin seeks to a saved position **before** the new player
first runs. Applying the paused player's 50 ms clock allowance here
admitted two pictures ahead of measured sound. With Back requested
at picture 100 in both quiet runs, the first two distinct display
observations after restarting were 309 ms apart in the control.
Limiting the advance to a track that has played reduced that gap to
240 ms. The initial sound and display deadlines are unchanged.

The last picture before Back was 104. The control resumed at 105
and the changed viewer at 103, displaying two numbers again.
Both finished at 287, with no skipped numbers, all 12 cues per
output on the expected channels and no rejected GPU work. After
the change median speaker and optical offsets were +26.6 and
+8.25 ms. This is one matched comparison in the headless guest.
Restoring the clock library repeats the timing control. Replacing
the private Base restores the original single-player limit.

### Switching titles with page animation

On December 27 two fresh, disconnected M60 guests used the same
1080p movie window, clocked Litefin viewer and [two-title library](../../web/gpu/tests/litefin/README.md).
Both ran the same remote sequence on emulator build `721563b79e095835`.
The only Base change in the second guest was [allowing the calibrated
window to animate pages](../../web/gpu/tests/gst/planes/README.md#sharing-the-1080p-window-with-litefin).
The two titles have different IDs, posters and playback sessions, with
the same 12-second clip. Their start positions distinguish the visits.

| Observation | Canvas pages | GPU page motion |
| --- | ---: | ---: |
| Last number on Sample 07 after asking for Back at 94 | 98 | 99 |
| Sample 08, first and last | 0–287 | 0–287 |
| Sample 07 after returning, first and last | 97–287 | 98–287 |
| Numbered panel observations across three plays | 578 | 578 |
| Page animation exchanges | 0 | 19 |
| GPU passes during the sequence | 1,156 | 1,175 |

Both restored the original shelf selection, matched 24 alternating
cues on each virtual output, recorded no GPU rejection and released
the two layers on Exit. Each new player waited for its own first
display grant. A decoder can deliver a picture for a seek before the
first visible number. Count those separately. This is a functional
check of graphics ownership, with no claim about performance on the
set. Rebuild without `--page-gpu` for the control. Neither setup is
in the two release kits.

A subsequent walk used a [controller bound to this fixture](../../web/media/fixture/bind.py)
and the revised handling of Back before the first movie frame. An
earlier attempt with the intermediate Base did not establish a
continuous panel sequence. The new test counts each Play separately.
Sample 07 stopped at 99, Sample 08 showed 0–287 and Sample 07
resumed at 99 through 287. The panel showed 100, 288 and 189
consecutive numbers. All 577 matched fresh exchanges and page
motion used 19 more exchanges. Both audio taps matched 24 cues.
The resume added one decoded picture before the flush and had 190
decoded pictures for 189 exchanges afterwards. The counters cannot
attribute that last difference to a particular presentation time.

## Display scheduling and Settings

### Using the third slot for motion

The current slot stays scanned out while the next step is prepared in
the free slot. A cancelled step cannot replace the latest picture.
On M60 model `499b4fa15a259f4b` the test ran the original scheduling,
the overlap twice, then the original again. Each visit used three cycles
of Right, OK, Left and OK in Screen check. Intervals are between
consecutive exchanges in one burst. An interval covering two or more
missed refreshes also counts in the first miss column.

| Scheduling | Exchanges | Intervals | Mean interval | Missed ≥1 | Missed ≥2 | Over 60 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Wait for each exchange | 70 | 52 | 37.62 ms | 38 | 22 | 3 |
| Prepare the next step | 90 | 72 | 28.58 ms | 41 | 9 | 0 |

All 48 endpoints matched. There were no rejected GPU operations.
Back, reopening and Exit during motion released the browser workers.
This is host-dependent scheduling evidence. It cannot predict a panel
rate on the TV.

### Optional native Settings slide

**No longer in use** since release `0f4e97db91b3` of December 27, 2026.
The processor draws all of Settings at the
[pace of the panel](graphics-review.md#the-canvas-at-the-pace-of-the-panel).
The option stays in the source for comparisons.

The [physical CPU control](graphics-review.md#5-the-menu) found a large
difference between focus and page changes. The separate
`LUMO_MENU_GPU=window` Base build keeps the current canvas for focus,
page changes and final frames. While HDMI has a signal it can start a
qualified renderer before the first key. A single 672 × 956
straight-alpha panel texture moves over transparent black on open and
close. It never uploads the HDMI picture. A draw with no offer within
two menu refreshes (33.366 ms) yields to the canvas. Closing the app,
losing the signal or a runtime change releases the producer. The
optional viewer and graphics engine remain removable.

Two separate checks exercised the same Base-only trial.

* With a virtual phone on HDMI-5, Menu, Down, Down, OK, Back and Exit
  used 11 GPU and 49 CPU exchanges. The reversed control used 53 CPU
  exchanges and no GPU exchanges. Login, pairing, the ten files, the
  viewer receipt and the original input survived the updater in both
  directions. Different host load prevents a speed comparison.
* On `b4d9a871fe406118` with a 1080p60 HDMI test pattern, reversing
  the slide, stopping the renderer through an entire opening, resuming
  its late result and terminating it all preserved the exact 1920 × 1080
  menu and returned every HDMI pixel. The stalled opening used seven
  CPU exchanges. The loss case used nine to open and six to close.
  In a separate handoff the menu recorded 11 GPU exchanges, Screen
  check recorded 17, then Settings used 11 more. After a rapid Back,
  reopening and Exit the browser processes were gone and the HDMI
  renderer was warm. The board counted 57 passes and zero rejections.
  Disabling the engine on the earlier model gave 13 CPU exchanges
  with zero GPU work. Re-enabling it restored GPU motion.

### The effect of a connected input

The next paired-phone test used the same closed M60 model
`721563b79e095835`, viewer 3 and original app pair throughout. The
phone opened Settings, moved down twice, entered Picture, went back,
closed the panel and then opened and closed it twice. The full walk
used ten key presses. Each column counts successful layer exchanges.
The missed column counts intervals of at least 1.5 menu refreshes.

| Guest condition | CPU | GPU | GPU intervals missed / measured |
| --- | ---: | ---: | ---: |
| GPU build, HDMI-5 without a source | 125 | 0 | — |
| CPU control, 1080p60 HDMI-5 pattern | 100 | 0 | — |
| GPU build, same pattern | 65 | 26 | 6 / 20 |
| Restored control, same pattern | 107 | 0 | — |

The first guest failed to demonstrate acceleration. A second guest
added the pattern and completed the update and reversal, including
pairing, all ten system files and both Web apps. HDMI selection alone
does not establish that the renderer had time to start. A signal
keeps the renderer warm while the menu is closed. The canvas is
still needed when the signal is absent and during late work.

In a separate HDMI-1 run on the same model, the first walk used
18 GPU exchanges. Opening Screen check, moving Right, OK, Left, OK,
using Back and reopening it preserved the initial RGB digest. Exit
during the next transition left the HDMI renderer available. The
second Settings walk used 25 GPU exchanges. The monitor counted
80 GPU passes and zero rejected operations over the whole visit.

An instrumented run measured a different cost on the first upload
of the panel. The worker finished its initial checks in 360 ms before
the first key. On the first close, sending the panel and waiting for
the texture receipt took 46 ms. The canvas took over by 36 ms and
the late offer was skipped. On reopening, the upload and receipt took
6 ms and seven GPU exchanges reached the layer. There is no separation
of driver allocation, socket copies and scheduling in these two
times. They do not justify stretching the 33.366 ms budget.

The [on-set comparison](#settings-over-hdmi-5) followed the Web update
as a separate experiment.

### Reusing the page behind Picture

The slide of the whole panel and a change inside it take different
paths. Entering Picture keeps the Settings panel still while a sheet
moves over it. A disposable CPU comparison borrowed a spare canvas
to save the uncovered page once per transition. The control redrew
the exposed part as usual. Both ran on M60 model `721563b79e095835`
with the same 1080p60 HDMI-1 pattern and nine round trips per visit.

| Visit | Missed intervals entering Picture | Missed intervals returning | Median first draw in / out |
| --- | ---: | ---: | ---: |
| Control | 24 / 101 | 15 / 108 | 7.17 / 7.00 ms |
| Saved page | 11 / 108 | 28 / 93 | 9.80 / 5.67 ms |
| Saved page | 14 / 109 | 27 / 96 | 9.82 / 5.22 ms |
| Control | 29 / 99 | 27 / 99 | 7.43 / 6.99 ms |

All 18 settled 1920 × 1080 RGB images matched across visits. Exit
restored the entire input image. The first pair missed 39 intervals
each across both directions. The second favored the saved page,
41 versus 56, with a slower final control. The extra initial draw
cost on entry repeated and the gain across a round trip did not.
Keep the ordinary path. The comparison used private builds only and
ended with the control restored.

## Scope and reversal

The guest checks end by returning to Apps and the retained input,
closing all workers, removing private images and comparing the original
reference checksum. The optional compositor can be omitted from a fresh
viewer build. Its four private files must disappear with the runtime.
The PC retains the paired external archives. To reverse the installed
sequence, start from the actual running version and preserve any later
independent changes. Reverse the menu experiment first. Restore each
app while viewer 3 is active, then the old runtime and finally the old
support binaries. A saved account requires its own owner decision before
an app change that would discard it.
