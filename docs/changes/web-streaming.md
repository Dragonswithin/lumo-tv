# Direct files and segmented video in the Web Engine

**December 27, 2026, disconnected M60 guests**

The [Web graphics comparison](web-graphics.md) feeds the GPU
software-decoded H.264. These checks change how the same player gets
its data. They use generated media, a disposable controller and the
[clocked guest builds](../../web/media/README.md). The installed viewer
and the two prepared updates exclude playback. Neither account storage
nor an external network was available.

## Why a file stalled after a few pictures

The Blob control first read the whole generated clip. It reached 74
exchanges in about three seconds. A direct app URL exposed a different
startup sequence. A timing trace showed the public audio sink offset
changing from −250 ms to zero near the twelfth packet. The TV worker
then ran out of audio. In different runs the pipeline delivered just
4 to 13 audio packets. Declaring a 250 ms render delay also delayed
the other stream. The first packet was the last one delivered.

The [clocked sinks](../../web/media/sink/lumomedia.c) now schedule both
ends of the handoff through
[GstBaseSink.get_times](https://gstreamer.freedesktop.org/documentation/base/gstbasesink.html).
They hand audio to Base up to 250 ms ahead and video up to the selected
presentation lead. These tests used 24 ms. Handoff times stay inside
the segment. The original buffer and timestamps, the TV's measured
clock and the worker's queue limits stay unchanged. Advancing only the
start left a race with the final handoff. GStreamer also uses the end
when [synchronizing EOS](https://github.com/GStreamer/gstreamer/blob/1.28.10/subprojects/gstreamer/libs/gst/base/gstbasesink.c).

The [host test](../../web/media/sink/test_clock.py) deliberately resets the
public offset during playback. With the old sink, the queued audio ended
at 277,333 µs before the next simulated demand near 287,000 µs. The
new direct and wrapped playback tests each kept at least 234 ms in
hand during the steady part of this run.

## Seeking in a four-minute file

The [direct test page](../../web/media/range/index.html) opens a
3,252,160-byte MP4 through the existing app scheme. The
[fixture handler](../../web/media/range/asset.h) maps only that local
file read-only. It supports a whole response, a single byte range or a
rejection. The parser rejects multiple ranges, invalid numbers and
arithmetic overflow. The ordinary viewer has no such media handler.

Start the film, jump to 3 min 3 s, return to 24 s and jump forward
to 3 min 56 s. The visible numbers repeat every 12 seconds. Check the
target numbers 72, 0 and 192, the page's three seek confirmations,
natural end at 287 and independent left/right cues on both outputs.
[WebKit can restart a request before a user seek](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/WebKitWebSourceGStreamer.cpp).
Count partial responses separately from key presses.

| M60 build | Visible pictures / exchanges | Speaker median | Optical median |
| --- | ---: | ---: | ---: |
| `b4d9a871fe406118`, combined layers | 247 / 247 | −2.8 ms | −8.85 ms |
| `7d0915080d30a8e3`, 720p movie under 1080p controls | 246 / 246 | +10 ms | −2.2 ms |

Both runs matched ten of ten cues at each tap. Positive offsets mean
the cue followed its flash. The second run saw eight partial responses.
These runs confirm seeking across configurations. They change more than
one variable and cannot compare the speed of the two renderers.

## Litefin direct play and resume

On M60 build `721563b79e095835` the offline Litefin 2.12.0 player
received the direct URL of the same 163,987-byte clip as the Blob
control. The first whole request succeeded, then Litefin reported an
unsupported source before the first frame. A temporary trace in the
isolated player showed that GStreamer could not create a download file
in the worker's absent `/var/tmp` directory.

[WPE WebKit 2.54.6](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp)
offers `WPE_SHELL_DISABLE_MEDIA_DISK_CACHE=1`. With that option alone
in the direct-file build, the player can request a later byte range.
The directory stays absent. No writable media cache or extra mount
is needed.

Back left picture 97. OK on the same title resumed at 96. The second
open included a partial read from byte 53,828. The player reached
287 and reported a natural end. All 290 exchanges appeared on the
virtual panel including the short overlap. Both taps matched all
12 cues. The median speaker and optical offsets were −2.2 and −9.3 ms.
Exit returned to HDMI with no Web workers left.

## One file over HTTPS

Using the same guest model, compare the direct file above with
[one HTTPS endpoint](../../web/media/loopback/README.md). Only the
generated movie moved out of the mock app. The library requests and
title details still use local answers. The guest remained disconnected.
The issuer, leaf key, server, app and player were disposable.

The first attempt closed before the first page. The launcher had
created a new network namespace. Our helper expected only loopback
and rejected the kernel's unconfigured `sit0` link. The helper now
permits that exact link record while it is down and has no address.
Only loopback can have an address. A separate host check rejects an
active tunnel, a different link type or another interface.

The guest starts at the Unix epoch. We gave the test issuer and
leaf a validity period within January 1, 1970. The guest's clock
and WebKit's certificate verification stayed unchanged. Two fresh
guests used the same Litefin 2.12.0 app, 24 ms lead, 720p movie
window, 1080p controls and [shared picture path](web-graphics.md#sharing-the-final-picture-buffer).

* With an unrelated issuer, the helper saw a connection. Litefin
  received a media error before the first frame. There was no GET
  response, movie layer exchange or cue at either tap. The app
  stayed open until Exit.
* With the matching issuer, WebKit requested the complete 163,987-byte
  file once per open. The second open also requested a nonzero range.
  The server returned 206 with 110,159 bytes starting at 53,828.
  Back left frame 97 and OK resumed at 96. The first trial under
  contention showed 289 of 290 exchanges. In the automated repeat all
  290 appeared, ending at 287 with a clean browser end event. All
  12 cues matched each tap. The median speaker and optical offsets
  were +10.65 ms and −3.95 ms.

Both checks returned to the original input and closed the helper and
all Web workers. A partial request does not establish bandwidth
savings on this small file. The player also made two full requests.

### Interrupting the transfer

The [test server](../../web/media/loopback/server.rs) has two one-shot
delays. It can deliver the first two seconds and hold the rest for four,
or deliver five seconds and hold the rest for six. Neither the page nor
the sinks receive that schedule. The original eight-second request
deadline still applies.

The original direct player exhausted its startup allowance in the
first case. We then selected [playbin3 in WPE 2.54.6](<https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp#L3593-L3608>).
Even a steady transfer failed. WebKit's
[automatic preload](<https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp#L2801-L2860>) can request a
[download buffer](https://gstreamer.freedesktop.org/documentation/playback/urisourcebin.html#urisourcebin:download)
despite the WebKit disk cache switch. GStreamer could not open its
temporary file in the missing `/var/tmp` directory. Using a writable
directory inside that one guest let this 164 kB clip finish. The
per-file limit and the memory cost make that a poor long-movie test.

The separate [stream fixture](../../web/media/loopback/stream.h) instead
observes [new pipeline elements](https://gstreamer.freedesktop.org/documentation/gstreamer/gstbin.html#GstBin::deep-element-added).
For the exact loopback clip in playbin3 it turns off downloading to a
file and keeps ordinary buffering enabled. The private plugin has
no download path of its own. File, network and certificate rules stay
unchanged. This tests one pipeline and one generated URL. It cannot
establish memory use during a feature film.

On M60 engine `721563b79e095835` the four-second interruption delayed
the first picture until the transfer resumed. All 288 numbered
pictures appeared in order with 12 matching cues on each tap. The
six-second interruption allowed playback to start first. Both tracks
paused at 59 delivered pictures, with 58 still visible. The original
video sink then skipped straight to 60. One run continued with
287 exchanges and one unmatched cue on each tap. In another the
visit closed just after 60.

### The first frame after a pause

The clock can release up to 50 ms on resume to let the first new
picture reach the display before audio starts. At 24 fps each picture
lasts 41.67 ms. Two can be due at once. A trace of the fragmented
movie showed the second replacing the first while Base prepared its
sound route. The discarded picture had already been decoded.

The [clocked video sink](../../web/media/sink/lumomedia.c) now waits
for one clock tick after handing over the first resumed picture if
the next is already due. One tick means a microsecond of progress
reported over the existing audio channel. We first tried moving the
deadline in `get_times`. [GstBaseSink](https://github.com/GStreamer/gstreamer/blob/1.28.10/subprojects/gstreamer/libs/gst/base/gstbasesink.c)
can keep that deadline across another pause. The current wait uses
[the sink's interruptible clock](https://gstreamer.freedesktop.org/documentation/base/gstbasesink.html#gst_base_sink_wait_clock)
in `render`. A second pause can release a previously due successor
on the next play. A seek or stop discards it. No extra clock advance
is granted. An empty pause or seek also retires the unused picture
number reserved by the previous request. The TV still requires an
actual display exchange before enabling audio.

In the matched HTTPS trial the first timing fix exchanged all 288
pictures and the panel observed 285, including 58, 59 and 60. The
interruptible version showed 288 of 288 with 576 GPU passes and no
rejections. The amplifier remained muted for 2.92 seconds while the
two tracks waited and restarted. The cue at 60 arrived 2.2 ms after
the flash on the speaker tap and 33.7 ms after it on optical. All 12
cues matched on both taps. Host scheduling varied between runs.

The [controlled-clock check](../../web/media/sink/test_resume.py)
drives the compiled sink through both due frames. In 40 repetitions
of each of five cases, the wait advanced exactly one tick, survived
another pause or ended on a flushing seek or shutdown as requested.
Separate changes that removed the wait, lost the second pause or
ignored a flush each failed the check.

### Repeating the interruption with the integrated guest

On `721563b79e095835` the generated Litefin visit used the four
shared picture slots, a 720p movie under 1080p controls, a 24 ms
video lead and the measured PCM clock. Each row started on a fresh
M60 card. Offsets are medians relative to the matching panel flash.
A positive number means the audio tap observed the cue later.

| Interruption | Numbered pictures on the panel | Matched cues per output | Speaker / optical ms |
| --- | ---: | ---: | ---: |
| 4 s before playback | 288 of 288 | 12 | +6.7 / −6.8 |
| 6 s during transfer | 288 of 288 | 12 | +3.85 / −6.0 |

In the first case the server resumed after 4,005 ms, before any
visible movie picture. In the second case the client had enough
buffered data to continue playing for part of the hold. Both tracks
then paused. Picture 58 stayed on screen for 2,836 ms. The next
picture was 59, then 60 followed 273 ms later. Its cue was 1.8 ms
early at the speaker tap and 38 ms late on optical. Preserving all
the numbers still leaves a visible pause as the route restarts.

In a separate run Exit during the hold left 58 as the last number.
Both taps had two cues. No new movie appeared after the scheduled
release. A raw speaker check initially failed. The virtual amplifier
remained muted and optical stayed at zero, but samples before the
amplifier reached three counts out of 32,768 after the speaker delay
changed back from 960 to 2,160 stereo pairs. Leaving the title page
without playing the movie gave zero on both taps. Keep the raw
observation separate from the amplifier state. The cause of the
residual and audibility on hardware are unverified. On a repeat the
same three-count peak was already present during a quiet interval
before the hold. The HDMI delay returned 122 ms after Exit and the
first subsequent nonzero speaker block arrived 199 ms after Exit.
The movie route stayed silent. The amplifier was muted throughout
the observation and neither decoder restarted.

## Media Source Extensions

The [fixture builder](../../web/media/mse/build.py) remuxes the same
pictures and presented AAC packets into a 164,642-byte fragmented MP4.
It drops the negative-time encoder primer. The generated audio and video
decode to the same bytes as the reference. The [page](../../web/media/mse/index.html)
uses the [W3C MP4 byte stream layout](https://www.w3.org/TR/mse-byte-stream-format-isobmff/).
It appends initialization and two one-second fragments, then waits for
the player's clock to advance before supplying the remaining ten. The
test data is already local. This does not measure network delivery or
adaptive bitrate selection.

The first run displayed all 288 pictures and all 12 cues on each output,
yet the app closed without an ended event. The decoder delivered
576,512 stereo pairs including 512 silent pairs beyond the file's
12-second timeline. It then sent an unflagged
[GAP](https://gstreamer.freedesktop.org/documentation/gstreamer/gstevent.html#gst_event_new_gap)
with no duration at 12,010,666,666 ns. The measured clock has whole
microseconds. Its last allowable report stopped 666 ns short of that
boundary. The gap blocked the real audio EOS. The worker correctly
rejected the next timer read past submitted audio without an end marker.
A host playbin3 control reproduced this with the file alone.

The clocked PCM sink accepts the durationless marker only at the
exact next running time after a delivered buffer on a playing stream.
It sends no data, guesses no duration and still requires real EOS.
Bounded gaps, missing data, other positions and video keep the original
behavior. The worker's rejection and the timestamps remain unchanged.

With the same 720p movie window the corrected guest completed 288
video and 563 audio buffers, received both track ends and then
the browser's ended event. The app stayed open. The GPU made 576
passes with no rejections, one conversion and one enlargement per
picture. The virtual panel observed 285 of the 288 exchanges. All
12 cues matched at each tap, with medians of +3.2 and −5.9 ms for
speaker and optical. No worker survived Exit.

### Supplying a late fragment

The [GStreamer buffering guide](https://gstreamer.freedesktop.org/documentation/application-development/advanced/buffering.html)
recommends pausing a non-live pipeline during a refill. In this version
of [WPE WebKit](<https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/mse/MediaPlayerPrivateGStreamerMSE.cpp#L483-L508>)
the MSE pipeline follows the media element's readiness. Its
[future-data test](<https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/MediaSourcePrivate.cpp#L41-L79>)
can accept any positive amount of contiguous time during playback. The
TV can exhaust queued audio before that state changes.

We held back the fourth one-second fragment until 1.2 seconds after
the first three would have ended at normal speed. In the unmodified
page the panel reached picture 70 and the sound route shut down.
Neither track had reported a pause. A forced early pause recovered all
288 pictures. The test page then made that decision from the
[buffered ranges](https://developer.mozilla.org/en-US/docs/Web/API/HTMLMediaElement/buffered)
alone, without the injector's delivery time.

The [monitor](../../web/media/mse/buffer.js) reserves one fragment
while more are expected. It requests a pause below a second and
resumes at 1.8 seconds or at a continuous known tail. It ignores
ranges across gaps and wakes on append or on a 100 ms timer independent
of the playhead. Eight seconds without recovery ends this attempt.
A user pause cancels the request and the timeout. A late reply cannot
restart it. These are test thresholds for this clip.

| M60 guest, engine `721563b79e095835` | Observation |
| --- | --- |
| No delay with monitor | 288 of 288 visible, 12 cues on each output |
| Delayed fourth fragment | Held 50 with a muted amplifier, then showed 51 through 287. All numbers and 12 cues on each output matched. |
| OK while waiting | A refill left picture 50 and the amplifier muted. A second OK completed all 288 pictures. Another run missed the first picture after 49. |
| Exit while waiting | Last picture 51, two cues at each output. No late restart. |
| No fourth fragment | Held 49, timed out, released both tracks and the movie layer. Exit closed the error page. |

The first timeout check incorrectly expected the whole app to quit.
The ordinary error message withdrew the picture and muted the route,
but both paused decoders remained allocated. The page now removes
the source and [resets the media element](https://developer.mozilla.org/en-US/docs/Web/API/HTMLMediaElement/load).
The repeat required the MediaSource close event, two separate STOP
records, an operable page and no new cue. Exit restored the original
input and stopped all workers. The test does not grant playback based
on any script event. These changes apply only to the generated page.

## Back during a pending Play

A host regression found that an unused OK could survive Back. A
late PLAYING record could then consume the original request. The
[guest visit](../../web/media/visit/timeline.rs) now drops that
request on Back or whenever a system menu covers the page. Host
tests start with both tracks paused and a video preroll, vary which
track starts first, and require a new OK followed by a matching
display exchange before sound is playable. Once playback has started,
Back can still dismiss the publisher's controls.

The first PLAYING consumes OK even when the second track has yet to
start. A second [host regression](../../web/media/visit/tests.rs)
pressed Back at four points, with audio first and video first. It
tried immediately after PLAYING, after both tracks provided a start
and audio was queued, after creating a muted job and after staging
the first picture. In all eight cases a later simulated exchange
could still release audio to the worker. The guest Base now interrupts
the pending start at Back and discards queued data until the streams
stop. The tests require another Play and a new display grant. Back
during an established pause or seek can still hide controls. These
checks observed queue behavior on the host, without a sound device.

An offered GPU slot can arrive after the start is cancelled. Hiding
only the next sample in the reader is too late for that offer. The
[guest controller](../../web/media/visit/inject.py) marks the cancelled
visit when Back is queued and withholds movie frames from the display
worker. An ordinary return page is still eligible. The two-layer
[regression](../../web/gpu/tests/gst/planes/check-pages.rs) started
drawing before Back and offered a slot afterwards. It had to be
skipped. A second job, an overlay and a skipped paint could not
advance the displayed count. The return page and a fresh Play worked
on the same visit. Without that check the late slot was shown.

After a paused seek there may be no live sound job, even though a
picture has already been shown. A separate regression failed to
return to browsing in this interval. Back now follows the state of
the displayed player across a seek. This keeps the usual control
dismissal available and accepts a subsequent pair of track stops.

In a disconnected 1080p Litefin guest the generated library delayed
its first playback response by 2.5 seconds. Back from Details during
prefetch returned to the identical poster selection. In a second
visit Back during loading returned to the identical Details page.
Both waits lasted 4.2 seconds. Neither visit delivered a track,
movie picture, sound cue or grant while waiting. A new Play began at
picture zero, with two correct cues on each tap before Exit. The
publisher cancelled the old load in these visits. Only the host
regression supplied a late PLAYING record.

A later run under load captured a blank page between the shelf and
Details at the same fixed delay. In that case the early OK produced
no player start event. Returning to Details alone cannot establish
cancellation. Require evidence of player entry and withdrawal for the
loading case and check the settled title separately.

The stricter test binds the package digest to the disposable controller
and compares the settled shelf and Details images without the clock.
Back at 1,346 ms during prefetch restored the shelf. On a separate
card Back at 2,467 ms during Play restored Details. The second case
required the player entry event before Back and dismissal before any
decoded frame. After waiting beyond the original 2.5 s response,
the next Play showed all 288 numbers with all 12 cues on each output.
One earlier visit missed a panel observation despite 288 exchanges.

## Back during an HTTPS hold

On the same disconnected M60 model, the helper sent 73,217 bytes
and paused for up to six seconds. The last complete picture was 58.
After the amplifier closed, Back once had to dismiss the player and
stop both tracks. The test remained on Details beyond the scheduled
release time. A single OK then resumed the same title.

| Where Litefin obtained PlaybackInfo | Server saw close after | Visible before Back | Resumed | Matched cues per output |
| --- | ---: | --- | --- | ---: |
| Local mock | 4,151 ms | 0–58 | 58–287 | 12 |
| [Guest HTTPS POST](../../web/media/loopback/README.md#playbackinfo-before-the-movie) | 4,207 ms | 0–58 | 58–287 | 12 |

Both passing visits had 289 visible numbers. Picture 58 occurred
once on each side of the return to Details. Each decoder produced
one additional preroll picture before the seek flush. The partial
response began at byte 34,668 and continued for 129,319 bytes.
The second card completed three CORS preflights and three profile
POSTs on independent connections. With a different issuer the same
card tried two connections and reached neither preflight nor POST.
The movie layer stayed idle and both virtual outputs remained silent.
The server profile, title and clip are generated. No account, external
Jellyfin server or production streaming path participated.

Keep failures separate. One local control matched the 12 optical onsets
but failed the raw signal check. The cause remains unknown. Another
POST run had 289 exchanges and missed number 169 in the panel reader.
Neither is a complete pass. An earlier helper wrote one malformed
close marker while sharing the console with the browser. The helper
now writes each formatted timing record in a single buffer. A malformed
record still fails the check.

## Native subtitle timing

In a disconnected M60 guest on `721563b79e095835`, WebKit rendered
two [generated text cues](../../web/gpu/tests/gst/captions.js) above
the 720p GPU movie on the separate 1080p menu layer. The clip has 288
numbered pictures at 24 fps. The panel observer distinguishes the
yellow and cyan text from the corner markers and progress line.
It counts the first colored and first clear pictures independently.

| Change on the virtual panel | Due on picture | 125 ms controls timer | Send changed paint immediately |
| --- | ---: | ---: | ---: |
| Yellow appears | 24 | 34 | 30 |
| Yellow clears | 72 | 78 | 75 |
| Cyan appears | 156 | 162 | 161 |
| Cyan clears | 216 | 222 | 219 |

Only the [viewer](../../web/gpu/tests/gst/strips.h) changed. The
first run submitted 288 fresh frames and the observer read 287.
The immediate run read all 288, with 12 correct channel cues on
each audio output and no rejected GPU work. The remaining three
to six frames of lag equal 125–250 ms. The first yellow cue event
reached the viewer after it had received 28 pictures. The WebKit
paint and submission followed at count 31. The cue arrived late
even before the viewer sent the upper layer to Base.

In a separate pause and seek run, picture 42 held without another
movie exchange. Both jumps cleared the previous line. The new
color was present on each destination picture, 168 and 48. All
317 exchanges appeared on the panel. Both taps matched 13 cues.
After Exit the layer was restored, with no Web workers left.

### Seeking while the subtitle stays the same

With picture 42 paused, seeking to 48 initially left the picture
without its yellow line. The movie layer correctly discarded the old
controls on a segment change. The viewer compared the next subtitle
to a paint from the old segment and suppressed it. A second jump to
168 showed cyan because those pixels differed.

The [viewer](../../web/media/reader/view.h) now cancels pending old
paints and waits for the new picture before accepting a fresh paint.
It sends an identical subtitle once on that new segment. Repeats on
the same segment stay suppressed. A host check exercises immediate
and coalesced paints, including a pending timer across a seek.

The repeated paused sequence 42 → 48 → 168 → 48 held yellow, cyan
and yellow for at least 650 ms each. Each jump exchanged one movie
picture, without sound. In a complete visit the observer saw 285
of 285 movie exchanges and both taps matched all 12 cues through
resume and end. A separate run missed observation 121 despite 285
exchanges. Keep this separate from a failed submission. The color
can clear briefly while the new text is being painted.

### Checking the playback clock

WebKit's [media element](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/html/HTMLMediaElement.cpp#L5107-L5138)
checks active cues every 250 ms during playback. Its
[GStreamer backend](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/MediaPlayerPrivateGStreamer.cpp#L4136-L4149)
also checks pending tasks when a newly decoded video sample requests
a repaint. The separate video sink bypasses that repaint. The
[W3C timing note](https://www.w3.org/TR/media-timed-events/)
describes the precision limit of periodic updates.

In a private WebKit comparison the main loop woke near the target
time and asked the existing media scheduler whether its task was due.
It never changed the movie timestamps. The starting library matched
all four hashes in the platform receipt. Only the media scheduler
changed in the comparison. Both runs below showed all 288 pictures
and both audio channels matched all 12 cues.

| Library | Yellow on / off | Cyan on / off |
| --- | ---: | ---: |
| Due | 24 / 72 | 156 / 216 |
| Ordinary | 29 / 75 | 160 / 220 |
| Extra clock check | 30 / 73 | 160 / 217 |

The ends improved here. The starts stayed late. When no cue is
active the [next deadline](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/html/HTMLMediaElement.cpp#L2314-L2326)
starts out invalid. A valid media time and an invalid one compare as
[unordered](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WTF/wtf/MediaTime.cpp#L342-L354).
Taking the minimum with the invalid value first therefore leaves
the deadline invalid. Test choosing the next start explicitly in
that case. This comparison has no effect on the regular platform.

The ordinary viewer excludes these changes. These two cues fit the
bottom control area. No test here covers arbitrary cue locations,
downloaded subtitle files or real accounts.

## Limits and reversal

These trials exercised local direct reads, one loopback HTTPS origin
and one fixed set of H.264/AAC segments. An authenticated Jellyfin
server serving the movie, real buffering interruptions, switching
representations, subtitles, DRM, chip video
decode, UHD and HDR remain independent questions. The guest clock and
the host renderer cannot establish performance or audibility on the set.

Use one disposable guest per mode. Restore the input, check workers
and reference image, and remove the temporary app, observer, controller,
engine, Base and card together. The release viewer still disables
HTML media. No physical update is part of these checks.

## Web file ends and paused seeks on 7d82fd6c703e

On December 28 the M60-D1 ran the installed Web movie engine
(`e349537def3c`) and Film check. These are local video-only films.
There were no status requests during the movies. Each run restored
HDMI-5 and quiet. No one checked the panel.

After 288 pictures of 1080p24 the app accepted two Down keys and
OK and opened another decoder at 1920 × 800. All 192 pictures of
that title reached the display counter. During a movie those keys
would only pause it. This is evidence of **one** automatic return
to the list. An earlier intermittent failure still needs watching.
The guard counted one interrupt across this pair and stayed at
one through all three jumps.

| Jump on the same decoder | First part shown | Submitted after jump | Decoded | Reported shown | Reported skipped |
| --- | ---: | ---: | ---: | ---: | ---: |
| File paused at 12 s, back to 8 s | 288 | 96 | 96 | 98 | 0 |
| Media Source paused at 12 s, back to 8 s | 288 | 96 | 96 | 98 | 0 |
| File playing near the start, back to zero | 34 | 288 | 288 | 290 | 0 |

The fragmented and direct versions had identical AVC pictures.
The first timestamp differed by 83.33 ms. In both paused trials
the display signal returned within 0.63 s of the flush, well
before pressing OK to continue. The surplus was already present
at the first progress sample on all three jumps. The hardware
counter alone cannot establish how many different pictures
appeared. The page paint counter is separate from the video
layer and stayed still for most of each movie.

### The first pictures after resuming

Temporary Base `1066402c8e1d` kept six readings in memory and
wrote them at the next flush. It only read the existing shared
record. The direct file uses a 1000 ms clock origin and a 32 ms
lead. The first three pictures are due at 1032, 1073 and 1115 ms.

| Jump on the TV | Shown before new input | Shown before / after resume | First observed time / shown | End decoded / shown |
| --- | ---: | ---: | ---: | ---: |
| While playing to zero | 0 | 0 / 0 | 1073 ms / 4 | 288 / 290 |
| Paused from end to 8 s | 0 | 0 / 0 | 1115 ms / 5 | 96 / 98 |

At the next five observations in each run the count advanced
by one for every new timestamp. The first two extra counts
appear between resuming and the first observed handoff. A
later baseline before submitting a picture would also read
zero. Do not subtract a fixed allowance from the counters.

On a cold start the first rewind request preceded the display
signal. That run had no second timeline. In another run the app
closed directly on exit, before the next flush. A second jump
after the paused seek captured the table above. One guard
interrupt on first use, unchanged after that. Returned to
`7d82fd6c703e` and removed the diagnostic build from the
compatibility list. A pause can last through two further
pictures when the clock runs for a 100 ms check interval.

### Checking the clock during a paused seek

`90906a0ca064` uses the 10 ms playing interval during the part
of opening that lets the clock run. Otherwise, the 100 ms
paused interval remains in effect. Use the handoff time already
read at that transition. The temporary sampler is absent.
The control above reported +115 ms at the first look for
the paused file, about 83 ms beyond the first timestamp.

| Silent file on the TV | Initial shown | Clock interval observed | First stamp after origin | Decoded / reported after resume |
| --- | ---: | ---: | ---: | ---: |
| 1080p24 AVC | 288 | 71 ms | +73 ms | 96 / 98 |
| Segmented 1080p24 AVC | 288 | 51 ms | +73 ms | 96 / 98 |
| 1080p60 AVC | 480 | 51 ms | +48 ms | 240 / 242 |
| 2160p24 HDR10 HEVC | 288 | 51 ms | +73 ms | 96 / 98 |

Each jump was back four seconds from a paused end. These
stamps are the **second** scheduled picture in each case. They
cannot establish the first picture that appeared on the panel.
The first timestamp is +32 ms. Keep the shorter interval to
limit overshoot. It did not remove the two surplus counts.
One guard interrupt on first use. Normal input, processing and
sound settings returned. The independent inverse to
`7d82fd6c703e` matched in the guest.

### Holding the clock still

Two temporary alternatives to letting the clock run. Both
kept the original pause after the jump and a fallback to the
running clock if no timestamp came back. All three tests used
the same offline file at each rate, with no live polling.

| Trial | Rate | Clock held after origin | First reported stamp | How the decoder answered | End decoded / reported |
| --- | ---: | ---: | ---: | --- | ---: |
| `b293ca69e361` | 24 | 32 ms | +73 ms | While held | 96 / 98 |
| `cc52a01cf6f9` | 24 | 16 ms | +73 ms | Only after fallback | 96 / 98 |
| `cc52a01cf6f9` | 60 | 16 ms | +48 ms | Only after fallback | 240 / 242 |

The earlier hold tried to put only one picture in the next
refresh window. Both trials still returned the second
timestamp first. Neither can distinguish a picture that is
missing from a picture without a matching status update.
Restored `90906a0ca064` through the independent updater after
each trial. HDMI-5, low latency, processing and quiet verified.

### Counting pictures after a jump

On `4e0deb36c77b` Base keeps two counts. The original
is the hardware's handoff count. For AVC and HEVC, compare
the first handoff after a flush with times already sent.
Every picture due up to that instant can account for one
handoff. Include earlier pictures needed to decode the
target, ties and reordered timestamps. Only subtract the
excess if the handoff time matches a submitted time, the
counter stays still during the read and the list fits the
opening window. Leave a title with a new decoder alone.

| Silent replay on the TV | First play | Replay decoded | Hardware handoffs | Attributed | First stamp |
| --- | ---: | ---: | ---: | ---: | ---: |
| Paused direct AVC 24 | 288 | 96 | 98 | 96 | +73 ms |
| Paused segmented AVC 24 | 288 | 96 | 98 | 96 | +73 ms |
| Paused HEVC 24 HDR10 | 288 | 96 | 98 | 96 | +73 ms |
| Paused AVC 60 | 480 | 240 | 242 | 242 | +48 ms |
| AVC 24 playing to zero | Interrupted | 288 | 290 | 288 | +73 ms |
| AVC 24 playing forward four seconds | Interrupted | 144 | 106 | 106 | +51 ms |

The last case included decoding from the preceding key
picture. The number of distinct frames on screen is unknown.
The 60 fps file had about 50 inputs pending at the running
samples. A limit of 34 entries at startup can exclude it.

The count check runs once on reuse. It changes neither
the clock nor the end test. Retain the raw reading in the
existing log message. No remote status reads while playing.
The test page itself reads browser statistics every 250 ms.
The development code also uses the attributed value for Web
reports. That message is absent from the installed pair.
The isolated guest restored `90906a0ca064`. One guard interrupt
on first use. HDMI-5 and the original quiet settings returned.

On `9f084d6f34dd` allow one second at 60 fps and an extra
decoder backlog of 17. This is the only change in playback.
The 60 fps first play counted 480/480, followed by 240 decoded,
242 raw and 240 attributed after the same four-second jump.
The handoff still reported the second stamp at +48 ms. This
corrects the count, with no evidence of a change in what was
visible. The guest checked the ARM calculation and restored
`4e0deb36c77b`. First use took the guard from zero to one.
HDMI-5, low latency, picture processing and quiet verified.

### Does the page timer cost pictures?

Web Engine `e349537def3c` on `9f084d6f34dd`. One offline page
read `getVideoPlaybackQuality()` every 250 ms during selected
plays of the same synthetic 1080p60 file. Eight seconds, 480
AVC pictures, four references, no audio track. Each play used
a new video element. No active SSH reader or remote polling
during either sequence. Base logged the existing one-second,
three-second and final counts with the optional per-frame
sampler disabled.

The first four plays had the timer off, on, on and off.
A second page ran twelve more. Its outer groups reversed
the first order. Its middle four repeated it. Both pages
ended with a separate 72-frame movie reached only through
all preceding end events and at least one positive page
reading. Each timer setting had eight plays and the same
number at each of the four positions.

| TV reading, median (range) | Timer off | Timer on |
| --- | ---: | ---: |
| Final wait before ready (ms) | 186.5 (172–285) | 178.5 (170–329) |
| Decoder start to ready (ms) | 395.5 (303–454) | 377 (322–413) |
| Open to visibility flag (ms) | 512.5 (460–724) | 632.5 (497–718) |
| Open to ready (ms) | 608 (473–775) | 657 (518–733) |
| Ready to pause at end (ms) | 8267 (8158–8612) | 8183.5 (8152–8191) |
| Open to pause at end (ms) | 8890.5 (8778–9122) | 8842 (8704–8903) |
| Shown near 1 s | 60 (59–61) | 60 (59–61) |
| Shown near 3 s | 181 (179–181) | 180.5 (179–181) |
| Final shown | 480 (479–480) | 480 (480–480) |
| Reported omissions | 0 (0–0) | 0 (0–0) |

Open and start are separate decoder calls. Visibility is
the processor's cover status. Ready is Base allowing the
clock to run. The final wait measures the last step of
opening after the first handoff. The pause at the end
includes the page reacting to completion.

The first group's timer-on final wait averaged 30.5 ms
longer. That difference was +20, −100.5 and −7.5 ms
in the other groups. With the timer, the median from
opening to ready was 49 ms longer. The time from ready
to the end pause had a shorter median and narrower range.
There were no reported buffering waits. The readings
accounted for 3,840 of 3,840 with the timer and 3,839
without it. The missing picture was on the first play.

This sample shows variation in startup and the timing
of completion. It does not establish which operation
caused that variation or what the viewer saw. Avoid
live queries for timing tests unless the read is part
of the experiment. Both visits left the guard unchanged
and returned to HDMI-5 with quiet verified.

### H.264 reference limits in Web Engine

On the same Base and Cast pair, compare the installed
Web Engine with a build of the movie plugin using the
[shared table](../../line/src/cast/h264/limits.json).
The controller marks the current receipt so the next
update can tell it from the previous receipt. Only this
plugin changed among the 168 files. Two ARM builds of
each changed program matched. The previous engine and
system archive are in the independent rollback package.
The isolated guest upgraded, checked eight sequence
headers against the installed library, undid the
engine upgrade and restored the previous system.

The TV used the same offline test page on both versions.
The narrow film has 1,080 visible lines and 1,088 coded
lines. Both sizes used AVC at 24 fps with no sound track.
A fresh video element tried each file one second after
the preceding error or end event. No remote reads until
the sequence had time to finish.

| Coded size | References | `9f084d6f34dd` with `e349537def3c` | `c5a8c110df6f` with `ccfba74798db` |
| --- | ---: | --- | --- |
| 1440×1088 | 10 | Error | Error |
| 1440×1088 | 9 | Error | End, 120/120 |
| 1920×960 | 11 | Error | Error |
| 1920×960 | 10 | Error | End, 144/144 |

The original page played a separate 96-frame 720p marker
after four errors. With the new plugin the 72-frame marker
for error, end, error, end played through. There were three
hardware opens on the new release. The first was about
three seconds after OK including the one-second pause.
The second was 3.33 seconds after the previous flush
including two one-second pauses. No stall blocked the
next film. All three counts included every picture, with
zero reported omissions. One guard interrupt on first use.
HDMI-5, low latency, processing and quiet verified.

These are page events and decoder counters on the TV.
The panel and server conversion through Litefin still need
separate checks. The Web limit at 1440×1088 remains nine.
The [Cast fallback](movie-completion.md#reference-checks-before-the-decoder)
has a separate measured exception.
