# Cast buffering on the M60-D1

December 28, 2026. A 40 s test film has 960 HEVC pictures at 24 fps,
3840×2160, HDR10 and AAC. The encoded stream averages about 67 Mbit/s.
A player that eventually reaches the end can still fail this test.
Measure from the load request to the first playing status, time waiting
after the start, last position before normal end, picture counters and
player control replies separately. The screen still needs observation.

## Why the limit changed

The test player waits for ten seconds of media to resume. Its first two
six-second segments need about 82.5 MiB together. The largest adjacent
pair needs 118.5 MiB. The guest with the original quota and network
batching received the first pair but had only 5.944 s buffered. It was
still at zero at the 150 s limit. The only change in `a28f4c3539f7`
was the video quota of 128 MiB in the [launcher](../../cast/src/main.rs).
It remains a limit. The receiver allocates the memory as data arrives.

The [network reader](../../cast/src/pieces.rs) already paused 25 ms
between groups of about 448 KiB. The saved test player uses Shaka
4.15.56. During prefetch it can copy all earlier bytes of the same
segment for every incoming piece. More room for buffered video does
nothing to reduce that work.

## Six-second segments

On a closed network the guest used that test player and a separate
connection asking the receiver for status. The physical TV used the
default Cast receiver with the player itself answering media status
requests. Receiver status cannot establish how quickly the media page
will answer a seek, stop or pause.

| What was measured | Guest with the new quota | TV on the same build |
|---|---|---|
| First playing status | 16.732 s | 23.033 s |
| Whole segments sent | 7 of 7 | 5 of 7 within the test window |
| Base clock | One wait of 16.899 s near 18 s, also shorter stops | Waited 19.401 s at 11.847 s and stopped again at 23.862 s |
| End | Position 40.083 s after 113.479 s | Stopped the test after 87 s, last position 23.962 s |
| Counts | Decoded 960, showed 861, omitted 99 | Decoded 580, showed 571 before interruption |
| Controls | 114 receiver replies, median 8 ms, p95 12 ms, maximum 18 ms | 138 player replies, median 4312 ms, p95 11898 ms, maximum 14538 ms, 8 still waiting |
| Lowest sampled free plus reclaimable | 480848 KiB | 598292 KiB |

The first transfer on the TV took 3.603 s for 42.9 MB. Another took
16.052 s for 52.5 MB. The device signaled a 4K 48 Hz output. Counts
cannot verify the light from the panel. The test ran muted. The TV
returned to HDMI-5, 1080p120 SDR with low latency on and the original
speaker and soundbar settings. The independent updater verified the
exact inverse to `7b665e1382ce` in a guest.

## Other controls

In the guest a 43 Mbit/s film in two-second parts finished with 908 of
960 pictures. The six-second version with the higher quota showed 920
of 960. A short DASH stream, a direct file and an HLS retry after a
503 response each showed 192 of 192. These are separate workloads.

## Holding bitrate constant

Remux the same video and audio without re-encoding. Use the one-second
keyframes as fragment boundaries. Compare hashes of the demuxed video
and sound packet streams separately and check 40 parts. This keeps the
picture, sound, peak complexity and duration fixed.

The isolated guest with this input reported playing after 3.381 s and
the end at 69.270 s. It accepted all 40 parts, recovering from an
append over the memory limit at 21.75 s. It decoded 960 pictures and
showed 840. All 70 receiver probes returned, with a median of 7 ms and
95th percentile of 12 ms. Faster startup did not prevent omissions.

On the TV, the 40 parts reached a normal end. Compared with six-second
parts, startup fell from 23.033 to 14.639 s and the median media status
round trip from 4312 to 144 ms. 142 replies arrived, with p95 of 885 ms
and maximum 2202 ms. Two requests were pending at the end.

The player reported 0.519 s of buffering at startup, 0.811 s at 31.616 s
and **17.151 s at 31.902 s**. It reported position 40.083 s twice before
completion. The 960/960 counter and zero omissions describe pictures
while playing. They miss the long pause. The TV returned to the same
HDMI and sound settings and the guard count stayed at one.

A direct file of this title passed an earlier TV run on `36a81c7e7a79`.
Prefer direct delivery of a compatible file when available. Neither
fragment size meets the continuous playback requirement at this rate.
To close this issue, the six-second test needs to finish without pauses
and the media page must remain responsive through the largest segments.

## When a larger buffer cannot solve a stall

During prefetch the saved test player's [Shaka 4.15.56 fetch
path](https://raw.githubusercontent.com/shaka-project/shaka-player/v4.15.56/lib/media/segment_prefetch.js)
can join everything collected so far to each new piece, until a
consumer takes it. Its [join operation](https://raw.githubusercontent.com/shaka-project/shaka-player/v4.15.56/lib/util/uint8array_utils.js)
allocates and fills a fresh array. The Chromium 84 [network
loader](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/services/network/url_loader.cc)
uses a [512 KiB response pipe](https://raw.githubusercontent.com/chromium/chromium/84.0.4147.125/services/network/public/cpp/constants.h).
A browser can regroup bytes between that pipe and JavaScript.

Consider a segment of size *S*, **if** no piece seen by the page
exceeds *C* = 524,288 bytes and the consumer stays absent through the
last piece. It takes at least *n* = ceil(*S* / *C*) pieces. The first
one is retained without a join. The last join writes *S* bytes, the
one before it writes at least *S* − *C*, and so on back to the second
piece. Sum those *n* − 1 writes. The smallest total occurs with the
short piece first and every later piece full.

| Six-second test segment, counting from zero | Input bytes | Pieces, minimum | Joined bytes, minimum | Copy time at 330 MB/s |
| --- | ---: | ---: | ---: | ---: |
| 4 | 52,486,260 | 101 | 2,653,400,400 | 8.04 s |
| 5 | 71,739,981 | 137 | 4,943,673,576 | 14.98 s |

The rate comes from a [fresh-memory copy on the TV](../../cast/src/pieces.rs).
These are conditional estimates. The TV run did not measure page
piece sizes or join counts, and stopped before a complete transfer of
segment 5. An earlier consumer or larger pieces can change the result.
In this case increasing the video quota or spacing out network reads
would still leave more than six seconds of work per segment. Keep
the existing bound. On a page we control, measure arrival sizes and
the point when a consumer first takes data. Use the same segment and
a single final assembly as the comparison. Keep the Google receiver
and service pages unchanged.

## How many bytes did the page copy?

A page on an isolated loopback server loaded two six-second video-only
fMP4 parts through unmodified Shaka Player builds. The pictures were
generated at 320 × 180 and 24 fps. A top-level MP4 `free` box brought
each part to the exact length of part 4 or 5 above. This separates
the cost of moving bytes from that of decoding 4K. The server disabled
caching, wrote 448 KiB at a time and waited 25 ms between writes.
Those are server writes. The browser chose different read sizes.

Use a fresh page for each row. Install [Shaka's compatibility
support](https://shaka-project.github.io/shaka-player/docs/api/tutorial-basic-usage.html)
before constructing the player on Chromium 84. Select 20 s buffering,
10 s rebuffering and the indicated `streaming.segmentPrefetchLimit`
([4.15.56 default 1](https://raw.githubusercontent.com/shaka-project/shaka-player/v4.15.56/lib/util/player_configuration.js)).
Start timing before load. Wait for the end of the buffered range to
pass 11.9 s without playing. Check the server's byte counts, media
responses and SourceBuffer appends together. Exclude cache hits.

Count nonempty chunks from `ReadableStreamDefaultReader.read`. Sum
source bytes in `Uint8Array.set` calls with a destination of at least
65,536 bytes. Count a possible join when the offset is zero and the
destination is larger than the source. This measure misses native
copies, other methods and small arrays. It can include unrelated sets.

| Browser and codec | Player | Limit | Reads by part | Possible joins | Bytes set | Time to buffer |
| --- | --- | ---: | --- | ---: | ---: | ---: |
| Chromium 159.0.8154.112 AVC | 4.15.56 | 1 | 167 + 211 | 210 | 7,900,277,325 | 6.970 s |
| Same | 4.15.56 | 0 | 174 + 222 | 0 | 0 | 6.910 s |
| Chromium 84.0.4147.0 VP9 | 4.15.56 | 1 | 275 + 367 | 366 | 13,102,459,363 | 7.106 s |
| Same | 4.15.56 | 0 | 273 + 369 | 0 | 0 | 6.999 s |
| Chromium 159.0.8154.112 AVC | 5.4.0 | 1 | Unobserved | 1 | 175,959,663 | 6.922 s |
| Chromium 84.0.4147.0 VP9 | 5.4.0 | 1 | Unobserved | 5 | 320,194,085 | 10.998 s |

The older desktop browser lacked AVC. Compare within a browser.
The largest observed chunk in each 4.15.56 run was 458,752 bytes.
In both prefetch runs, the join count equals the number of chunks in
the second part minus one. Disabling prefetch eliminated the measured
joins without losing either append. [5.4.0 keeps chunk references
for a later join](https://raw.githubusercontent.com/shaka-project/shaka-player/v5.4.0/lib/media/segment_prefetch.js).
On Chromium 84 that version requested the larger part twice. The
reason remains open. Record repeated requests as well as copies when
testing another player.

These are single host measurements. The nearly identical times on
4.15.56 show that this host could keep up with the server either way.
They cannot establish TV throughput, the cause of a particular TV
stall or smooth playback. No receiver or service page changed. The
[Shaka configuration](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.PlaybackConfig#shakaConfig)
and [version choice](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.CastReceiverOptions#shakaVersion)
belong to the receiver application. We have no verified TV-side
setting for the [Google-hosted receiver](https://developers.google.com/cast/docs/web_receiver).

## Silent playback without a live monitor

On `52b9ec5eabc8` we removed AAC and verified all 960 HEVC
packets against the earlier six-second HLS test. Each compressed
picture, its decode and presentation times, the duration and
decoder configuration matched. Sound changes how Base holds its
clock. Use these results as a separate series. The sender
recorded transfer times on the PC. There were no live TV log or
memory reads during the film. We collected TV totals afterwards.
The TV used the default Cast receiver, muted optical and speakers
off, returning to HDMI-5 at 1080p120 SDR with low latency on.

The sender requested no media status for the first two trials.
It listened to the receiver's ordinary events. Times are relative
to LOAD, with about 10 ms resolution. A segment counts as sent
when the PC finishes writing its response. Socket buffers and
receiver processing separate that time from consumption. A slow
send can include time waiting for a busy reader.

| Six-second part | Bytes | Send duration (s) | End of send (s) |
|---|---:|---:|---:|
| 0 | 42,758,394 | 3.389 | 4.34 |
| 1 | 43,446,888 | 9.379 | 14.58 |
| 2 | 33,907,950 | 6.829 | 30.53 |
| 3 | 45,262,335 | 11.206 | 46.77 |
| 4 | 52,341,330 | 16.701 | 71.58 |
| 5 | 71,595,075 | 32.109 | 110.45 |
| 6 | No completed transfer | — | — |

PLAYING came at 21.58 s. The first two waits began at 11.596
and 11.695 s of the movie, lasting 0.88 and 17.56 s. At 24.189 s
the receiver reported a wait of 8.10 s, briefly reported playing
at the same position and returned to buffering. After 93.53 s
of this last wait we stopped the sender. This was 59.74 s after
the PC finished writing part 5. Base reported 598 submitted,
582 decoded, 573 shown, zero explicitly omitted. This is a
partial count. The film had still failed at 170.19 s.

With one second per part, all 40 transfers finished within
61.24 s. The final eight seconds of this film alone require
12.25–15.29 MB each. The receiver had used up the lead from
startup by that point. It buffered for 0.13 s at 31.941 s and
15.85 s at 31.991 s. FINISHED came 56.95 s after PLAYING.
Base counted 957 shown and three omitted.

### Does asking for status slow this stream?

We repeated the one-second layout, changing only the sender's
requests. Wait at least five seconds between requests and for
the previous reply. Match each media status to its request ID.

| Requests | First playing (s) | All parts sent (s) | Buffering during playback (s) | End after LOAD (s) | Pictures shown |
|---|---:|---:|---:|---:|---:|
| None | 14.42 | 61.24 | 15.98 | 71.36 | 957 |
| 14 | 14.49 | 62.41 | 16.12 | 72.45 | 956 |

All 14 answered, median 152.5 ms, maximum 1094 ms. The longest
reply came near the pause at 32.135 s. Playback waited 0.04 s
and 16.08 s there. This sample cannot measure the cost of one
query or establish the cause of the one-picture difference.
The long stall occurs even when the sender asks for no status.
The runs with AAC and frequent polling above changed several
other conditions as well. Keep them separate.

### DASH with the same fragments

We used a static DASH presentation with the same initialization
and the seven media fragments above. A segment timeline accounts
for the last four-second part and the first composition time.
The demuxer reported identical configuration, packet hashes,
durations and timestamps through both local manifests.

With no status requests, the default receiver reported PLAYING
at 33.58 s. It waited for 0.23 and 18.77 s at position 12.247 s.
At 24.149 s it reported 11.51 s of waiting, briefly went to
PLAYING with no change of position and returned to buffering.
The final wait was still open at 79.96 s when we stopped the
sender. Part 5 took 29.235 s to send. Six transfers completed.
The same 598 submitted and 582 decoded at interruption as for
HLS resulted in 568 shown, seven explicitly omitted. Failing at
almost the same place with another manifest makes a shared limit
worth checking. No panel observation.

### Keeping three segments at once

The limit of 128 MiB fits any two adjacent test segments.
Retaining a segment at the playhead while appending two more
can require 161.36 MiB for parts 3–5. The last three take
166.17 MiB. In trial `8631b2a6fd05` the only change was a
176 MiB ceiling, rounded up in 16 MiB steps. Allocations still
depend on usage.

In the closed guest the local player reached the end at
114.45 s, decoding 960, showing 856 and omitting 104. The
lowest free plus reclaimable estimate was 426824 KiB. There
was no memory failure. The independent guest updater matched
all 11 programs, verified the limits and restored the control.

On the TV we used the six-second silent HLS movie with no live
queries. First PLAYING took 21.88 s. Playback waited 17.31 s
at 12.3 s, and 9.59 s and at least 94.83 s at 24.19 s. Part
5 took 28.821 s to send. There was no seventh transfer in
170.05 s. Base had 598 submitted and 582 decoded again,
565 shown and eight explicitly omitted. Raising this limit
did not fix the stall. Keep the 128 MiB setting.

### The same packets in one MP4

For a direct file put the index ahead of the movie. Keep the
first decode timestamp at zero and the first presentation two
frames later. We matched the codec configuration and all 960
HEVC packet hashes, sizes, decode and presentation times and
durations against the original HLS title. The one video track
was 40.000 s long. There was no audio track.

On `52b9ec5eabc8`, with no polling or live log access, first
PLAYING came at 0.92 s. The player immediately needed another
1.53 s of buffering. From the next PLAYING at 2.93 s it reached
FINISHED at 42.96 s without another buffering event. The PC
finished writing all 339,626,499 bytes at 33.56 s, before the
high-rate tail ran out of data. Base reported 960 submitted,
taken, decoded and shown, zero omitted. HDMI-5, processing
and muted sound returned. Nobody observed the panel.

Prefer direct MP4 when the server can supply a compatible file.
This control rules out a hard inability to carry this movie on
the same network or decode its last eight seconds in real time
with data available. Live streams, changed formats and protected
titles need their own qualified paths.

### Following each six-second request

In a second six-second HLS run on `52b9ec5eabc8` we checked
the start of each request and the PC's outstanding send queue.
The PC sampled its own socket every 100 ms after finishing a
write. Queue size zero confirms no bytes left waiting there.
It cannot confirm what the receiver's player accepted. The
earlier trials only timed completed writes and could have
missed a second request.

The same media status schedule as for the short parts gave
19 replies to 20 requests, median 3818 ms, maximum 17008 ms.
The last one was still pending after 28 s. Replies continued
to say BUFFERING at 24.243 s. We allowed only one outstanding
at a time. There was no SSH session to the TV during playback.

| Event for part 5 | Seconds after LOAD |
|---|---:|
| Requested from byte zero | 81.07 |
| All 71,595,075 bytes written by the PC | 109.72 |
| First sample with an empty send queue | 112.82 |
| Same part requested again from byte zero | 116.81 |
| Sender stopped with the retry incomplete | 170.20 |

Both requests covered bytes 0 through 71,595,074. Base reported
598 submitted, 582 decoded, 566 shown and seven omitted. One
possible cause is a request timeout, but the sender cannot
tell why the receiver asked for this part again.

### One extra boundary at 33 seconds

In the next HLS run we divided only part 5, into three seconds
and three seconds. The initial segments were unchanged. The
last one moved forward one sequence number. All hashes and
timestamps matched. The two new parts were 32,717,367 and
38,877,892 bytes. The receiver requested each once. Writing
them took 5.229 and 7.822 s. All eight requests completed.

First PLAYING came at 22.60 s and FINISHED at 132.23 s. The
player reported 55.19 s of buffering. It also reported PLAYING
briefly while its position stayed at 24.305 s. Base showed
941 pictures and omitted 19. All 23 status requests answered,
with median 2722 ms and maximum 10812 ms. The extra boundary
restored completion in this run, with no change to the installed
TV. It did not deliver uninterrupted viewing or quick controls.
Prefer the direct file tested above when available.

## Waiting less after a slow network read

Trial `a155c9330422` on `c58959836964`. Use the same video,
sender and one outstanding status request at most every five
seconds as the six-second comparison above. Keep the launcher
and the rest of the TV unchanged. For each 448 KiB the reader
normally waits 25 ms. The earlier version waived that rest
when reading took at least 500 ms. This trial waived it from
80 ms, twice the time to receive those bytes at 11.7 MB/s.

| Observation | Earlier reader | Trial |
|---|---:|---:|
| First PLAYING | 24.13 s | 21.69 s |
| Position of final stall | 24.243 s | 24.118 s |
| Part 5 start to sampled empty PC send queue | 31.75 s | 33.31 s |
| Part 5 start to second request from byte zero | 35.74 s | 37.40 s |
| Status replies | 19/20 | 22/22 |
| Median reply | 3818 ms | 4242 ms |
| Slowest reply | 17008 ms | 18790 ms |
| Submitted / decoded / shown | 598 / 582 / 566 | 598 / 582 / 567 |

At 169.27 s from LOAD the PC's second send of part 5 ended
after 49,872,896 of 71,595,075 bytes. A third request came
at 169.60 s from byte zero. No request for part 6 before
cutoff at 170.06 s. The earlier reader also stalled without
any media status polls. Removing the extra pause on slower
transfers failed to restore playback or quick responses.
Restore the original timings. The comparison does not tell
us which part of the receiver decided to retry.

## Two ways to play exactly the same fragments

On `cfc8ad4f0a30` with Cast `52b9ec5eabc8`, put the initialization
and the seven silent six-second test fragments in one 339,622,599
byte file. The last fragment is four seconds. The first LOAD points
to an HLS playlist with an explicit byte range for each fragment.
The second points directly to the same file as `video/mp4`.
The SHA-256 of the complete file matched between tests. The two
paths returned the same 960 compressed HEVC pictures, decoder
configuration, times and durations on the host.

Keep one outstanding media status request at most, at intervals
of at least five seconds. No live log reader or shell session to
the TV. The PC measured delivery times and sampled its own send
queue. The decoder counts came from the TV after playback.

| Observation | Six-second HLS ranges | Direct fragmented MP4 |
| --- | ---: | ---: |
| First PLAYING from LOAD | 24.43 s | 1.88 s |
| Longest status response | 18,020 ms | 59 ms |
| Median response | 3,461.5 ms | 36.5 ms |
| Responses / requests | 20/21 | 8/8 |
| Submitted / decoded / shown | 598 / 582 / 567 | 960 / 960 / 960 |
| Explicitly omitted | 6 | 0 |
| End | Stopped after 170.17 s at 24.141 s | FINISHED after 44.29 s |

HLS requested ranges matching each declared boundary up to and
including the sixth fragment. It buffered at 12.009 s, 12.128 s
and 24.141 s. At 81.03 s after LOAD the receiver asked for bytes
217,720,511 through 289,315,585. The PC finished writing after
29.00 s. Its queue was empty after 32.305 s. The same request
came again at 36.92 s. The final fragment was never requested.

When given the MP4 directly, the receiver briefly read near each
boundary, then fetched byte 196,608 through the end in one request.
The PC finished that write after 33.525 s. There was a 1.53 s
startup wait near 0.167 s. The clock advanced 35.42 s in 35.59 s
from positions 1.43 to 36.85 s.

For this single unencrypted VOD rendition, an origin that controls
the file can serve it directly with range support, preserving its
fragment boundaries. Verify continuous timestamps, unchanged track
configuration and the full media before doing this. A single
fixed representation gives up adaptive switching. This does not
repair HLS on another service, establish a specific cause inside
the receiver or verify the picture. The TV returned to HDMI-5 at
1080p120 SDR, latency on, processing restored, guard unchanged and
sound muted after both tests.

## Jumping to the largest fragment

Start the direct file on the same release. From the first PLAYING
request a pause at +9 seconds, play at +12 and a seek to second 29
at +14. Keep the same five-second schedule for status. Match each
reply by its request number.

| Command | Reply | Reported position |
| --- | ---: | ---: |
| Pause | 42 ms | 6.974 s |
| Play | 41 ms | 7.059 s |
| Seek | 171 ms | 29.000 s |

The receiver said BUFFERING 680 ms after the seek. After 2.70 s
it reported PLAYING at 29.421 s and stayed in that state until
FINISHED. The six status requests took 35 ms at the median and
62 ms at most.

Base recorded eight more waits, adding 2.250 s. The first came
4.008 s into the new clock, with 117 ms of pictures in hand.
The last came at 10.228 s. The decoder reported 288 pictures
including preroll, 270 shown and zero marked omitted. The PC
sent the remaining 139,246,279 bytes in 14.394 s. The receiver
had 11 s of movie left at the requested time. Starting with
less than three seconds in hand left it short during the peak.
The uninterrupted pass above had no such waits in that part.
These figures describe the stream and the TV clocks. We still
need a screen check of the first picture after the jump.

HDMI-5 returned at 1080p120 SDR, low latency on. Speakers off,
soundbar muted, processing restored and guard unchanged.

## Choosing delivery for a source we control

For a compatible, unprotected on-demand title where we own the
serving path, prefer a single seekable MP4 over the high-rate
six-second playlist tested here. Serve the correct media type
and honor byte ranges. Keep a stable file and index. Verify that
the target player supports that container, the tracks and the
chosen picture rate. A fragmented file with a single continuous
timeline worked on the default Cast receiver. Check seeks and
the visible picture separately. The same recommendation does
not establish fragmented MP4 support in Lumo Player.

Keep adaptive delivery when the title needs rendition changes,
live updates, separate tracks, ad boundaries or service-specific
access. If the origin can change, qualify smaller peak segments
and an alternative rendition on the actual receiver before
advertising them. A one-second playlist still paused for about
16 seconds here.

For third-party HLS and DASH, the failure remains open. Selecting a
file directly changes the request pattern, prefetch, buffering and
append path. The matching bytes and complete decode make the
compressed stream alone an unlikely explanation for this stall.
They do not isolate the cause of the retry. Use only representations
the service offers. Keep its controls and access rules intact.
A player setting on an application we own gives us no control of
another receiver application.

## Keeping a short history of buffered pictures

During a movie, Base records each picture time and size to decide
when it has enough data to resume. A late picture or a request to
resume removed old entries. On a film that stayed on time neither
was required. The history could grow until the end of the movie.

Feed two hours of 60 fps timestamps with 500 ms in hand. On
`cfc8ad4f0a30`, the host kept 432,000 entries before the first
late picture. Its allocation had space for 524,288 (8 MiB on
that host). Only 31 entries still counted when the new picture
arrived. The first scan took 1.319 ms in the debug build.

On `b07ca8829d2a`, [Base](../../base/src/media/supply.rs) checks
expiry at 128 entries even when playback is on time. It looks
past future reference pictures for expired entries. If the clock
is held and every entry still counts, Base groups the oldest two
sizes until the earlier timestamp passes. That can underestimate
the remaining lead. It cannot release the clock early. The
700 ms and byte thresholds are unchanged. This bounds a list of
times and sizes. It does not limit the duration of a movie or
change the decoder queue.

Eleven focused cases passed against both source trees. The ARM
guest kept at most 128 entries, retained the same 31 after a
late picture and handled repeated times while held. A separate
updater restored the prior package and verified all 11 binaries
and libraries, the host key and paired control.

### Twenty minutes over Cast

On the reference TV, repeat a silent eight-second 1080p60 AVC
test card in a single continuous HLS presentation. Remux into
200 six-second fragments. Verify each packet digest and timestamp
before serving. On the first request for fragment 150 only, return
HTTP 503. Keep the sender connected without status requests or a
live log reader. Read the TV counters only after stopping.

| Measurement | Result |
| --- | ---: |
| First PLAYING from LOAD | 2.63 s |
| Full fragment transfers | 200 of 200 |
| Delay before the retry | 360 ms |
| PLAYING to FINISHED | 1,200.574 s |
| Decoded / shown / omitted | 72,000 / 72,000 / 0 |
| Last picture relative to the TV clock | 18 ms early |

The receiver did not announce another buffering state after startup.
The TV recorded no clock waits. It counted one memory guard interrupt
on the empty Cast page and no more during the film. HDMI-5 returned
at 1080p120 SDR with low latency on, processing restored, speakers
off and soundbar muted. These are delivery and timing measurements.
The panel, sound and total memory use on the TV were unobserved.
A quick retry on this 3.1 Mbps presentation leaves the large
high-rate segment failure open.

## Dividing only the busiest six seconds

On `b07ca8829d2a` with the same Cast software, split only
seconds 30 through 36 on the existing one-second HEVC keyframes.
Keep the initial five HLS fragments byte for byte. On the last
four-second fragment change only the sequence number. Check
the HDR10 configuration, all 960 packets, durations and both
sets of timestamps. Keep the same 170 s cutoff, original
single rendition and five-second status interval. Use the
earlier measurements for the other layouts. The newer Base
bounds the picture history without changing the wait thresholds.

| Measure | One 6 s fragment | Two 3 s fragments | Six 1 s fragments |
| --- | ---: | ---: | ---: |
| First PLAYING from LOAD | 24.13 s | 22.60 s | 21.70 s |
| FINISHED from LOAD | No end by 170.20 s | 132.23 s | 118.78 s |
| Median status response | 3,818 ms | 2,722 ms | 1,597.5 ms |
| Slowest completed response | 17,008 ms | 10,812 ms | 9,797 ms |
| Pictures shown | 566 | 941 | 951 |

All twelve segments arrived once in the last run. The six new
files were 8.49 to 15.29 MB each. From the first of their requests
until the PC send queue emptied on the sixth took 13.48 s.
The unchanged final segment alone took 17.02 s by that measure.
All 20 status requests answered. No log reader ran during playback.

After playback started, BUFFERING took 19.12 s at 12.307 s,
20.11 s across two waits near 23.6 s and 7.88 s across two waits
near 35.7 s. Base decoded all 960 pictures and counted nine omitted.
The receiver briefly reported PLAYING twice without corresponding
progress at the next stop. Cutting the peak avoided the full retry
in this run. Stalls and slow controls persist beyond that fragment.
HDMI-5, 1080p120 SDR, processing and low latency returned, mute
was confirmed and the memory guard stayed unchanged. The picture
remains unobserved.

## Offering a lower rate at the same resolution

Leave the high variant first with the same seven fragments and
playlist as the six-second HLS control. Add a second, locally
encoded silent HEVC Main 10 HDR10 variant, also 3840×2160 at
24 fps. Match all 960 frame times and 40 sync points. The new
variant averages 11.45 Mbps with a peak of 16.12 Mbps across
whole segments. The busiest file is 11.69 MB. This changes the
compressed picture data and may affect picture quality.

On `b07ca8829d2a` with Cast `52b9ec5eabc8`, the default receiver
requested only the lower variant's playlist, initialization and
seven segments, once each. It started playing 4.41 s after LOAD
and reported FINISHED at 44.87 s. No further BUFFERING state
or TV clock hold was recorded. Eight status requests at five-second
intervals took 15 ms at the median, 392 ms at the slowest.
No log reader ran during the film. The TV counted 960 decoded,
960 shown and none omitted. HDMI-5 returned at 1080p120 SDR
with processing and low latency restored, speakers off, soundbar
muted and the memory guard unchanged.

For a controlled HLS origin this gives one working option at the
same resolution. There was no switch during playback. This run
cannot establish visual quality, a universal bitrate ceiling or
a remedy for services that offer only the failing high variant.

## A transfer that keeps moving past thirty seconds

The [Shaka 4.15.56 request settings](https://raw.githubusercontent.com/shaka-project/shaka-player/v4.15.56/lib/net/backoff.js)
give a 30 s timeout. The [fetch implementation](https://raw.githubusercontent.com/shaka-project/shaka-player/v4.15.56/lib/net/http_fetch_plugin.js)
arms the timer for the operation, including the response body.
Check that behavior on the TV without the large HEVC fragments.

Use the default Cast receiver on `b07ca8829d2a` and a silent 24 s
1080p60 AVC movie in four six-second HLS fragments. On the first
GET of the third fragment, return headers immediately and spread
the same 2,264,081 bytes across 201 writes, starting at once.
Send all other responses at full speed, including any retries.
Prevent caching. Keep the five-second status interval, one request
at a time, with no live TV log reader. Only the write interval
changes between trials.

| Measurement | 25 s schedule | 40 s schedule |
| --- | ---: | ---: |
| Longest gap between successful PC writes | 125 ms | 201 ms |
| Last successful write on first request | 25.000 s | 30.201 s |
| Bytes written on first request | 2,264,081 | 1,712,140 |
| Second GET of the whole fragment | None | 30.373 s |
| Median / slowest status response | 12 / 36 ms | 11 / 34 ms |
| FINISHED after LOAD | 43.11 s | 49.03 s |
| Decoded / shown / omitted | 1,440 / 1,440 / 0 | 1,440 / 1,439 / 1 |

On the longer schedule the receiver requested the same range
from byte zero. The first connection failed on the next write.
The retry took 216 ms to send. Both runs paused waiting for data
near 12 s and continued to the end. HDMI-5 returned at 1080p120
SDR with the same processing, low latency, mute and memory guard.

A whole-request deadline explains this retry even when the
sender makes steady progress and the media page responds quickly.
It is the leading explanation for the first retries of the 71.6 MB
fragment. The PC's queue emptied after 31.75 to 33.31 s and
the next request came after 35.74 to 37.40 s. An attempt in
the [reader trial](#waiting-less-after-a-slow-network-read)
lasted 55.6 s. The page did not report its internal deadlines or
why that attempt ended. The paced test does not establish why
large segments enter the player slowly.

Where we control HLS, allow headroom below the observed deadline
for complete delivery of every fragment. Continuous play also
requires the next fragment before the buffer empties. Even the
25 s control had a 16.01 s stall. A lower-rate offer met both
requirements in the 4K trial. A third-party page controls its own
timeouts and available variants.

## Separating download size from the compressed pictures

This check changes the sixth HLS response. Keep the
low-rate 4K HDR10 pictures from a fresh encode and insert a top-level
MP4 `free` box between `styp` and `sidx`. Leave the index and all
following data in their original order, so the offsets still match.
Offer only this HLS variant and declare its actual peak and average.
The receiver must fetch the larger response to finish. No larger
coded picture or additional sample is sent to the decoder.

The local check preserved the configuration, all 960 packet hashes
and timestamps and 40 random access points across padding. The new
encode averaged 11,449,911 bps before padding, slightly different
from the earlier 11,450,156 bps TV control. Its sixth response grew
from 11,695,286 to 71,595,075 bytes. The other six lengths stayed
fixed. FFmpeg decoded 40 s through the resulting HLS master at 24 fps,
960 frames, no duplicates or drops. The TV run below used another encode.

During the TV check, record the sender's queue and request boundaries,
status replies every five seconds at most, first stall, retries and
final totals. No live TV logging. A slow transfer and full retry like
the high-rate case would show that the extra coded data is unnecessary
to reproduce the stall. A prompt transfer followed by delayed playback
would point to work after receipt. A prompt transfer and normal finish
would shift attention to how the earlier segments fill the buffer and
how the player handles real samples. If the receiver rejects the
padding, the comparison is inconclusive. No repeat of the direct MP4
comparison is needed.

### A large sixth transfer with the lower-rate pictures

On December 29 the TV ran `6c2cc6636c3c`. In a fresh silent encode
the sixth part grew from 11,698,707 to 71,595,075 bytes. The picture
packets, timestamps and 40 random access points matched before and
after padding. The true advertised peak was 95,460,100 bps. No live
log reader ran on the TV. The sender requested status no more often
than every five seconds, with at most one unanswered request.

The first five queues emptied in 0.50–0.91 s per part. The sixth GET
started 25.01 s after LOAD. On the PC the last write finished after
28.891 s and the send queue reached zero after 32.195 s. The receiver
reported buffering at 30.145 s of film time and twice requested the
entire part again. It never requested the seventh. The longest status
reply took 22.922 s. The sender stopped the test at 170 s after LOAD.
At stop, Base had seen 720 pictures, taken 717, decoded 717 and shown
717. There was no FINISHED report.

The problem can occur without expensive pictures in that part.
The sender queue measures delivery to the receiving network stack.
It cannot say how fast the app consumes data or whether it accepts
the padding after download. No successful parse of this part was
observed. Request size, buffering and parsing still need separating.

For sources we control, prefer the verified seekable MP4 path or
offer an aligned lower-rate rendition with smaller peak transfers.
Simply cutting the original into one-second parts left long pauses.
For third-party HLS, use an offered lower rendition where the sender
can choose one. A high-only playlist remains an open failure.

### Video before the trailing bytes

The next TV run used `c692b4831a3e` and one new lower-rate encode.
The padding moved after the last sample of the sixth fragment.
That fragment grew from 11,693,037 to 71,595,075 bytes. Within
this encode all 960 sample hashes and times matched before and
after padding. A full local decode through the HLS playlist matched
the frame count. The earlier run used a different encode with
5,670 more bytes in its original sixth part. The padded part length
and advertised peak rate were identical.

| Sixth GET | Before the index | After the video |
| --- | ---: | ---: |
| Last write at the sender | 28.891 s | 29.903 s |
| Empty send queue | 32.195 s | 32.707 s |
| Stalled position | 30.145 s | 30.097 s |
| Requests from the beginning | 3 | 3 |
| Slowest status reply | 22.922 s | 26.283 s |
| Submitted / decoded / shown | 720 / 717 / 717 | 720 / 717 / 717 |

In the new layout the PC wrote past the last sample in 663 ms.
That measures the sender accepting the write. It took 32.707 s
to observe a drained send queue. A PLAYING report between two
BUFFERING reports carried the same position. The first retry began
36.54 s after the original GET. No seventh request or finish arrived.
No pictures from the sixth segment reached Base even when every
sample preceded the extra bytes. This leaves download handling,
the player's own deadline and acceptance of the fragment open.
HDMI-5, picture settings and mute returned. The guard stayed at one.

### Request the sixth part at startup

The seven original high-rate HLS parts totaled 339,618,985 bytes.
Use those parts for two silent visits on the same receiver. No padding or change
to the video. The packet digests and timestamps were checked locally.
For the first visit start playback at 30.25 s instead of zero. The
receiver first asked for part one and its queue drained in 3.795 s.
It skipped the next four parts and asked for the sixth. The PC
wrote the final byte after 29.645 s and saw an empty send queue at
32.347 s. Another full GET followed at 36.78 s. No movie reached
Base during the 90 s trial. No PLAYING or seventh request. Eight
of nine status requests got replies, the slowest in 20.755 s.

For the next visit, start the playlist itself at media sequence 5
and set the requested time to 0.25 s. The two remaining segments
contain the same 240 samples and timing after aligning the origin.
The host decoded all 240 before the TV run.

Now the same 71,595,075 bytes went first. The PC finished writing
in 6.104 s and the send queue emptied in 6.405 s. The smaller
50,307,013-byte last part followed in 15.457 and 17.162 s respectively.
The receiver asked for each part once. PLAYING came at +33.68 s and
FINISHED at +43.91 s. The decoder took 240, decoded 240 and showed
234 with zero marked omitted. Six pictures correspond to the initial
quarter second at 24 fps. All seven status requests got replies.
The slowest took 9.126 s during the second part. Both visits ended
on the original HDMI-5 signal with the original picture settings,
muted output and unchanged guard count.

A fixed limit on the size of this fragment cannot explain those
results. Its delivery can be five times faster as the first request.
Even a cold jump on the full playlist still failed. The change also
shortened the playlist and skipped the separate first download.
We cannot tell which internal fetch path ran from a network trace.
The [isolated follow-up](#without-prefetch-on-our-own-page)
compares prefetch settings on a page we control. Leave the
publisher's page and settings alone. No change to the
[delivery recommendation](#choosing-delivery-for-a-source-we-control).

## Without prefetch on our own page

For a controlled player, keep the [original seven six-second HLS
parts](#six-second-segments), including AAC in the disconnected
guest. This uses the earlier 71,739,981-byte sixth part. The recent
TV tests used a smaller video-only version. Use the archived Base,
library and 128 MiB limit of `a28f4c3539f7` and the same Shaka
4.15.56. Change `streaming.segmentPrefetchLimit` from 1 to 0 on
the local test page. Read it back with the 10 s rebuffering goal
and the 60 s buffering goal. Start the page once. No receiver or
service page on the TV changed.

| In the closed ARM guest | Original | Prefetch off |
| --- | ---: | ---: |
| First playing report on the page clock | 16.732 s | 6.615 s |
| Sixth part, first response from the server | 22.127 s | 5.155 s |
| End on the page clock | 113.479 s | 70.659 s |
| Last media time | 40.083 s | 40.083 s |
| Decoded | 960 | 960 |
| Shown / omitted | 861 / 99 | 862 / 98 |

The shorter transfer exposed another delay. The fifth and sixth
picture appends each hit the buffer limit once at media times
10.424 s and 21.699 s. The player requested both parts again.
The sixth took 5.339 s on retry. Base counted 34 waits totaling
18.260 s. All 57 independent receiver status requests returned,
median 7 ms and maximum 57 ms. These measure the receiver,
separate from the page. No watchdog event or memory exhaustion.

Disabling prefetch reduced the transfer cost here. It did not
deliver continuous playback. Keep the [delivery recommendation](#choosing-delivery-for-a-source-we-control).
For an application with its own player, measure a smaller forward
buffer goal with prefetch still off. Count repeated requests and
missed pictures separately. The default Cast receiver does not
give us this setting. Keep its high-only HLS and DASH cases open.

## A shorter forward buffer on our own page

Keep the [same disconnected test](#without-prefetch-on-our-own-page)
with prefetch off. Change only the forward buffer goal, from 60 s
to 10 s. Confirm all three values on the running player. The local
page has control of this setting. The ordinary receiver page on the
TV remains unchanged.

| Closed guest | 60 s goal | 10 s goal |
| --- | ---: | ---: |
| Appends refused for lack of room | 2 | 0 |
| Requests for seven media parts | 9 | 7 |
| First transfer of the sixth part | 5.155 s | 5.322 s |
| Play clock waits | 34 | 33 |
| Time waiting | 18.260 s | 15.830 s |
| End on the page clock | 70.659 s | 67.874 s |
| Shown / omitted out of 960 decoded | 862 / 98 | 839 / 121 |

All 55 independent receiver requests returned, median 7 ms, 95th
percentile 17 ms, maximum 46 ms. The page reached 40.083 s. No
watchdog event. The shorter goal removed both repeat downloads
but did little for waits. Picture loss also rose in this run.
Keep it out of the product. For video we serve, the
[delivery recommendation](#choosing-delivery-for-a-source-we-control)
still applies. A third-party playlist only offering this high
rendition remains an open playback problem.
