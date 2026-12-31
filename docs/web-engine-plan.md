# Lumo Web Engine and playback on the M60-D1

**Decision record · December 2026 · Installed viewer and offline ARM candidate**

The first thing to finish is **one useful Jellyfin visit**. Choose Lumo Hub
from Inputs, open Litefin, approve Quick Connect, find a title, play it
with sound, pause, seek and go back to the same row. Exit returns to the
previous input. Open the app again and reach the library without another
sign-in. Sign out and confirm the next visit asks again.

Immich Lite exercises the same remote, storage and network design. Open
an album, view a photo, return to the same thumbnail and sign out. A
viewer must be able to do all of this with Lumo Remote. The Home button
keeps its assigned action.

## Recommendation

Keep the published apps for the first comparison. Use WebKit for their
interface and standard web APIs. Keep one owner for the TV's audio
route, clock, display layer and any future chip decoder. The Web Engine
can operate with Cast removed. The [Mali compositor](changes/web-graphics.md)
now presents Web transitions and the native Settings panel on the
reference TV. The installed viewer excludes the experimental video path.
The [silent checks](changes/web-graphics.md#silent-checks-on-the-reference-tv)
reached the keyboard in a fresh Litefin visit. Test authentication and
library access separately from launch and frame delivery.

Follow the [TV platform comparison](changes/web-platforms.md) before
adding another rendering path. RDK and WPE support putting graphics
over separately presented video. The M60 guest has demonstrated
independent graphics layers on its internal route. Use the upper one
for transparent controls when possible. Keep the existing combined
draw as a control and verify actual input routing before adopting the
split. Separate RGB layers still require decoding and conversion.

**Films in web apps are to use the chip's video decoder, too.** Its own count
shows every picture of 2160p60 [on the TV](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard).
The restart in the [earlier Cast trial](changes/cast.md#on-the-tv) came from
that player, most likely from its cached mapping. WebKit is to hand compressed
pictures to the same new player as Cast. Being built, not in a release yet.
The later software Cast receiver has a different video path. Preserve
that release and its audio correction. In the separate [offline browser
trial](changes/playback-prerequisites.md), software H.264 and AAC
decoders produced timed frames and samples. The Mali renderer converted
and scaled the picture. The base alone drove both virtual sound outputs.
The [streaming tests](changes/web-streaming.md) exercise byte ranges,
resume inside Litefin, a segmented movie through MediaSource and
separate delays before and during playback. After a six-second hold
the virtual panel showed every number, but the second new picture
arrived 273 ms after the first. Count the gap as well as lost frames.
The [shared picture comparison](changes/web-graphics.md#sharing-the-final-picture-buffer)
keeps the same GPU draw while removing a large socket transfer.
In a separate 720p24 check, all 72 GPU replies preceded their display
callbacks. None had another eligible picture waiting. Measure that
overlap again on the target before adding a second set of textures.
Keep testing caption changes while the picture is paused and after
seeking within a cue as well as across different cues.
Ordinary Web releases still disable media. See [the earlier TV timings](changes/web.md#where-litefin-spent-time)
for the cost of rendering the interface.

**Measured so far.** The [release files](changes/web.md#release-files-on-the-tv)
ran temporarily on the set with both private server presets. Median
response at the sign-in forms was 56 ms in Litefin and 33.5 ms in
Immich Lite. A [second check](changes/web.md#how-long-hub-takes-to-draw)
using Hub's canvas found that drawing a typical changed selection took
under 2 ms. Opening the apps still took several seconds. With separate
test accounts and generated media, both apps retained a session and
returned from details to the selected item. The next usability check
is the full path from the phone through Hub to the panel. Keep
hardware playback separate from this update.

| Job | Owner | What crosses the boundary |
| --- | --- | --- |
| Navigation and sign-in | Published app in an isolated WebKit visit | Remote keys and bounded text entry. The TV retains volume, input, menus and Exit. |
| Saved account | Lumo Web Engine controller | One app, one approved HTTPS server and the minimum session fields. The TV can forget them while the app is closed. |
| Page drawing | WebKit and Lumo's presentation code | WebKit paints changed regions. An isolated Mali process animates eligible scrolls and fades. The TV owns the visible slot. |
| Network and media format | WebKit network process and GStreamer inside the app sandbox | In the guest, a generated MP4 becomes timed SDR I420 and stereo samples. An online app still needs authorization, bounded buffering and a separately qualified transport. |
| Playback | TV worker, shared with the existing [media work](../base/src/media.rs) | Bounded media messages and playback controls in, clock and errors out. One owner at a time. No filenames, server credentials, driver calls or device handles from a page. |

A 1080p user interface and a 4K film can use different layers. The interface
size alone says nothing about which video formats the display path accepts.
Test each resolution, frame rate, colour format and HDR mode before
advertising it. In particular, a successful H.264 test says nothing about
HEVC Main 10 or HDR.

## How to choose

Compare each option on the same TV, library, remote sequence and clip.
The [measurements](changes/web.md#real-tv-rendering-and-media-checks)
are a starting point. The current release still uses software rendering.

| Approach | Why consider it | Evidence or condition for use |
| --- | --- | --- |
| Current WebKit with software GL | Existing install and control for the timing test | Multi-second key responses make the login form unusable. Keep it as the measured baseline. |
| Direct WebKit drawing to shared memory | Smallest change for pages that mostly sit still | The first measurements are promising. Require a complete library visit, scrolling and a real TV presentation measurement. |
| Mali with a full picture copied back to the browser | Reuses the current frame pipe | In a standalone 1080p test, readback alone took 102–105 ms per picture. Eliminate that copy before investing in animated pages. |
| Mali presenting directly on a TV layer | Avoids readback and can handle scrolling, scaling and transitions | Working in the M60 guest with a separate process, partial updates and base-owned display exchanges. Compare key response, motion and memory with direct drawing. |
| Standard web playback through the shared decoder | Keeps the third-party player's timeline, remote controls and server login together | Preferred if play, pause, seeking and completion match the hardware clock. Prove the decoder independently first. |
| Explicit handoff to a native player | Can avoid a costly browser video pipeline | Try for Jellyfin if the web controls cannot follow the hardware clock or exceed the TV's memory. Keep the session inside the app and return to its row. This alone would leave general HTML media support unfinished. |
| Native client for one service | Can simplify a slow or unsuitable published UI | Reconsider after measuring the remaining time in app code, image loading and layout. Preserve the shared media path for other apps. |

## Order of work and stopping conditions

1. **Make the first screen usable.** Measure opening through first
   actionable focus. Separate package verification, page loading, input
   handling, drawing and presentation. Hold the app and scene fixed
   during renderer comparisons. Then test the TV layout and keyboard
   separately. Use a long row and at least 20 key presses. Proposed
   targets are median response within 150 ms and 95th percentile within
   300 ms on the TV, without skipped keys. Record first launch and warm
   launch separately. A frame received by a test process only measures
   part of the delay.
2. **Finish account and library access.** Use the app's own
   [Quick Connect](https://jellyfin.org/docs/general/server/quick-connect/)
   and retain manual entry. Use a separate origin and restrict network
   access to the approved server for each saved account. Check redirects
   and requests from subframes and workers. Confirm the Immich server
   accepts its new origin before switching it. Protect the token outside
   the browser mount. Never save passwords, pairing codes, API keys,
   cookies or a whole profile. Provide a visible way to forget a login.
   Check an authorized account, reload, full close and reopen, token expiry,
   loss of the server, switching servers, sign-out and removal. A sample
   token only tests the transport. Count successful list, details and
   thumbnail requests without recording private content.
3. **Prove the TV player independently.** The [numbered clip](../web/gpu/tests/gst/cues.sh)
   pairs visible marks with quiet stereo cues. The guest can present
   decoded pictures and output stereo through a base-owned worker.
   Validate shared timing and control across inputs. Measure first picture
   and sound, drift, underruns, pause, seek in both directions, end of
   stream, repeated start, mute and volume. Check that the previous input
   and audio return even on an error. Use the existing
   [message format](../line/src/cast/media.rs). Keep Cast and WebKit
   independent. Neither client should need the other installed.
4. **Connect HTML media.** Enable the minimum reviewed plugins. Test the
   same clip in a local page, the offline publisher client and over HTTPS.
   [GStreamer's playback interface](https://gstreamer.freedesktop.org/documentation/playback/playbin.html)
   supports dedicated outputs. The built-in hole-punch route selected
   the private I420 sink with ordinary headless WebKit. That build
   reported the wrong source dimensions and stalled on Litefin rewind.
   [Compare matched builds](changes/web-platforms.md#isolating-the-rewind-delay)
   before maintaining a fork. Keep the [sample hook](../web/gpu/tests/gst/external.py)
   as a reference for dimensions and timing. Test direct MP4
   separately from segmented streaming and Media Source Extensions.
   During a refill, require sound to stay muted until the new picture
   reaches the layer. Exercise Exit during the wait and watch beyond
   the server's scheduled restart. Check both speaker and optical taps,
   the virtual amplifier and the original input independently. Keep
   the TV in charge of presentation, expose playback position to the page
   and stop everything on exit. Use [Jellyfin conversion](https://jellyfin.org/docs/general/post-install/transcoding/)
   for unsupported media. Exercise subtitles, resume, network failure,
   HDMI changes and repeated visits before offering titles on Watch.
5. **Decide how much graphics work to move to Mali.** Use a fixed scrolling
   library and large photo as well as the plain form. Measure dropped
   frames, key response, sustained CPU use and peak memory. Compare
   direct drawing with a bounded compositor that uploads changed tiles
   once and draws to a dedicated layer. Test menu overlays, video beneath,
   Cast contention and immediate release on Exit or process death. Keep
   web processes away from the GPU node. If script execution or fetching
   pictures dominates, fix that bottleneck first.

Keep each change separable. Record the exact starting build, input and
control before a TV change. Compare like measurements, verify normal
operation again and remove temporary files. Publish no server addresses,
tokens, identifiers or library content. A change to the TV worker needs
its own review against the running release, especially while the Cast
path is changing. No kernel, boot, recovery or driver replacement is part
of this plan.

## Why a GPU port is separate work

The hardware check identified Mali-400 MP with OpenGL ES 2.0. The driver
works with the TV's system loader and offscreen EGL surfaces. The newer
WebKit loader rejected this particular driver, but only over a missing
marker in the file's header. On the development computer a private copy
with that marker loaded and answered a first call. Nothing was drawn with
it yet. So the loader is a formality, and the two points below are the
real work. The current
[WPE platform](https://wpewebkit.org/about/architecture.html) needs
a display implementation. In the pinned 2.54.6 source, inspect
`WPEDisplayHeadless.cpp`, `WebProcessGLib.cpp`,
`PlatformDisplaySurfaceless.cpp` and `AcceleratedSurface.cpp`.
The headless path expects GBM or Mesa's surfaceless EGL platform.
The legacy driver offers neither here. The set also lacks a DRM render
node for the usual [Mesa Lima](https://docs.mesa3d.org/drivers/lima.html)
route.

The trusted, short-lived [graphics process](../web/gpu/BUILD.md) uses
the compatible loader and the owner's existing ARM driver. It accepts
bounded pixel operations and has no page scripts or network access.
The TV owns layer exchanges. In the emulator, a paused picture stayed
on the layer across redraws of Litefin's controls and the TV's controls.
Full WebKit acceleration would also require a suitable WPE backend or a
graphics command interface. Accelerating only the final display of a
CPU-drawn page still leaves page layout and raster work on the CPU.

The installed engine can load such a backend, a small library of our own
that gives WebKit a window. Lumo's Cast part already gives the same driver
a window that way. The second point is safety: the process that runs a
page's scripts would then reach the graphics device, which the plan above
rules out. That is a decision and not a limit of the TV.

### WebGL for the streaming apps

25 menus of streaming apps are drawn with WebGL and stay empty without it. On
December 31, 2026 it was decided that the process of a page may use the
graphics device, only for apps that ask for WebGL. WebKit still draws the page
itself with the processor.

[driver.c](../web/gpu/webgl/driver.c) loads the TV's driver, unchanged, under
the C library of Web Engine. [front.c](../web/gpu/webgl/front.c) offers it as
libEGL and libGLESv2. A first measurement drew a menu of that kind with about
sixty rectangles. On the TV the picture was right. Milliseconds, middle values:

| | 1280 x 720 | 1920 x 1080 |
| --- | ---: | ---: |
| Draw the menu | 19.1 | 27.0 |
| Read the picture back, all of it work of the processor | 51.4 | 116.8 |
| Turn it for the page | 7.2 | 16.0 |
| Draw it once more at 1920 x 1080, as for a layer | 7.3 | 9.1 |
| All together, pictures per second | 16.5 | 7.3 |

Reading takes the same time with 16 bits per point as with 32, so the driver
spends it on each point and not on the memory. The menus draw only when
something changes, so the page size for these apps is 1280 x 720.

**A faster way was measured on the same day**, with
[measure.c](../web/gpu/webgl/measure.c). The driver has mapped its memory
into the process anyway. A finished picture lay there in the same place each
time, and every point of it was right. Copying it from there with large steps
of the processor's NEON instructions, in milliseconds:

| | 1280 x 720 | 1920 x 1080 |
| --- | ---: | ---: |
| Copy the picture | 16.9 | 37.7 |
| The same with the C library's `memcpy` | 64.6 | 143.6 |
| A texture, copied and put into rows for the page | 46.1 | 103.7 |
| The same with two threads | 24.4 | 53.6 |
| A surface in memory, copied and turned for the page | 16.8 | not measured |
| The same with two threads | 9.3 | not measured |

A texture lies in squares of 16 x 16 points and has to be sorted, a surface lies
in rows. With two threads, and with the chip drawing the next picture during the
copy, the menu reached 39.5 pictures per second at 1280 x 720 and 17.8 at
1920 x 1080. The limit for keeping this way was 15 ms, and the surface with two
threads stays below it. So WebGL keeps reading back, and a canvas gets no layer
of its own on the TV.

**This is built in** as [picture.c](../web/gpu/webgl/picture.c). The chip draws
the finished picture upside down into a surface in memory, about 7 ms without
work for the processor. One copy then brings it into the canvas's buffer, the
upper row first. A second thread helps only while pictures follow each other
within 100 ms, because films and scripts need the processor too. The driver
doesn't tell where the surface lies. So each picture gets two rows of new colors
above it, which prove the place and that the chip has finished. If they aren't
found, WebKit reads with glReadPixels as before.

The first engines with WebGL read each picture back twice. WebKit put the
canvas's buffer on the graphics chip too, although the page is drawn by the
processor. [webkit-webgl.patch](../web/gpu/tests/wpe-build/webkit-webgl.patch)
ends that. How many pictures a second a real app reaches on the TV is still to
be measured.

In the emulator, with the TV's driver, a page of our own drew text, pictures,
clear and clipped areas, and into a texture. The menu of FilmRise came up on a
computer with Mesa in the driver's place. Neither says anything about speed.
Open: a program that chose one of several textures by `int(number + 0.5)` got the
wrong one in the emulator. With 0.25 instead it was right, so there `int()` rounds
to the nearest number. That is the emulator's guess for the graphics chip and was
never measured. The language asks for the fraction to be cut off, as Mesa does. The
TV has to show what the chip does.

## What WebKit does without today

This was read in the source of the pinned 2.54.6 on December 27, 2026.

* **Compiled JavaScript does not exist here.** WebKit leaves its compiler
  out on every 32-bit processor, whatever the build options say. The switch
  in [the launcher](../web/runtime/launch.c) changes nothing.
* **One thread paints a page.** That comes with drawing without a
  compositor. The launcher's setting for one thread belongs to Mesa and has
  no effect. Several threads would need the GPU route.
* **WebKit keeps no pictures.** The viewer asks for the cache of a document
  viewer, which turns the memory cache off. A poster that comes back on the
  screen is fetched and unpacked again. The next larger setting keeps up to
  32 MB on this TV. It has not been tried. Compare the time and the
  requests when a page comes back, and the memory in use.
