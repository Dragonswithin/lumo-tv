# Video presentation on the M60-D1

The [Cast playback measurements](cast.md) describe the installed player.
This comparison asks which parts of a TV video player can already use an
established interface. The Web GPU trials, Cast playback and earlier chip
trial have separate evidence. None of the experiments on this page authorize
an installation.

The [graphics review](graphics-review.md) explains the cost of browser page
changes on the TV and closes the native pixmap question below.

## What already exists

* Google's receiver here uses Chrome 84. Its [media interface](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/chromecast/public/cast_media_shlib.h)
  provides both a media backend and a hardware video plane. The
  [plane contract](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/chromecast/public/video_plane.h)
  supplies a screen rectangle and transform. It leaves the buffer format
  and device calls to the platform. Lumo's [geometry callback](../../cast/src/lib.rs)
  currently records that request. The tested player fits a movie to
  the full screen. Arbitrary page geometry still needs a separate check.
* [YouTube's Cobalt player interface](https://developers.google.com/youtube/cobalt/docs/reference/starboard/modules/player)
  describes two ways to display decoded video. A background layer can
  show it through a transparent part of the page. Alternatively, a
  renderer can consume textures. [WPE WebKit](https://webkit.org/wpe/)
  also supports a transparent opening for a platform player. These are
  useful design examples. They do not identify the player inside a
  specific Cast app.
* [Android's surface documentation](https://source.android.com/docs/core/graphics/arch-sv-glsv)
  describes a similar division of labor. A media decoder can write into a
  separate surface and the display can blend that surface with the UI.
  [Hardware Composer](https://source.android.com/docs/core/graphics/implement-hwc)
  needs to know which overlays, formats and strides actually work. Lumo
  does not depend on Android. Likewise, a generic [Linux decoder interface](https://docs.kernel.org/userspace-api/media/v4l/dev-decoder.html)
  describes useful queue and drain behavior. We have no verified V4L2
  decoder and display interface for this board.
* [GStreamer's GL color converter](https://gstreamer.freedesktop.org/documentation/gl/gstglcolorconvert.html)
  performs color conversion in shaders. The existing [Web compositor](../../web/gpu/compositor.c)
  already implements that operation for separate 8-bit Y, Cb and Cr
  textures on the owner's GPU. It can blend controls over the result
  and draw into a completed window buffer that the display can use.

## What the clock must mean

Chromium's [media backend](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/chromecast/public/media/media_pipeline_backend.h)
requires synchronized tracks. It distinguishes a pending packet, an
unavailable playback position and completion of the last real buffer at
the output. [The default timing mode](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/chromecast/public/media/media_pipeline_device_params.h)
uses presentation timestamps. Modes that ignore timestamp order make
assumptions about reordering that the H.264 test movie does not satisfy.
A socket write or a decoder reaching the end cannot stand in for
presentation.

[GStreamer synchronization](https://gstreamer.freedesktop.org/documentation/additional/design/synchronisation.html)
and [sink lateness](https://gstreamer.freedesktop.org/documentation/base/gstbasesink.html)
give useful comparisons. Use one running clock, account for rendering
latency and decide whether a frame is late relative to its interval.
Preserve the original timestamps across fractional frame rates. At
roughly 60 Hz, a 30 Hz picture should normally occupy two refreshes
and a 24 Hz picture should alternate between two and three. Count
decoded pictures, submitted pictures, actual layer changes, repeated
browser redraws and audio samples separately. Verify the final visible
picture and what happens on pause, seek, input change and shutdown.

## Choosing the next comparison

The [earlier chip trial](cast.md#on-the-tv) restarted the TV, so this page left
the chip's decoder out. It has since [played on the TV](graphics-review.md#the-chips-decoder-and-the-memory-guard).
Movies are to use the chip's own video plane below the graphics layers. The new
player limits the time of each call, because
[some of them could block](playback-prerequisites.md#hardware-risks-from-the-earlier-player).
The two verified graphics layers carry Cast's pages and the TV menu.
A third simultaneous layer or direct scanout of a linear I420 buffer
would need independent evidence.

Start with a change to display only. Keep FFmpeg, the receiver library,
the original audio clock and the TV menu. Feed the existing GPU
renderer the same decoded planes and the receiver's controls. Give
the renderer three Cast-owned movie buffers, separate from both the
receiver pages and Web's buffers. The renderer can complete a frame
without asking the CPU to read an entire RGB image back. The screen
helper retains exclusive control of the layer exchange.

The [earlier offscreen TV measurements](web-graphics.md#prior-tv-measurements)
included plane upload, scaling and color conversion. The medians were
18.43 ms for 720p and 28.55 ms for 1080p. At 30 frames/s there are
33.33 ms between frames. A separate [full-frame readback](web.md#real-tv-rendering-and-media-checks)
took over 100 ms. None of these numbers includes a full Cast playback
cycle. Use the same movie and input path in the comparison, make sure
the controls and last picture remain visible and preserve audio. A
regression in frame pacing matters even if the renderer produces the
right pixels.

## Giving the GPU room to work

[Arm's Mali pipeline guide](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/mali-performance-1-checking-the-pipeline)
describes a specific stall. One buffer is on screen, another is queued
for display and the GPU has nowhere to put the next image. A third
buffer can let it start earlier. The tradeoff is latency if frames
pile up. See also the [Web comparison](web-graphics.md#overlapping-video-and-display-work).

The ordering matters as much as the number of buffers.
[BufferQueue](https://source.android.com/docs/core/graphics/arch-bq-gralloc)
separates writing from acquiring and releasing the completed buffer.
[Release fences](https://source.android.com/docs/core/graphics/sync)
identify when the previous display buffer can be written again.
The Cast experiment uses its own sockets and the existing display
driver. It has no Android fence API.

In a private M60 guest the same 30 Hz player fed each presenter. The
CPU control used two movie buffers. The GPU used three from the same
32 MiB reservation. The first GPU schedule waited for every exchange
before starting the next draw. The second let the renderer prepare
one more picture while the driver waited for a refresh. The display
helper accepts only the next slot in the rotation. It waits for the
outstanding exchange before submitting another, acknowledging the last
frame, redrawing the browser alone or changing layer visibility.
Neither schedule changes media timestamps, decoder, audio or TV menu.

| Source and presenter | Fresh exchanges | Additional page redraws | One / two / three / more refreshes between layer changes | Mean paint time |
| --- | ---: | ---: | --- | ---: |
| 720p HTTP, CPU | 300 / 300 | 0 | 57 / 191 / 47 / 4 | 12.41 ms |
| 720p HTTP, GPU waiting | 285 / 300 | 0 | 1 / 253 / 30 / 0 | 23.23 ms |
| 720p HTTP, GPU overlapping | 300 / 300 | 1 | 35 / 239 / 24 / 2 | 21.96 ms |
| 720p to 1080p, CPU | 129 / 150 | 1 | 18 / 64 / 37 / 10 | 16.81 ms |
| 720p to 1080p, GPU waiting | 127 / 150 | 0 | 0 / 81 / 43 / 2 | 27.64 ms |
| 720p to 1080p, GPU overlapping | 146 / 150 | 2 | 20 / 107 / 16 / 4 | 25.52 ms |

There were no missed mixer observations, lost speaker samples or
watchdog resets. The HTTP runs transferred all 2,996,301 bytes and
produced ten tones. The controls remained visible. A separate periodic
panel sampler read 121, 127 and 133 distinct numbered pictures in the
three resolution-change runs. Each included numbers 1 and 150. The
second GPU schedule began preparing a picture during 60 exchanges on
HTTP and 71 on the numbered clip.

These were consecutive trials at clock divisor one. Other host work
varied. The 720p GPU run that waited for every exchange missed fifteen
pictures even though more of its intervals spanned exactly two refreshes.
The CPU timing build has also had much more even [earlier runs](cast.md#measuring-delivery).
The model has no calibration for a full Cast cycle on the TV. An
exchange that returns successfully is weaker evidence than a mixer
observation. The GPU trials were confined to disposable guests. Neither
the installed player nor the separate timing candidate contains this
renderer.

### Check before reusing a buffer

The four startup patterns reuse the first of three slots. In a guest
that waited for the first browser page before inspecting the slots,
the first marker was already white when it should have been red.
A callback identifying the completed buffer could arrive after another
draw had begun. The comparison required a second acknowledgment on
the command socket after the display helper verified all four markers
for that turn. Only then could [the compositor](../../web/gpu/compositor.c)
issue the next pattern. The delayed reader verified all sixteen
markers. The GPU player runs this check at receiver startup. The
CPU fallback does not use the window.

### Repeating the comparison

With the shared compositor acknowledgment, stopping during playback
released the receiver, display helper, player and GPU processes.
Pause through an input change, seek, and a switch to HDMI-5 and back
each reached the last picture with no speaker loss. Repeating the
720p HTTP trial gave all 300 fresh exchanges but only 184 two-refresh
intervals out of 300. A loaded run of the numbered transition gave
126 fresh exchanges out of 150. The improvement is not consistent.

The next comparison read the generated number directly in a buffer
when the virtual mixer selected it. Read the layer generation, address
and picture edge again after the sample. Discard any reading that
crosses a change. Exclude unchanged numbers when counting fresh
pictures. Break the interval measurement across another layer, missing
observations or nonconsecutive numbers. The separate host sampler
continues to check the final panel and browser controls.

| Source | Presenter | Host busy / CPU pressure | Unique at mixer | Additional repeats | Unique at panel sampler | Exactly two refreshes between successive numbers |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| 5 s numbered | CPU | 46% / 7% | 150 / 150 | 2 | 144 | 124 / 149 |
| 5 s numbered | GPU | 88% / 21% | 139 / 150 | 1 | 131 | 78 / 127 |
| 8 s appended | GPU | 54% / 6% | 240 / 240 | 2 | 225 | 182 / 238 |
| 8 s appended | CPU | 55% / 2% | 228 / 240 | 0 | 215 | 150 / 215 |

The eight-second test adds the second segment during playback and
switches from 720p to 1080p at four seconds. Both outputs reached the
end. All four runs had the first and last tag at the mixer, no bad or
reversed readings and no speaker loss. Six numbers missing from the
first panel sample series were present at the mixer. Likewise the GPU
saw tag 1 at the mixer on the longer stream while the first sampled
panel picture was 4. These observations cannot tell whether the final
panel missed a refresh or the host missed a sample.

### Can a decoded buffer go straight to the GPU?

The archived graphics driver was queried with an active GLES 2 window
in the disconnected guest. It advertised [external image textures](https://registry.khronos.org/OpenGL/extensions/OES/OES_EGL_image_external.txt),
[native pixmap images](https://registry.khronos.org/EGL/extensions/KHR/EGL_KHR_image_pixmap.txt)
and [EGL synchronization fences](https://registry.khronos.org/EGL/extensions/KHR/EGL_KHR_fence_sync.txt).
It did not advertise [DMA-BUF import](https://registry.khronos.org/EGL/extensions/EXT/EGL_EXT_image_dma_buf_import.txt).
A texture consumer still needs an image producer and compatible
storage. The [disconnected driver check](graphics-review.md#4-the-drivers-pixmap-route)
rejected the native pixmaps. Sharing a texture between two contexts
in one renderer worked in an emulator test with generated pixels.
The browser and the movie renderer run in separate processes. No
verified interface turned one process's completed slot into a safe
read-only image for the other. These experiments still upload the
planes. The full rendered image avoids a trip back through CPU memory.

## Comparing existing CPU converters

The same ARMv7 harness timed each implementation against Lumo in
pairs. It ran under QEMU user mode with Cortex-A9 selected. Five moving
frames warmed the code, followed by 25 timed frames. The input was
predecoded H.264, 8-bit I420, studio-range [BT.709](https://www.itu.int/rec/R-REC-BT.709-6-201506-I/en).
The times cover conversion into reusable RAM. The partial path includes
identifying changes. None includes decoding, the receiver page, the
driver transfer, synchronization or audio. Host load changes absolute
times. Compare implementations within a row.

[FFmpeg libswscale](https://ffmpeg.org/doxygen/8.1/group__libsws.html)
was enabled in a private copy of the existing 8.1.3 build. The output
was BGRA with explicit BT.709 coefficients, limited input and full
output. The table gives median process CPU time in milliseconds.

| Input | Lumo full | Lumo partial | FFmpeg point | FFmpeg fast bilinear |
| --- | ---: | ---: | ---: | ---: |
| 1280 × 720 | 12.12 | 6.07 | 60.57 | 20.85 |
| 1920 × 1080 | 23.87 | 10.56 | 6.97 | 6.81 |
| 854 × 480 | 15.21 | 8.50 | 43.55 | 18.75 |
| 640 × 360 | 11.81 | 7.09 | 35.03 | 17.72 |
| 1440 × 1080, 4:3 samples | 20.50 | 9.85 | 84.41 | 21.31 |

For native 1080p a single cached 240 × 6 context could write directly
into the existing 24-row band. It produced the same pixels as full
FFmpeg conversion on all 30 frames, using 59–65% of Lumo's partial
conversion time in three paired runs. It also changed the colors.
Compared with Lumo, the mean absolute channel error was 1.234 levels
and the largest was 10 on the moving frames. Nominal white became
253 instead of 255. The context held 63,840 bytes of heap. The static
test executable grew by about 640 kB.

The cross build configured NEON, but did not support the assembler
directive that guards [the unscaled ARM dispatch](https://ffmpeg.org/doxygen/8.1/arm_2swscale__unscaled_8c_source.html).
It selected a generic C lookup table here. Emulating SIMD instructions
has different costs from running them on the chip. Keep this comparison
separate from measurements of a complete guest or TV.

[Libyuv's matrix converter](https://chromium.googlesource.com/libyuv/libyuv/+/refs/heads/main/source/convert_argb.cc#63)
was compared independently against Lumo on the same frame bytes within
each pair, at native 1080p. Its NEON implementation ran in the test.
The default blue coefficient differed by up to 13 output levels from
the reference on nominal inputs. With
[`LIBYUV_UNLIMITED_BT709`](https://chromium.googlesource.com/libyuv/libyuv/+/refs/heads/main/source/row_common.cc)
both converters stayed within one level over all 11,137,500 nominal
input triplets. Libyuv saved about 3–6% of CPU time at full width and
12–14% for 320- and 960-pixel regions. The narrowest regions had no
consistent gain. This comparison used [revision 1916](https://chromium.googlesource.com/libyuv/libyuv/+/d98915a654d3564e4802a0004add46221c4e4348/LICENSE)
and a separate build. The input files for the two library comparisons
were generated separately. Their absolute times are not comparable.

Neither comparison justifies replacing the scaled paths or adding
another library to an installed release.

## Testing a steadier schedule

[Android Media3's release helper](https://raw.githubusercontent.com/androidx/media/release/libraries/exoplayer/src/main/java/androidx/media3/exoplayer/video/VideoFrameReleaseHelper.java)
preserves an earlier schedule while the current estimate is close.
With a sampled display clock it can also align a frame to a particular
refresh. The TV driver here provides no verified equivalent timestamp
to the player. A successful exchange can even follow a driver timeout.
The emulator's host counters are for measurement only.

A private comparison tested just the first idea. Keep the previous
prediction for presentation errors within half a 60 Hz refresh and
re-anchor on a larger error. Continue returning the measured position
to the receiver. Keep the existing 50 ms bound on extrapolation and
reset the estimate on pause, loss of input or a gap in reports.

| Test in running order | Schedule | Host busy | Fresh pictures | Exactly two refreshes / composite intervals |
| --- | --- | ---: | ---: | ---: |
| HTTP | Current timing candidate | 79% | 295 / 300 | 229 / 294 |
| HTTP | Keep prediction | 56% | 300 / 300 | 228 / 300 |
| Appended | Keep prediction | 63% | 215 / 240 | 143 / 215 |
| Appended | Current timing candidate | 53% | 236 / 240 | 180 / 236 |
| HTTP | Keep prediction | 56% | 300 / 300 | 264 / 300 |
| HTTP | Current timing candidate | 83% | 288 / 300 | 225 / 287 |

All six guest runs completed with no lost speaker samples and no missed
mixer observations. The two HTTP trials that kept the prediction ran
with considerably less host contention. They did not consistently have
better spacing. Both versions reached the final tag on the appended
stream. The existing schedule delivered 21 more pictures there. These
results do not justify changing the presentation clock.

## FFmpeg in complete playback

A separate disposable guest build used the 240 × 6 converter for
native 1080p only. The rest of the display path and clock stayed the
same. Two 1080p runs delivered 136 and 124 of 150 numbered frames,
versus 124 and 116 for the control. Mean painting time fell from
18.13 to 13.59 ms in the first pair and from 20.17 to 16.13 ms in the
second. The other costs remained. For example, the second FFmpeg run
averaged 15.75 ms receiving and comparing a frame and 8.58 ms in
exchange. With painting those three steps took about 40 ms per frame,
over the available 33.33 ms.

Both versions showed 214 of 240 pictures on the appended 720p to
1080p movie. All runs kept the last tag and lost no speaker samples.
Host CPU load varied from 60% to 74%. The gain on native 1080p in the
guest did not establish a benefit for the owner's 720p test. The
comparison introduced no change to the normal build.

## Motion across the screen

A small moving object can leave most of the frame unchanged. The CPU
path benefits because it tracks the first and last changed block in
each pair of source rows. [Qt's Linux framebuffer backend](https://raw.githubusercontent.com/qt/qtbase/5.15/src/plugins/platforms/linuxfb/qlinuxfbscreen.cpp)
also limits copies to affected regions. A change at both edges of a
row can still cause a nearly full-width write in Cast.

The [panning fixture](../../cast/tests/clip.py) moves the same
background by one 320th of its width per picture. That is four
columns at 720p and six at 1080p. The number strip stays still.
Measure each span after decoding, including changes from the preceding
picture because display buffers alternate. Ignore the first two
fills and browser controls. In a host check the median fraction of
the screen covered by those spans rose from 31.2% to 89.5% for 720p
and from 27.7% to 88.0% for 1080p. These are areas to repaint.
Some pixels inside them have not changed.

One five-second clip had 75 pictures of each size with stereo Opus
and a tone change aligned to the second part. The six guests used
exactly the same file. All three players used the same sound level
and exposed the browser controls on the same layer.

| Order | Player | Busy / delayed % | Unique at mixer | Repeats | Sampled on panel | Two refreshes / successive numbers |
| ---: | --- | --- | ---: | ---: | ---: | ---: |
| 1 | Installed CPU | 59 / 14 | 108 | 0 | 106 | 39 / 76 |
| 2 | CPU timing candidate | 59 / 22 | 108 | 0 | 104 | 44 / 73 |
| 3 | GPU, one pending exchange | 41 / 3 | 150 | 2 | 134 | 98 / 149 |
| 4 | GPU, one pending exchange | 27 / 4 | 150 | 2 | 141 | 119 / 149 |
| 5 | CPU timing candidate | 30 / 6 | 140 | 1 | 133 | 78 / 129 |
| 6 | Installed CPU | 42 / 11 | 119 | 0 | 112 | 64 / 94 |

The GPU delivered every number in each run. It still had
uneven intervals. The fourth and fifth trials are the closest GPU and
CPU pair by host load. Even there, the emulator's GPU timing and CPU
instruction costs cannot predict the result on the TV. The first
two trials illustrate the limit of a scheduling change when rendering
cost dominates. The timing candidate averaged 30.52 ms painting alone
on the busier run. On the quieter one it averaged 20.50 ms. The GPU
trials averaged 19.45 and 18.70 ms, with work on the next frame
overlapping the display wait.

All six showed the first and last numbers at the mixer, both tone
pairs, zero lost speaker samples and a clean return to HDMI. No
experimental renderer was installed.

## Starting graphics with the receiver

The [timing run on the TV](cast.md#video-timing-on-the-tv) measures
the movie on the layer below Lumo's menu. It has no measurement of
menu speed. The receiver already asks its own GPU context for full HD
pages. Lumo's [additional renderer](../../cast/src/gpu.rs) starts as
soon as the launcher has mounted the enabled receiver image, before
starting the browser. It checks the TV's five memory reservations
and all four marker patterns before the screen helper accepts a page.
It stays ready without generating video frames while idle.

The receiver's pages occupy three buffers starting at 32 MiB in display
memory. Web can use its three starting at 64 MiB. The new Cast EGL window
has three at 96 MiB. A fallback CPU renderer in this build uses two at
128 MiB so a failed graphics startup can finish unwinding safely.
An established renderer that fails mid-movie stops movie presentation.
The receiver's direct pages and the TV's own controls remain available.

The browser still owns its page and the decoder still supplies Y, Cb
and Cr. A page change copies the visible controls into a texture before
the browser can reuse its page. The GPU does color conversion, scaling
and blending, then presents one completed slot to the screen helper.
The helper alone changes the display. At most one exchange may be
pending while a new picture is drawn. A drain, page acknowledgement,
visibility change or final exit waits for that exchange. The same
playback clock, decoder and audio path remain in use.

In a disconnected M60 guest, the receiver qualified all four patterns
without a movie. The ten-second HTTP clip produced 300 fresh exchanges,
one control redraw and all ten speaker cues with no lost samples. The
mixer reported 301 changes with no observation gaps. Of 300 intervals
including that redraw, 43 lasted one edge, 218 lasted two and 39 lasted
three. Turning Cast off mid-movie returned to HDMI-5 and released both
graphics processes as well as the browser, player and screen helper.
These are guest observations. Driver completion on hardware cannot
establish what the panel displayed.

## Updating the receiver's controls during a movie

The [large-page test](../../cast/tests/clip.html) pans a numbered 720p30
movie under a translucent 1920 × 756 shade. The shade changes twice a
second. The old HTTP page changed small controls only twice in ten
seconds. The large test checks whether changes are visible, how many
movie numbers reach the mixer's layer, which thread reads the page,
and whether audio still completes.

The following disconnected M60 trials used the same source, emulator
engine `499b4fa15a259f4b` and divisor 1. All three submitted 12 updates
totaling 69,672,960 bytes. The starting renderer used the installed
early GPU code with timers added in private scratch. The middle run
replaced the per-pixel conversion with a premultiplied upload. The last
also moved the read and scan to a worker. These were development builds.

| Guest observation | Starting renderer | Premultiplied | With worker |
| --- | ---: | ---: | ---: |
| Unique pictures at mixer, of 150 | 112 | 150 | 150 |
| Distinct numbers sampled at panel | 107 | 133 | 135 |
| Shade changes sampled, of 9 | 8 | 6 | 8 |
| Page reads on presentation thread, of 12 | 12 | 12 | 0 |
| Mean read, µs | 2,871 | 2,531 | 2,643 |
| Mean scan including any conversion, µs | 98,338 | 1,707 | 1,587 |
| Mean page send, µs | 8,994 | 6,639 | 5,849 |
| Mean wait after send, µs | 1,223 | 4,438 | 4,457 |
| Mean driver upload call, µs | Unmeasured | 4,131 | 3,929 |
| Mean draw, µs | 29,700 | 17,437 | 17,730 |
| Mean / maximum paint, µs | 41,746 / 162,355 | 18,648 / 47,570 | 18,610 / 51,031 |
| Gaps over 50 ms | 18 | 18 | 20 |
| Host busy / tasks delayed, % | 23.6 / 0.6 | 13.1 / 0.4 | 19.7 / 0.3 |

The upload call can overlap the socket transfer and acknowledgement.
Adding those times double counts work. No speaker samples were lost.
Only the first change showed a large reduction in guest scan time. The
additional worker removed reads from the presentation thread. These
runs do not establish a speedup from that worker alone. Panel sampling
can miss a short-lived picture, and host load varies.

[The reader](../../cast/src/gpu/pages.rs) holds one request and the
browser retains ownership until the helper replies. A movie can use
the previous controls during that read. A seek, clear, or change of
visibility invalidates an older result. The helper waits up to the
original two-second deadline before releasing the page. The
[Cast upload](../../cast/gpu/page.h) keeps the browser's premultiplied
pixels and blends them over opaque video. The TV's straight-alpha menu
and Web's commands are unchanged. See the [on-set comparison](cast.md#cast-graphics-on-the-tv)
for the separate hardware evidence.

## Releasing a picture after the renderer reads it

**Single change from the receiver with video credits.** For 1280 × 720
I420, each picture contains 1,382,400 bytes. At 60 fps one full
transfer is 82,944,000 bytes per second. The old screen helper read
the whole picture from a file and then sent it along a stream socket.
The receiver and sender also copied decoded planes to supply that file.
There is no change in the three GPU texture uploads.

The [launcher](../../cast/src/pictures/storage.rs) creates a private
file in its own temporary filesystem and opens a separate read-only
handle. It unlinks the name and writes the entire maximum length to
reserve space. It sends the sole write handle to the player before
launch. That player checks the identities and sizes, maps the file
and closes the writable descriptor. Each decoded picture is packed
directly into that mapping after checking its dimensions, format,
strides and plane limits.

The [window reader](../../cast/gpu/reader.h) takes one read-only
descriptor after four startup checks. It rejects a second import, a
linked or non-regular file, wrong size, wrong access mode and excess
rights. A 32-byte command supplies dimensions, color and destination.
The renderer acknowledges after consuming all three planes. The
screen helper then releases the slot to the player. A draw uses the
staged textures and the latest complete browser controls. Release also
works before the first browser page has arrived. Receipt of the last
display exchange remains a separate operation.

**Qualification.** The paired emulator returned through both updates
with ten programs and libraries matched and the same virtual phone and
login. A separate run with the stricter host updater gave the same
result. Only the launcher and the release version changed in the package.
The existing receiver library and all other programs stayed byte-identical.
In an isolated run with a numbered 60 fps clip, mixer tags
and the desktop viewer initially disagreed by more than a factor of
ten. A pending flip could cause the observer to reject the still-active
page. After the emulator change 595 distinct tags reached the mixer
and the viewer sampled 478, including number 600. Still count missed
observations separately. A busy-host run of the release delivered
492 tags, including the final one. These results do not predict the
M60-D1's sustained frame rate.

With other emulator builds paused, the same generated ten-second
720p60 movie reached the following counts in three disconnected runs.
The last two used the identical new release. Every run decoded all
600, displayed number 600 at the mixer and produced ten speaker cues.
The observer saw every layer generation. No interval between fresh
exchanges exceeded 50 ms.

| Guest | Host CPU busy | Unique mixer numbers | Mean send (ms) | Mean receive (ms) | Mean paint (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous transfer | 30% | 594 | 1.28 | 1.21 | 14.00 |
| Shared picture | 20% | 594 | 0.48 | 2.09 | 9.79 |
| Shared picture, repeat | 16% | 596 | 0.45 | 2.05 | 9.42 |

The newer receive step includes about 1.45 ms staging the three
textures. The older build charged that work to paint. Compare both
steps together and allow for overlapping work and different host load.
These runs show that the transfer can keep up with nearly all of this
stream in a quiet guest. They show little difference in delivered
picture counts. A separate guest with a sender on an isolated virtual
cable received the full 720p30 file, changed volume and delivered all
300 pictures. A 24-second test sent all 720 pictures across queue wrap.

### A decoded picture the renderer can read directly

The shared file still needs the player to copy every visible row.
A separate guest trial used FFmpeg's
[frame allocation callback](https://ffmpeg.org/doxygen/8.0/structAVCodecContext.html)
to let the decoder write into that file. The decoder still owns any
reference pictures it needs. The player keeps an extra reference to
the picture on loan until the renderer finishes reading the planes.
This reference belongs to the display connection so a seek can discard
the old movie without freeing pixels still in use. The GPU still
uploads three textures.

Eighteen slots of 1.5 MiB plus a 3 MiB packed area fit in 30 MiB.
Only a complete 1280 × 720 picture with the checked alignment, plane
addresses, strides and padding can use a slot directly. Cropping,
other resolutions or a busy pool use the original packed path. In a
separate ARM test with twelve queued pictures and one outstanding
receipt, 18 slots served all 120 pictures in each of two 720p60
streams. With twelve slots, only 84 pictures avoided packing.
All decoded pixels and timestamps matched the ordinary decoder.

The first full guest run sent 404 direct pictures from a ten-second
720p60 movie. It decoded all 600. Host CPU pressure was 22.9% and
the maximum measured decoder lag was 516 ms. A second movie changed
resolution nine times. All 75 submitted 720p pictures used slots
and the other 73 were packed. This establishes the handoff across
sizes. It does not establish a playback rate on the set.

The guest reserves the packed area first. If the rest will not fit,
it releases the partial allocation before handing over the file.
With a 24 MiB temporary filesystem the guest took that path, sent
all 150 pictures of the mixed-size test and repeated nine changes of
resolution. The same play test with the full pool sent 75 direct and
75 packed. Peak player address space increased from 58.5 to 85.5 MiB
and peak resident memory from 52.0 to 67.9 MiB. Shared pages may count
in more than one process. A separate test checks a missing read receipt
after seeking. Even when the new movie times out, the old picture
stays on loan until its own receipt arrives.

## Replacing just the changed rows of a control page

**Separate comparison.** A five-second 720p30 page has a full-width
translucent shade covering 756 rows at output resolution. Two 24-row
strips change twice a second. The page also clears, repaints identical
pixels, shrinks to 1440 pixels wide and returns to full width. Checking
both strips in the center and near the right edge distinguishes
a stale strip, a missing clear or a stale wide page. The corner marker
can be covered at startup, so check its disappearance and return
separately. An initial test had incorrectly treated a covered corner as
failure of both strips, even when all four strip samples were correct.

The [page worker](../../cast/src/gpu/pages.rs) moves the last confirmed
crop into the next request. It compares every row and skips the largest
unchanged interval between changes. At most two contiguous subimages
cross the socket. Matching pixels require no command. A change of bounds
requires a complete replacement. No draw occurs between updates. Only
after all acknowledgements can the new crop serve as a reference.
Visibility changes, cancel, seek or a lost receipt break that chain.
The two buffers together use at most 16,588,800 bytes. The live browser
slot stays held until the page is consumed or the update is cancelled.

| Isolated guest, same 11 page reads | Whole crop | Changed rows |
| --- | ---: | ---: |
| Submitted control bytes | 56,609,280 | 23,247,360 |
| Fresh tags at the mixer | 150 | 150 |
| Distinct tags sampled on the panel | 145 | 147 |
| Expected control states seen | 9 / 9 | 9 / 9 |
| Lost speaker samples | 0 | 0 |

Eight partial commands were accepted. Two identical pages needed no
upload. The 59% byte reduction includes the clears and width changes.
It applies to this fixture. A dense animation can still change every
row, and an unchanged row must still be read to prove it is identical.
No physical measurement of these changes is available.

**What if every row changes?** In a separate guest test, twenty
translucent pages covered the full width of the output. Thirteen
were 724 rows high and seven were 720 rows high. Twice a second
both halves of the page changed tint over the numbered 720p60 movie.
Two opaque strips and the brightness on either side of the boundary
identify missing, mixed and stale states.

All twenty states and ten sound cues arrived in both builds. The
changed-row worker submitted 110,991,360 bytes in twenty full updates.
It caught one repeated page, saving 5,560,320 bytes, and found no
partial rows to send. Every one of the 21 reads ran off the presentation
thread. The repeated page was a different size in the control, so
compare the observed bytes within each run. The repeat is incidental.
For a dense page this method still needs to read, compare and upload
the entire changing area.

### Keeping the overlay in its original rows

A 1920 × 720 control page beginning at row 180 was already contiguous.
Moving it to row zero copied 5,529,600 bytes. Shortening the buffer
also caused 2,764,800 bytes to be zeroed before reuse, outside the
old read timer. The worker now keeps the full 8,294,400-byte buffer
and borrows the visible range. A narrow crop keeps its first row and
packs later rows toward it. Only that range enters comparison and
upload. A failed read cannot publish any part of the previous page.

Host tests cover nonzero origins, overlapping moves, transparent
middle rows, the bottom-right pixel and the next empty page. The
old implementation failed the full-width test by shortening the
buffer. This change keeps the same socket protocol.

### A separate test of shared control pages

A disconnected guest gave the renderer a read-only view of two
preallocated control pages. The page worker alone writes each one
and may reuse it only after the last texture receipt. An uncertain
receipt retires that page. The two slots take 16,588,800 bytes in
the receiver's temporary filesystem. With 18 MiB available in total
and the existing movie file already allocated, the guest fell back
to the socket before handing off either page.

| Guest control fixture | States observed on both paths | Texture upload bytes | Pixel bytes on socket with shared pages |
| --- | ---: | ---: | ---: |
| Progress, clear and resize | 9 of 9 | 23,247,360 | 0 |
| Changing shade | 9 of 9 | 58,060,800 | 0 |
| Dense tint | 20 of 20 | 110,991,360 | 0 |

The fallback transmitted all the texture bytes. The shared path still
sends commands and waits for acknowledgements. It still reads each
page and uploads the selected pixels to GL. This is a private
experiment. Available memory and performance on the set remain open.

## When decoding falls behind sound

[GStreamer's quality-of-service design](https://gstreamer.freedesktop.org/documentation/additional/design/qos.html)
describes sending lateness information upstream so a decoder can avoid
work that would miss presentation. [FFmpeg accepts a per-packet decoding
policy](https://ffmpeg.org/doxygen/8.0/group__lavc__decoding.html).
Lumo already has a measured clock and a threaded FFmpeg decoder. The
trial uses both.

Keep submitting all packets. A B picture can be used by later frames.
Ask the H.264 decoder to omit a picture only if the decoder determines
that it is disposable. The player makes this request only after showing
a picture on the current timeline, with a recent running clock and six
distinct presentation times spanning at most 125 ms. Six pictures at
30 fps span at least 166 ms. Ordered pictures, the latest timestamp,
startup, seek preroll, holds, sustained clock silence and the final
drain keep normal decoding.

For the original 600-picture 720p60 signal, an isolated ARM decode
found 401 reference pictures, including 182 B pictures. Dropping every
B picture would corrupt playback. With a continuously late clock the
initial policy omitted 198 on the host. The first disposable picture
arrives before the cadence is known. Every retained picture and the
last presentation timestamp matched full decode. With an on-time clock
all 600 survived. These are checks of behavior, separate from a
measurement of a working TV.

The ARM build uses Cortex-A9 NEON and three frame threads. Four threads
in a user-mode emulation trial delayed first output from packet five to
six and added about 1.35 MiB to the picture pool. Throughput varied with
the host CPU allocation. Keep three while evaluating the cost of the
renderer and decoder together. Neither omitting disposable pictures nor
adding threads guarantees a 60 fps output. A stream with only reference
pictures gives the decoder no such work to omit.

### How late is the picture?

The first policy waited until the incoming timestamp was 50 ms late
and a later timestamp was already due. By then several pictures could
still be inside FFmpeg. The next comparison used the newest timestamp
returned by the decoder to detect a deficit. A display waiting for a
refresh cannot by itself trigger the new rule.

* Require the newest decoded picture to be at least two 60 Hz refreshes
  behind the measured playback clock. A new timeline, repeated
  timestamp, pause or stale clock clears the evidence.
* Only ask about a packet within the existing interpolation and
  preparation interval, about 67 ms ahead at most. A later timestamp
  must have been submitted already. If that later picture is still in
  the future it must be within two refreshes of the current one.
  This can omit a disposable picture just before a pause. FFmpeg
  still receives every packet. The position reported to the sender
  and the deadlines for showing retained pictures do not change.
* When a packet produces no picture, the next request can arrive before
  the receiver checks the socket again. For up to six packets from a
  skip request, allow one more compressed picture to wait if the player
  already has the active picture and its successor on the same timeline.
  The second waiting slot adds at most 2 MiB. The bridge's limit on
  future grants, decoded queue size and allowance for a drain stay fixed.
  Audio, pause and cancellation can pass a waiting packet. The video
  order and the end marker remain binding.

### Disconnected timing comparison

Each worker in this comparison spent at least 22 ms per returned
picture. That includes each picture returned at the end. A packet
that yielded none paid only its actual decode time. This cost is
artificial. It tests whether the player can recover from a slow
decoder within one ten-second 720p60 clip.

| Guest trial | Distinct numbers at mixer | Peak decode lag | Median picture delay during seconds 1–9 |
| --- | ---: | ---: | ---: |
| Full decode | 600 | 3,904 ms | Unmeasured |
| Check incoming time | 416 | 809 ms | 368 ms |
| Same, with the extra slot | 435 | 190 ms | 138 ms |
| Extra slot, check output, 50 ms threshold and horizon | 428 | 121 ms | 66 ms |
| Extra slot, check output, two refreshes and bounded lookahead | 427 | 94 ms | 43 ms |

Each run reached the last number and produced ten speaker cues.
The first run took nearly fourteen seconds. The last picture in the
last run appeared on the sampled panel 10.03 seconds after the first
cue. A separate trial charged every packet 23 ms and every sixtieth
207 ms, including those returning no picture. Sound continued, but
video still fell over six seconds behind. Work the decoder cannot
avoid can exceed the available time.

Measure the speaker count at the mixer, interpolate media time
between the generated cues and subtract the numbered picture's
timestamp. Exclude extrapolated samples from these medians. This
describes the simulated speaker and display inputs. Host load varied.
On the unthrottled transfer build another guest did deliver 600 unique
pictures with 599 single-refresh intervals and all ten cues. Of 540
observations bracketed by cues the median picture led the simulated
speakers by 24.8 ms. There is no measured basis for adding that delay
to every physical output.

### Repeat with the packaged player

With the same 720p60 numbers the disconnected release build decoded
all 600 frames, sent 599 and coalesced one pair. The mixer read 599
distinct tags and the desktop sampler read 506, including the first and
last at both taps. The last panel tag followed the first simulated
speaker cue by 9.963 seconds. The 720p30 HTTP volume check sent 300 of
300 and restored its level. The paired guest verified the update and
its undo. Only the Cast launcher and the release version changed.

The delayed worker was rebuilt separately. Charging 22 ms per returned
picture gave 420 distinct tags, a 102 ms peak decode lag and a 52 ms
median picture delay in seconds 1 to 9. The last panel tag came at
10.055 s. The 23/207 ms packet test still took 16.275 s, with the
mixer reading 403 tags. Each run had ten speaker cues. A timely
soundtrack cannot establish that the movie is keeping up.

### Other ways to reduce the cost of drawing

Arm's [Mali OpenGL ES optimization guide](https://developer.arm.com/-/media/Files/pdf/graphics-and-multimedia/Guides/DUI0555C_mali_optimization_guide.pdf#page=142)
recommends limiting texture traffic and unnecessary drawing through
transparent layers. Two separate host comparisons tested those costs.
Neither changes the installed renderer.

* The first interleaved Cb and Cr into a two-channel texture. Two
  samples can then replace three. A software GLES comparison found
  identical pixels across color modes, odd chroma dimensions and
  hostile ramps. The extra CPU read and write at 720p30 amount to
  27.65 MB/s. The NEON packing test passed alignment and tail checks.
  Neither host timings nor the guest's optimized three-sampler path
  resolve that tradeoff on this GPU.
* The second retained the same texture coordinates and clipped the
  controls draw around a large band of all-zero BGRA pixels. With
  title and progress controls it skipped 404 of 586 rows. A software
  GLES test at a width of 1920 went from 33.26 to 29.95 ms per draw.
  The full tint skipped zero rows. Paired output pixels agreed after
  updates, clears and size changes. The receiver's measured upload
  size says nothing about how many of its intervening rows are empty.
  A useful next comparison must include both dense and sparse pages.

### Slow display and decoder together

One test added a 31 ms minimum to drawing each movie frame. Another
also charged at least 22 ms for each picture returned by the decoder.
Both costs are synthetic. The 31 ms draw alone rules out 60 fps. The
question is whether sound and the pictures that can be shown still
reach the end together. Use the same ten seconds of numbered 720p60
video and the same speaker cues throughout.

| Guest condition | Distinct pictures at mixer | Peak decoder lag | Median picture delay during seconds 1–9 | Last sampled panel number after first cue |
| --- | ---: | ---: | ---: | ---: |
| Slow display | 301 | 0 ms | 13.7 ms | 9.996 s |
| Both, full decode | 408 | 3,585 ms | 1,305.5 ms | 13.631 s |
| Both, bounded decoder catch-up | 300 | 95 ms | 100.5 ms | 10.081 s |

Sending more pictures can make playback worse if they are already
old. The player can retire obsolete decoded pictures while waiting
for the screen. A new clock value cannot stand in for a missing
receipt. In a separate host check the player detected a lost screen
receipt after four seconds even with a running clock.

### Giving the decoder time to return a newer picture

The player can finish sending an old picture while the renderer
is still drawing the previous one. Choosing that picture immediately
can leave a newer one waiting for an extra refresh. During sustained
decoder recovery, use the time from a movie offer to its copy receipt
to estimate when the renderer can take another picture. Leave half a
refresh to deliver it. Wait at most one refresh before choosing, and
cancel that wait as soon as a timely picture arrives.

The player continues to serve sound, clock reports, replies and
remote commands. A receipt releases the shared pixels. It says
nothing about when a frame became visible. Account for a preceding
wait only once. Discard the estimate on a pause, held clock, seek,
stale receipt or final drain. A clock update alone cannot stand in
for the copy receipt.

Require two refreshes of decoder lag to start recovery. One refresh
can sustain it for the next few packets. Using one refresh at startup
could discard a future frame during a brief disturbance. The decoder
still decides which pictures can safely be omitted.

In four runs with the same two artificial costs, host
scheduling pressure stayed under 1%. The middle eight seconds of the
ten-second clip gave the following delays measured against the
virtual speaker cues.

| Recovery rule | Distinct mixer pictures | Median picture delay | 95th percentile |
| --- | ---: | ---: | ---: |
| Original threshold, immediate choice | 305 | 99.7 ms | 117.6 ms |
| Lower threshold once recovering | 303 | 92.0 ms | 109.7 ms |
| Wait during the previous draw | 306 | 77.3 ms | 95.2 ms |
| Both changes | 303 | 66.7 ms | 84.3 ms |

With both changes, the guest kept all 600 pictures at normal speed
and with an artificial 15.5 ms minimum per decoded picture. When the
test added another 40 ms every sixtieth picture it decoded 582 and
the mixer saw 576. Each run had ten speaker cues. The 31 ms drawing
test measures how far the picture trails under pressure. It cannot
show 60 fps. The final player tracks offers separately from logging
so a copy that spans a pause cannot inflate the estimate.

This result depends on load. With other work competing for CPU
time the two-cost test produced median delays of 103.5 and 106.3 ms
before and after deferring selection. Neither the number of pictures
nor the delay improved in that pair. Record host CPU pressure along
with the media timestamps. The real TV must be measured separately.

### Keeping the original exchange target

The player can select a picture up to one refresh before asking for
its exchange. Time spent checking the preceding receipt or dropping
obsolete pictures uses part of that lead. Previously the display
channel started another full preparation interval when the player
reached the socket. A scheduling delay at this point could therefore
push an otherwise timely picture into the following refresh.

A host regression moves the decision clock 50 ms into the past. The
40 ms picture is due by the time it reaches the socket. The original
player sent an 18-byte message asking the screen to wait. The corrected
one subtracts the elapsed time before sending. It produced a six-byte
untimed message on both renderers. The channel still computes the
absolute deadline before packing a picture. A scheduling interruption
between the final two clock readings remains possible.

A paired guest installed and reversed the correction with the
same phone, login and HDMI input. Eight playback and control tests
passed, including all 240 pictures of the appended movie. In the
ordinary numbered run the mixer received 586 of 600 pictures and
held none longer than two refreshes. A different, heavily loaded
run with dense controls held one picture for ten refreshes. The
socket regression establishes the deadline behavior. The guest runs
do not isolate its effect on frame rate.

### A separate overload test at refresh pictures

A slow decoder may still fall behind after skipping every picture
that no later one needs. A private experiment checked whether the
next independent H.264 picture could help. It allowed skipping a
run of compressed pictures only when an instantaneous decoding
refresh (IDR) picture was already in the queue and due. The same
decoder received the complete IDR. Pausing, a stopped clock,
a changed stream or uncertain headers ruled out a jump.

For one ten-second 720p60 test, a complete host decode and the short
path agreed byte for byte on every retained picture. The receiver
can supply the same stream parameters twice on its first picture.
The test checks that they agree and preserves both copies. It still
rejects a change of parameters for this optimization.

In a disconnected guest we charged 23 ms per input and 207 ms
instead on every sixtieth one. The ordinary timing trial presented
405 distinct pictures at the mixer. The last number was visible at
the sampled panel 16.60 seconds after the first speaker cue. With
nine jumps, the mixer presented 276 distinct pictures and the last
number appeared at 10.75 seconds. Median picture delay at the mixer
during seconds one through nine fell from 1.95 s to 0.38 s.

**Keep this out of a release.** The longest jump omitted 28
compressed pictures in one go. The largest confirmed hold still
lasted fifteen refreshes. A single extra 40 ms delay led to no
jump. Repeated delays under host contention led to one seven-picture
jump. A better end time alone would give the wrong impression of
smoothness. This test imposes artificial work even on packets that
FFmpeg could otherwise skip.

### The size of the render target

The [Arm guide to Mali framebuffers](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/mali-performance-2-how-to-correctly-handle-framebuffers)
describes how a tile-based GPU can keep intermediate results on chip
and where it still has to write the final color buffer. On this build
the receiver draws controls at 1920 × 1080. A 1280 × 720 film need
only be composed at 1280 × 720 if the display scales it. This would
also scale any controls. Check their alignment and legibility across
changes to the page.

A disconnected ARM comparison measured writes from the graphics
engine. Restricting drawing to a corner of a full-size surface still
wrote 8,294,400 bytes. A separate 1280 × 720 surface wrote 3,686,400
bytes, 56% less. That saving applies to the final color buffer.
Decoding, texture uploads and the physical panel are separate.
The browser stayed at full size. The guest used three separate pages
of each size and returned to full size for 1080p sources.

For 720p, position a control relative to its original screen coordinates
and sample the premultiplied color with linear filtering. Rounding the
origin within a moving crop made stationary lines change brightness.
A host test moved the crop over 36 thin lines at seven positions.
Nearest sampling lost 88 of 252 lines. With the screen coordinates
and filtering together the line profiles stayed identical. This
still needs a visual check on the panel.

**Changing resolution.** Keeping both EGL surfaces alive exposed a
stall on the fourth picture after a switch. The first mixed-size run
delivered only 111 of 150 pictures to the mixer. The driver accepted
a swap interval of zero and the stall still took 1.38 seconds. The
[EGL rules for destroying a surface](https://registry.khronos.org/EGL/specs/eglspec.1.4.pdf#page=42)
allow the renderer to retire a surface after switching away. The old
frame's display memory must stay reserved until the exchange finishes.
Keep the completion of a graphics command, the driver's exchange
receipt and the displayed frame number as separate observations.

After the last graphics callback, the trial made the incoming surface
current and destroyed the outgoing one. In the same guest, the movie
then delivered all 150 numbers and the longest draw fell to 19.8 ms.
A second clip changed resolution nine times in five seconds. The
browser and mixer saw every change. The mixer received 150 pictures
in order, the panel sampler saw 146, and the right speaker changed
level at all nine joins.

| Ten-second 720p60 control in the guest | Full-size window | Movie-size window |
| --- | ---: | ---: |
| Mean draw (ms) | 9.65 | 7.83 |
| Longest draw (ms) | 17.36 | 19.93 |
| Distinct numbers at mixer | 600 | 595 |
| Distinct numbers sampled at panel | 518 | 549 |
| Last panel number after first speaker cue (s) | 9.966 | 9.955 |

Both runs decoded every picture. The smaller window coalesced five
pairs. Sampling the panel missed a different number in each run.
A lower mean cost did not ensure smoother motion. The emulator
measures the commands and their results without reproducing the
physical GPU's memory bandwidth, panel scaling quality or timing.

**Controls at the smaller size.** Three separate installations and
reversals in a paired guest checked the smaller target, then the
pending-page timeout, then the changed-row commands. All 150 numbers
in a nine-switch test appeared at the correct target width. The panel
showed all nine progress states and all twenty changes on the dense
overlay. With other CPU work running, the same 600-picture movie
reached 534 distinct mixer pictures without the overlay and 391 with
it. The longest confirmed holds were three and seven refreshes
respectively. Both runs reached picture 600. This measures a case
where checking only the last picture would hide visible interruptions.

### Sending a repeated edge only once

If a full-width translucent page has a long constant color on the
right, the renderer can extend the last column of a smaller texture
with `GL_CLAMP_TO_EDGE`. The check compares all four channels within
each row, including the boundary. Each row can have a different
color. Keep the original screen coordinates. The texture may use
512 or 1024 columns, or all 1920 for an arbitrary picture. The browser
continues to draw its full page.

A pair of disconnected runs used the same two movie sizes, direct
decoder slots, timing and changed-row commands. A separate host
comparison checked the resulting pixels against full-width rendering
at both target sizes. The table uses uploads counted in each run.

| Controls | Ordinary upload (bytes) | Repeated edge (bytes) |
| --- | ---: | ---: |
| Small | 166,320 | 166,320 |
| Progress | 23,247,360 | 9,392,640 |
| Translucent shade | 58,060,800 | 15,482,880 |
| Twenty large pages | 110,991,360 | 29,597,696 |

All twenty states reached the virtual panel. The smaller transfer
reduced mean upload time from 15.3 to 4.0 ms. Checking the rows cost
more CPU time. The mixer saw 370 and 386 of 600 pictures, with
different host loads. Median delay relative to the speaker cues
was 28 and 42 ms. An extra 49 numbers also reached the mixer in the
plain comparison, where both builds transferred identical amounts.
The byte saving is repeatable. These timings do not establish
smoother playback or the shape of a particular app's controls.

A one-pixel marker can force the texture to grow. Removing the marker
need only change its row. A further host test kept the wider texture
whenever updating its rows cost less than replacing it, including
the second command's overhead. It still allowed a narrower upload
on a complete repaint.

The full movie test put a blinking marker across two possible widths
of the texture. Each of the 18 states appeared, including the erasures.
Growing and shrinking the texture at every opportunity cost 29.20 MB.
Keeping it wide enough to update just the changed rows reduced that
to 14.49 MB. The original full-width rows did better still at 11.06 MB.
The marker changed just 36 of 432 rows at a time. That differs from a
tint which changes the whole page. These are pixel byte counts, and the
two workloads favor different choices. No change is installed.

### How much time is left to draw?

The screen lets the player reuse a picture after it has copied or
uploaded the pixels. It can still be drawing at that point. When
video is already late, the player may wait briefly for a more recent
picture to finish decoding. A long upload can make the previous
cycle look like a long draw. This can delay the next choice even
after the draw is over.

A separate experiment included the upload time in the copy receipt.
It kept the display acknowledgement separate. With 22 ms per decoded
picture, a controlled host clock and 10 ms to upload followed by
8 ms to draw, the player offered 456–457 pictures instead of 393–402.
With 2 ms to upload and 16 ms to draw both offered 456–457. The test
used four clock phases, actual H.264 decoding and simulated work
durations. The number of pictures decoded stayed the same.

In a disconnected 720p60 guest with the 10 and 8 ms minimum costs,
the mixer saw 361 of 600 numbers on the previous player and 426 with
the extra timing. Median delay behind the speaker cues fell from
43.5 to 40.3 ms. Both had 0.4% host CPU pressure. Under higher and
unequal load the next pair delivered 338 and 344 with median delays
of 64 and 137 ms. All ten speaker cues and the last picture arrived
in each run. The change remains a separate experiment until there is
evidence that upload time limits the real receiver.

### Can the decoder start the next packet sooner?

Two private trials sent the last picture together with the decoder's
completion message, or supplied one waiting packet early during late
playback. The latter keeps the original queue entry until the
preceding packet completes. This preserves the credit limit, the
order of controls and the end of the video. The host check found
the same pictures in the same order with 605 worker messages instead
of 1,203 on a 600-picture movie.

With a synthetic cost of 22 ms per output in a lightly loaded guest,
the decoder took the next packet early only three times. The mixer
showed 426 numbers compared with 429 in the control. With both
changes and higher host load the decoder took 381 packets early.
The wait after a picture fell to 1.36 ms on average, compared with
2.52 ms in the last control. The mixer saw 402 numbers compared
with 409. Host load varied. Fewer messages alone did not establish
smoother playback. Keep the original worker for now.

### Uploading while the previous picture finishes

Arm's [Mali guidance on updating dynamic resources](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/mali-performance-6-efficiently-updating-dynamic-resources)
explains why updating a texture still in use can force a wait or
an extra copy. It describes rotating the resources that change on
every picture. We tried two sets because only one following picture
can be waiting while the preceding draw finishes. This costs another
1,382,400 bytes plus driver overhead for 720p. A repaint reuses the
current textures. The driver can still serialize its own work.

In the guest the renderer can accept the next upload after returning
from a swap, before it offers the completed picture for display.
We tested this scheduling change independently of the texture count.

The screen gives priority to a completed picture. If the next
picture arrives first it can start **one upload** with matching
dimensions, color and aspect. It waits for the upload reply before
releasing the source and follows the original rotation before
starting another draw. No other picture can pass a seek or a clear.

| 720p60, ten seconds in the emulator | Normal | Earlier upload | Second texture set | Both |
| --- | ---: | ---: | ---: | ---: |
| Distinct picture numbers, plain | 491 | 497 | 523 | 592 |
| Distinct numbers, changing controls | 369 | 393 | 382 | 468 |
| Mean upload time, plain (ms) | 3.25 | 6.65 | 2.36 | 2.47 |
| Mean upload time, changing controls (ms) | 3.82 | 6.19 | 2.65 | 2.51 |

The first comparison used four fresh guests, the second four more
in reverse order. Each ran once on the original 1080p output. Host
CPU pressure varied between 22% and 30%. In the combined trial
every second of the plain source contributed 58–60 pictures. With
large translucent controls changing twice a second the longest hold
rose from two refreshes to four. The results support testing both
changes together. The real TV has run neither.

All eight runs reached the last picture and ten speaker cues. A new
check also looks inside the steady part of each beep. It rejected
a 120 ms interruption that still passed the count of ten. The
checks measure the virtual speaker signal before amplification.

#### Checking that one picture arrived intact

On December 27 we repeated the one-window comparison at similar
host CPU pressure (6.2% and 6.1%). We checked the latched composite,
including its picture number, at 1080p. We sampled 32 rows across four
quadrants and excluded the browser marker. A control that waited after
each swap showed 577 distinct pictures. With two texture sets and
earlier uploads the mixer saw 594. All 571 shared numbers matched in
the sampled pixels. In the combined run the longest stretch with one
new number per refresh lasted 441 intervals. The longest hold was two
refreshes. The other 29 numbers cannot be compared between runs.

A second, separately encoded movie carried the frame number in each
of the three I420 components at both the top and bottom of the picture.
All six readings agreed with the centre on all 592 trial and 580
control pictures. The test also checked that each buffer followed its
predecessor and matched each draw with an observed latch. Both movies
ended on number 600 with ten speaker cues. Missing frames still count
against delivery. Neither sampling scheme checks every output pixel.

The working Cast renderer uses two sets only for successive full-page
720p uploads. One set also handles other sizes. Three names per set
keep Y, Cb and Cr together. The browser continues to use its own
texture. Twenty full 1080p software GLES draws matched the single-set
control exactly through resizes, repeats, page changes and clears.
The Web window launcher, adapter and renderer were byte-identical in
matched ARM builds.

#### When the display stops answering

A separate test held a display request open while the movie sender
closed and a new browser page arrived. The previous screen helper
would try to show the page after the two-second wait expired, even
though the first request might still be using the display. The helper
now measures the deadline from submission. A missing completion or
reported timeout stops the listener before it can submit another page.
A completed ordinary error still permits the browser to take over.
Host tests used a gated callback and verified that even a delayed
success after timeout cannot restart submissions.

### Scanning control pages in groups

On December 27 we repeated a 720p60 control-page test on the
original 1080p window. The worker can check sixteen alpha values at
a time as it looks for visible content. It still has to read each
page and locate both ends of every visible row.

At equal reported host CPU pressure (19.8%), a large translucent
overlay changing twice per second took 3.67 ms per scan with the
original loop and 1.50 ms with groups. Both uploaded 110,991,360
bytes. The mixer saw 395 and 367 distinct pictures out of 600.
When only small markers changed, groups reduced scan time in both
pairs, but one pair gained 28 pictures and the other lost 31.
The worker was already off the presentation thread. We left the
original loop in place because the cheaper scan showed no consistent
benefit to playback.

### Measuring picture lag against the speaker

The numbered clip gives us a second way to check late pictures.
For each half second from second one to nine, we compare the
source time of newly latched pictures with the time of the virtual
speaker cues. We keep the initial offset separate. A positive
value means the picture is behind the sound.

In one busy run of the original row comparison the median lag
rose from 86.6 to 454.4 ms. Of the 367.8 ms rise, 366.7 ms came
from picture numbers advancing more slowly than the mixer.
The speaker sample count relative to the mixer accounted for
0.8 ms and cue interpolation for 0.3 ms. The player independently
reported 479 ms of lag at drain. It decoded all 600 pictures and
sent only 369. This run shows why a fixed audio offset cannot fix
a sustained video backlog. It cannot establish the cause of a
particular stutter on the TV.

### Which clock applies to a newly submitted picture?

The decoder can finish a packet while a clock report or a pause
is waiting on the base connection. The player used to submit the
next packet first. With a 55 ms old clock it could miss evidence
that a dense stream was already late. If the clock was still fresh
but a hold had arrived, it could request a skip after playback
had stopped advancing.

The player now reads its normal bounded batch of replies before
submitting a picture. This applies to a queued packet as well as
one read directly from the receiver. Controls keep their original
priority. A new start cancels the previous deadline, the first
sound packet still arms a deadline, and a failed stream cannot
submit its waiting picture or stop twice.

Tests used six H.264 pictures with a disposable sixth picture.
A new clock showing the stream was late now yields five decoded
pictures. A hold, an unchanged time or silence yields six. We
also compared the output in four isolated guests. All 497 common
numbers matched in the sampled rows. Top and bottom Y, Cb and Cr
agreed for each of the 538 and 591 latches in the separate tagged
movies. The runs had different host loads, so the counts alone
cannot measure the scheduling change.

#### Checking the virtual display counters

The virtual board publishes the stride, address, switch generation
and mixer boundary in separate writes. A read spanning a switch
can attach the next buffer to the previous generation. The test
reader now brackets the sample, checks the active descriptor
twice and accounts for a picture held across a boundary. If an
unexpected slot remains across the next edge, the trial fails
for wrong order. If the generation changes first, the observation
is incomplete and the trial still fails. Neither case permits
credit for a frame whose number we did not see.

### Output windows, controls and an independent frame count

On the pinned December 27 emulator we kept the early upload, two
texture sets and native movie window together in a separate trial.
This trial also had the 30 MiB decoded picture pool and the repeated
right-edge optimization. The working receiver still uses the smaller
packed transfer. None of these results came from the TV.

| 720p60, ten seconds | New numbers at mixer | Longest hold in refreshes | Mean draw (ms) | Host CPU pressure |
| --- | ---: | ---: | ---: | ---: |
| Independent color markers | 600 | 2 | 8.71 | 1.5% |
| Eighteen marker states | 595 | 2 | 11.29 | 2.5% |
| Twenty translucent tints | 567 | 3 | 13.09 | 3.9% |

All 600 independent numbers agreed in the top and bottom of all
three components. Of 599 intervals, 597 took one refresh and two
took two refreshes. The panel sampler saw 530 different numbers, 439 of them
behind a visible marker. All three movies reached the last numbered picture and all
ten cues with zero lost speaker samples. The changing controls also
appeared in order.

The tagged movie used its own encoding. It cannot serve as the
timing control for the other two. It does show why an average rate
or a count at one stage alone is insufficient. The virtual speaker
clock minus picture time at the mixer moved from −27.3 to −26.1 ms
between the first and last half-second windows inside seconds 1–9.
The speaker delay line was 44.99–45.00 ms. Neither observation
establishes a physical lip-sync correction.

#### Separating upload timing from texture reuse

To compare the same source bytes, four variants used the original
numbered 720p60 movie, a native output window and the larger decoder
pool. All four used the same whole-row updates. The plain runs went
in table order and the controls runs in reverse. Each controls run
repainted a large translucent region twice a second. There were 600
source frames per run.

| Upload strategy | Plain movie, distinct pictures | With controls | Longest hold with controls, refreshes |
| --- | ---: | ---: | ---: |
| After the previous flip, one texture set | 581 | 405 | 7 |
| Earlier, one set | 592 | 396 | 8 |
| Earlier, two sets | 597 | 475 | 6 |
| After the previous flip, two sets | 570 | 477 | 5 |

All twenty control states and all ten sound cues arrived in each
controls run. The two-set renderer could upload into a different
texture from the one being sampled. The early upload still had
about 2.05 ms left to wait per early picture in the one-set controls
run and 0.27 ms with two sets. Neither change on its own consistently
improved both workloads. CPU contention varied across the runs.
The counts describe this virtual board only.

#### Checking fractional frame rates

A separate test kept the small packed transfer and tried a native
720p movie window with two texture sets. Each movie used its own
numbered frames and 10.010 s of stereo audio. We checked the last
number and compared the mixer edges against the original timestamps.

| Source rate | Distinct numbers | Adjacent pairs one refresh apart | Two | Three | Four or more |
| --- | ---: | ---: | ---: | ---: | ---: |
| 24000/1001 | 240/240 | 5 | 117 | 113 | 4 |
| 30000/1001 | 300/300 | 45 | 212 | 42 | 0 |
| 60000/1001 | 596/600 | 587 | 4 | 0 | 0 |

The table excludes jumps in the source numbers and browser-only
redraws. All three runs reached the last picture with no missed
mixer observations or lost speaker samples. At 59.94 fps the
player discarded four older pictures after decoding them. At
29.97 fps it delivered every picture, yet 45 pairs were one refresh
apart. Roughly two refreshes per picture are expected there. Timing
against the speaker and the mixer moved together within 1.4 ms
between the two sample windows. This does not measure panel latency
or justify a fixed lip-sync adjustment.

#### Telling a late submission from a missed refresh

[Android's frame pacing guide](https://developer.android.com/games/sdk/frame-pacing)
separates the presentation timestamp from the synchronization that
keeps a producer from getting too far ahead of a display. The
[mpv timing modes](https://mpv.io/manual/stable/#options-video-sync)
describe what a display-driven clock needs from the output driver.
The Cast compositor on this set has a completion callback and one
outstanding display exchange. Neither supplies a verified timestamp
for the physical panel. Keep the measured media clock in charge.

For a 29.97 fps movie, count short and long gaps separately at three
points. Compare the deadline the player supplied, the start of the
exchange call and its return. Keep pictures without a deadline in a
separate count. Look for a shortened preparation interval after a
late clock reading and a delayed call after a timely draw. A gap that
appears only in the driver's return times still needs an independent
mixer observation. At 23.976 fps a three-refresh hold is normal, so a
29.97 fps threshold cannot serve both rates.

#### What happens after picture selection

One disconnected 29.97 fps run recorded the time requested for
each of 300 pictures, entry into the display call, its return, and
the first mixer latch of each number. The renderer used a packed
input and a native 720p output. The table counts intervals below
25 ms or above 42 ms, roughly half a refresh either side of the
expected 33.37 ms. The mixer row counts one or at least three
refreshes. Each row covers the same 299 pairs and excludes a redraw.

| Point measured | Short | Long |
| --- | ---: | ---: |
| Requested time | 0 | 0 |
| Start of display call | 3 | 1 |
| Return from display call | 8 | 6 |
| First latch at mixer | 8 | 6 |

Of 303 gaps in reports of the media clock, nine exceeded 40 ms and
none exceeded 50 ms. Waiting for another clock report shortened the
preparation time on six offers. The screen was already past its
target after preparation on 38 pictures, including six of the
eight pictures immediately before a short return interval.
Host CPU pressure was 2.3%. This narrows the problem to the work
between selecting and showing a picture in this run. The display
call can include a wait for a refresh and time off CPU. Its return
alone cannot identify which took longer.

A host trial let widely spaced pictures start up to 8.333 ms earlier
while retaining the same target on an unchanged clock. In a model
with a 22 ms draw every fifth picture and a 12 ms draw otherwise,
the mean number of short intervals across 120 starting phases fell
from 19.10 to 0.25 with clock reports 30 ms apart. Constant drawing
costs of 0, 12 or 16 ms showed no improvement. These are synthetic
timings.

**Do not release the earlier offer.** A socket test found an extra
old picture waiting when a pause, seek or stop arrived between the two
offer times. A fresh clock report can also change the desired time.
Keep the final picture choice open until the normal deadline. Test
whether just preparing the pixels ahead of that choice saves time.

#### Keeping a rejected picture off screen

In the isolated native window test a failed page exchange could
leave a previously valid page available to show. A failed show
could also leave a cached size for an uncertain display state.
Three tests reproduced those cases. The corrected test renderer
invalidates the page or the saved geometry on failure and still
answers the browser. The emulator checked a packaged update and
its reverse with the paired virtual remote. Both the local HTTP
source and an isolated virtual cable delivered all 300 pictures
to the screen helper, five cues at each frequency and zero lost
speaker samples. The sender restored volume and verified it after
reconnecting. The local page started the movie in both tests.
This renderer remains separate from the installed release.

## The page and the decoder change size at different times

Compare three six-second H.264 parts at 24 fps. Keep the same
timestamps, new headers and discontinuities. The control stays
1920 × 856. The other film starts at 1280 × 570, switches to
1920 × 856 for its middle part and returns to 1280 × 570.
There are 432 pictures. For the last case add a track of digital
silence, checked sample by sample. Read the log only after each
film. No licensed media or listening is needed for this test.

| TV release | Part sizes and tracks | Taken / decoded / shown / omitted | Calls to place the picture, ms |
| --- | --- | --- | --- |
| `8debfe12f36f` | Same, video | 432 / 432 / 432 / 0 | 15.087 |
| `8debfe12f36f` | Change, video | 432 / 432 / 430 / 0 | 12.039, 50.144, 325.715, 335.056 |
| `8debfe12f36f` | Change, silent AAC | 432 / 432 / 430 / 0 | 41.373, 315.277, 333.180 |
| `1e5b2454a487` | Change, video | 432 / 432 / 430 / 0 | 14.971, 28.270, 323.636 |
| `1e5b2454a487` | Change, silent AAC | 432 / 432 / 424 / 6 | 13.085, 53.686 |
| `eb5d6195f17a` | Change, video | 432 / 432 / 430 / 0 | 20.283 |
| `eb5d6195f17a` | Change, silent AAC | 432 / 432 / 430 / 0 | None |

Both size changes were visible immediately by the processor's
report. No clock wait or Base skip was logged. Two pictures are
unaccounted for on each changing-size run, separate from the six
omissions on the first revision with silent AAC. That run still had
zero omitted at 1,002 and 3,023 ms. The counters cannot establish
what was visible on the panel.

The first change retained the last output rectangle when every
edge was within two pixels. The receiver gave a top of 112.5,
rounded to 113, and heights of 855, 857 and 855. It changed the
height about 0.8 s before the decoder changed size. The taller
rectangle ends at 970, three pixels from the old fitted edge of
967. Base can therefore move the picture twice across one change.

Compare each page request to the last accepted page rectangle
before comparing it to the fit. Measure from the retained position
so that several small steps can still produce a real move. Keep
the latest request for any change of shape. HDMI placement remains
exact. The recorded sequence failed a unit test before this fix.

On the TV with `eb5d6195f17a`, the page still changed its request
927 to 1,031 ms before each change of decoder size. The processor
kept the same placement throughout all four switches. Even the
second film could reuse it. The six reported omissions did not
recur. There were also no omissions during two placement calls
of over 300 ms on the original release, so their cause is still
open. Keep the clock running across these size changes.

### Which size is on screen before a seek

Keep the same resolution changes and use video alone on
`eb5d6195f17a`. Ask once for the position on each side of the
jump and read the log after FINISHED. These two runs used new
encodes of the same test pattern, lengths and timestamps.

| Jump | Position before | Playing after | Placement at seek | Taken / decoded / shown / omitted after |
| --- | ---: | ---: | ---: | --- |
| Back to 2 s | 8.584 s | 2.319 s | None | 384 / 384 / 382 / 0 |
| Forward to 8 s | 2.792 s | 8.319 s | 174.594 ms | 240 / 240 / 239 / 0 |

In the first case the higher resolution had kept the position
from the low opening. Seeking back simply asked for that position
again. In the second, the first high picture arrived on the other
side of the seek. Base created a new movie and forgot the old
position. Keep the last frame rectangle once in the player across
movie changes, still using the two-pixel limit. A genuine aspect
change must still take its new position. Compare the forward jump
with the same files and undo the change if real moves are lost.

### The return from the higher resolution

The same forward jump on `ef73e1adf61a` went from 2.761 s to
8 s. The PC verified every playlist, header and segment against
the control. The only placement until the return was at startup
(26.810 ms). Playback resumed at 8.289 s. At 3.029 s into the new
timeline, 72 pictures were shown and zero marked omitted. The
final report gave 240 decoded, 234 shown and five omitted.
No Base skip or clock-wait message. The extra raw count of two
at the start of the new timeline is excluded from shown.

The page changed back to 855 rows. About 853 ms later another
placement finished in 10.858 ms, 280 ms before the processor
reported the smaller picture. The new movie had accepted the
857-row rectangle as the ordinary fit. After a change back to
the smaller size, the old rectangle could appear to be a request
for a stretch. A test reproduced the lower edge moving from 967
to 970. Remember whether the accepted rectangle meant the usual
fit. Test both orders of page and size change, and a deliberate
move to part of the screen.

### Timing a gap between pictures

The optional `avc-timestamps` feature is for private comparisons.
Set `LUMO_AVC_TIMESTAMPS=1` only for a Base update. Record the
first twelve gaps per H.264 stream and count any further gaps.
Read the decoder's existing record on the usual movie turns.
Print only at the end. Times start again at each seek.

Record both elapsed time between different pictures and the
longest interval between checks, including checks when nothing
changed. In a host test two gaps of 250 ms had maximum intervals
of 10 and 230 ms respectively. The latter leaves most of the
interval unobserved. A long gap in film timestamps without an
explicit omission is a lead for a constant-rate film. Mixed
rates, unsampled pictures and counter rounding need separate
interpretation. All readings concern decoder handoff. Panel
appearance and any measurement cost remain separate checks.

### A single placement through the seek and return

On `b23a9ba462ec` the TV ran the same thirteen files as the two
previous forward jumps. Playback went from 2.836 s to 8.320 s.
Only the opening needed a new placement (19.621 ms). On the return
the page asked for 855 rows 823 ms before the processor reported
1280 × 570 again. No cover, clock wait or Base skip was reported.
Read the timing report after FINISHED.

| Forward jump to 8 s | At jump | At return | Decoded / shown / left out after jump |
| --- | ---: | ---: | --- |
| `eb5d6195f17a` | 174.594 ms | None | 240 / 239 / 0 |
| `ef73e1adf61a` | None | 10.858 ms | 240 / 234 / 5 |
| `b23a9ba462ec` | None | None | 240 / 239 / 0 |

There were 235 distinct samples after the jump and no reversal.
The one count difference spans the return to the lower resolution.
From 11.958 s to 12.083 s of the film the record advanced by two
pictures in three picture periods. It reported zero omissions
and the last picture 2 ms early. Between the two different
records 134.028 ms passed. Base went at most 40.956 ms between
checks in that interval. A single 134 ms pause in the reader
would be inconsistent with that observation.

Keep the geometry change. The five explicit omissions did not
recur, and the report cannot establish why they occurred on the
earlier build. Keep the clock running through a same-rate change
of size. These counts tell us nothing about the sound or what
a viewer saw. Leave timing off in the next normal build.
