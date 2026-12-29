# How TV platforms present web video

**M60-D1 · December 2026 · Design decision and offline experiments**

Use WebKit for the app, GStreamer for the media timeline and the TV for
presentation. Keep the browser's login, requests, remote controls and
track selection. The base alone chooses which app may show a picture
or play sound. Give the picture and controls independent display layers
when the input route supports them. Keep the existing combined Mali
draw as the comparison. Neither route currently enables playback in
the installed browser.

## What to reuse

| Established practice | What it means for Lumo |
| --- | --- |
| [RDK graphics and UI](https://developer.rdkcentral.com/documentation/documentation/rdk_video_documentation/sub-systems/graphics_and_ui/) places transparent graphics over video. [WebKit's GStreamer implementation](https://bugs.webkit.org/show_bug.cgi?id=193715) calls this hole punching. | Update the title, seek bar or volume without redrawing the movie. Compare what actually appears on the panel during a pause. |
| [LG webOS](https://webostv.developer.lge.com/develop/specifications/app-resolution) specifies 1920 × 1080 graphics with 3840 × 2160 video on UHD models. [Samsung](https://developer.samsung.com/smarttv/develop/guides/fundamentals/managing-screen-resolution.html) also uses 1080p app coordinates on UHD models. | Keep the menu raster stable. Verify the video raster, scaling, colour and HDR independently. These examples establish no M60 format capability. |
| [Arm's Mali guidance](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/mali-performance-1-checking-the-pipeline) explains why a spare buffer can let drawing continue during a display wait. | Permit one frame of overlap only with a verified free third slot. Keep calibration, presentation and playback acknowledgements distinct. |
| [GStreamer clocks](https://gstreamer.freedesktop.org/documentation/application-development/advanced/clocks.html) and [QoS](https://gstreamer.freedesktop.org/documentation/additional/design/qos.html) express presentation times on a common timeline and report late work upstream. | The [paired guest sinks](web-graphics.md#scheduling-pictures-from-the-sound-worker) use a common running-time origin and measured playback-clock feedback. Check drift and revoke the old segment before a seek. Physical timing remains unverified. |
| [GStreamer DMA buffers](https://gstreamer.freedesktop.org/documentation/additional/design/dmabuf.html) need compatible memory, format, layout and synchronization across devices. | Prove the producer and consumer share the same buffer safely before planning a zero-copy path. The board's framebuffer offsets alone cannot establish an import API. |

The M60 has a working legacy Mali-400 ES 2.0 driver under the locked
loader. The WebKit runtime uses a different loader. The usual DRM
render node and a compatible surfaceless EGL implementation have not
been found on this system. [WPE's architecture](https://wpewebkit.org/about/architecture.html)
allows a platform-specific display, but the [WPEPlatform migration
notes](https://wpewebkit.org/blog/2026-10-06-wpe-platform.html) describe a
gap in the earlier video-plane extension. The GStreamer route below is
available independently. Keep the small graphics adapter outside the
page sandbox. No evidence here justifies replacing drivers, adding
another display server or putting a whole TV platform on this set.

## What the existing browser can do

The [pinned source](../../web/gpu/tests/wpe-build/sources.lock) is WPE
WebKit 2.54.6. In `Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp`,
`createVideoSink()` checks for a hole-punch sink before the GL branch.
The ordinary custom GL sink requires accelerated compositing. The
hole-punch route can defer the selection to playbin even on our
CPU-drawn headless page.

* In the **private fixture only**, `WEBKIT_GST_HOLE_PUNCH_QUIRK=bcmnexus`
  selects that behavior in `platform/gstreamer/GStreamerQuirks.cpp`
  and `GStreamerHolePunchQuirkBcmNexus.h`. It is an upstream selector.
  No Broadcom library, chip access or general vendor quirk is needed.
  Use `GST_PLUGIN_FEATURE_RANK=lumoframes:512` with the isolated plugin
  list so [automatic selection](https://gstreamer.freedesktop.org/documentation/autodetect/autovideosink.html)
  picks the local test sink. Do not set these variables system-wide.
* This route skips ordinary caps notifications. In this release
  `naturalSize()` uses 1280 × 720 when the sink has supplied no intrinsic
  size. The packaged browser **really reported that size** at the end
  of a 320 × 180 movie. The sink and panel still delivered all 72
  numbered pictures in order and 576,000 PCM bytes reached the reader.
  A real player must handle aspect ratio, resolution changes and
  subtitles. Never infer actual video dimensions from that placeholder.
* The [alternate hook](../../web/gpu/tests/gst/external.py) feeds the
  negotiated sample back to WebKit and preserves the true dimensions.
  Keep it as the reference for those semantics. Selecting a sink by
  itself also bypasses some configuration in `createVideoSink()`.
  Inspect the sink's actual QoS and lateness properties before comparing
  late-frame counts.

### Isolating the rewind delay

A separate 12-second 320 × 180 H.264/AAC clip ran in Litefin 2.12.0
with the same offline library, viewer, test sink, player styles,
controls, Mali renderer and virtual audio route. The M60 engine was
`499b4fa15a259f4b` at divisor one. The only library change was a matched
WebKit library, injected bundle and two child processes. Both runs
selected the built-in hole-punch route. The private media hook was
inactive even in the build that contained it.

| Elapsed guest time from Left | Packaged 2.54.6 | Locally built 2.54.6 |
| --- | ---: | ---: |
| Key reached the player document | 19 ms | 47 ms |
| Controls became active in the DOM | 200 ms | 236 ms |
| Pause event observed | 3,395 ms | 581 ms |
| GStreamer started the flushing seek | 8,994 ms | 1,355 ms |
| First fresh sink packet | 9,203 ms | 1,415 ms |
| Result | Visit closed after the deadline | Rewound to 0 and finished at 287 |

The packaged browser spent most of the interval before the seek
reached GStreamer. Sending the first control bands took about 11 ms.
Omitting the bands still took 7,666 ms to reach the flush. A simple
control page on the packaged engine did pause, resume and both seeks.
These controls narrow the problem to the browser build and work done
by the real player. They do not isolate a compiler option, prove
hardware performance or justify lengthening the two-second seek limit.

### ARM build control

The [repeatable platform build](../../web/gpu/tests/wpe-build/) uses
the upstream media path. Two Cortex-A9 builds changed only the ARM
floating-point target. Both ran the same Litefin visit and received Left
on picture 123. Times are from the viewer's monotonic clock in the guest.

| Milestone from Left | VFPv3-D16 | NEON |
| --- | ---: | ---: |
| Key in the player document | 4.8 ms | 5.2 ms |
| Controls active | 99.6 ms | 105.3 ms |
| Pause event | 3,012 ms | 593.7 ms |
| Video flush began | 5,898.0 ms | 1,122.6 ms |
| First new video packet | 6,002.1 ms | 1,160.7 ms |

The VFP visit timed out. With NEON the panel observer saw 414 distinct
pictures from 415 source packets including the jump from 126 to 0 and
the final 287. Both audio taps matched all 17 flashes. This comparison
isolates the build flag across WebKit. It cannot attribute all the gain
to Skia or any one library function. The CPU still paints the page.

The ordinary viewer 3 build also accepted the four matching platform
files. Its private payload dropped 18 unused libraries and went from
181,653,337 to 162,512,109 bytes. Its first closed guest ran the screen
check, returned to the same page, reopened it and exited during motion.
This viewer includes no test sink or player hook.

## Can the two display layers work independently?

On the same emulator, a disposable build used the internal 1080p60 SDR
route with no receiver. One screen owner alternated two generated RGB
pictures under clear or partially transparent controls. It reused the
three Web slots at 64 MiB. Each observation required two matching
panel captures. The controls had an opaque patch, a central opening
and a half-transparent patch. Four interior samples and four border
samples matched exactly in all four stages.

| Scene | Upper exchanges | Lower exchanges |
| --- | ---: | ---: |
| Original screen | 48 | 0 |
| Picture A, clear upper layer | 49 | 1 |
| Show controls | 50 | 1 |
| Change to picture B | 50 | 2 |
| Hide controls | 51 | 2 |
| Restore original screen | 52 | 2 |

A second run interrupted the controls with Input. The ordinary cards
appeared. Back restored the original panel hash without another lower
exchange. Both disposable guests left the reference image unchanged.

This establishes independent **RGB graphics** surfaces on that route.
A dedicated YUV decoder plane, hardware decode, UHD and HDR remain
unverified there. On Lumo's own base, the chip's decoder has
[played on the TV](graphics-review.md#the-chips-decoder-and-the-memory-guard) since. The converter and direct paths differ. In particular,
[the saved Cast observations](cast-presentation.md) make HDMI-5 a poor
proxy for the internal player. An input handoff needs exclusive ownership
with Cast, an opaque cover while routing changes, a hidden lower layer
on exit and restoration of the prior input and sound.

## What earns a change in the product

1. Exercise the two layers with moving numbered frames. Hold one frame
   and change only the controls. Require correct alpha, no extra movie
   submissions, no stale images and prompt release after lost peers.
   Compare with the combined path on the same build and route.
2. Remove avoidable transfers before increasing resolution. One
   1920 × 1080 I420 frame occupies 3,110,400 bytes. At 24 fps that is
   71.2 MiB/s **per copy** before textures and output writes. The
   [Mali renderer](web-graphics.md) still receives software-decoded
   pictures. Faster emulator shaders tell us nothing about physical
   decoder safety or memory bandwidth.
3. Require accurate media geometry and clock progress, independent
   remote control, working pause, seek, buffering, mute, subtitles,
   end, error, input changes and repeated visits. Use the chip's decoder through the same new player as Cast.
   [The earlier player](playback-prerequisites.md#hardware-risks-from-the-earlier-player)
   stays withdrawn. Keep the installed receiver, its audio correction
   and its license intact. Any later hardware comparison is a separate
   named change.
