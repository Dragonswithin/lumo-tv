# Private media sinks

This evaluation library forwards decoded pictures and PCM to a local viewer.
It has no device access, app policy, decoder, mixer, display or ordinary
Web Engine integration. Keep it inside the existing per-visit test sandbox.
The viewer owns the private `/wire` directory and both listening sockets.
The Web process has read-only directory access. Both ends must check peer
credentials. This library checks its real and effective Web UID (26184)
and the UI peer UID (26183).

Build `lumomedia.c` as `libgstlumomedia.so` with
`-std=gnu11 -fPIC -shared -Wl,--no-undefined` and the pkg-config
flags for `gstreamer-video-1.0 gstreamer-base-1.0 gstreamer-1.0`.
Use a private plugin registry. Never load the lab plugin alongside it.
The factories are `lumopcm` (rank 512) and `lumoframes` (rank 0).
Select video explicitly or raise its rank to 512 for a private auto sink.
When loading a plugin after Gst.init, set the rank on the loaded feature.
The optional in-process `lumo-sample` signal supplies a borrowed GstSample
with caps and segment for each accepted non-GAP picture.

## Transport

One outgoing Unix stream per track. Every record starts with a 56-byte
little-endian header, Python struct format `<4s7I3Q`.

| Offset | Field |
| --- | --- |
| 0 | `LWT2` on `/wire/video` or `LPC2` on `/wire/pcm` |
| 4 | Original nonzero 32-bit Gst group ID |
| 8 | Process-local ID of the owning GstPipeline |
| 12 | Track ID assigned at STREAM_START |
| 16 | New segment ID assigned for every SEGMENT |
| 20 | Original nonzero Gst segment event sequence number |
| 24 | Operation |
| 28 | Payload size in bytes |
| 32, 40, 48 | PTS, running time, duration in microseconds, rounded down |

Scope identifiers to the verified visit and Web process. Pair audio with
video only for the same pipeline and group. Each track has independent
segments and sequence numbers. A sequence number can repeat. Reject
stale identities and validate all fields before allocation. The sender
bounds the complete header and payload write to 250 ms. An incomplete
record or unexpected close invalidates the track.

* **1 SEGMENT** gives start PTS, running-time base and zero duration.
  Its next record is **2 PLAYING** or **3 PAUSED**. Controls have no payload
  and only SEGMENT carries times.
* **0 DATA** allows flags `0x100` for a GAP and `0x200` for discontinuity.
  The first buffer carries `0x200`. A paused segment can send its first
  picture once, with no PCM. Resume sends neither a repeated preroll nor
  a new segment. Preserve queued samples on pause.
* **4 FLUSH** retires the current segment. Discard queued data immediately.
  A seek opens a fresh segment on the same connection.
* **5 EOS** permits draining this segment. A replay can still send FLUSH
  and a new SEGMENT before closing. Normal teardown after EOS closes quietly.
* **6 STOP** retires an interrupted or replaced track and closes its socket.
  A replacement opens a new connection. EOF is valid only after STOP or EOS.

Only forward, clocked 1× playback is supported. Each video payload is one
complete `LWV1` picture, even square-pixel progressive I420 up to 1920×1080,
with explicit range and SDR BT.601 or BT.709 matrix. Unknown picture duration
uses zero. A seek through a picture sends its remaining visible interval.

PCM is interleaved stereo 48 kHz S16LE. Each input buffer and wire payload
must contain 1–4,800 whole pairs (4–19,200 bytes). The sink schedules each
block up to 250 ms early without changing media time. Allow space for the
last block's additional 100 ms. A clipped AAC boundary can retain one extra
pair. Duration follows the pair count. GAP bytes are synthesized as silence
or black. Unsupported inputs and failed deliveries raise stream errors.

## Timing a handoff

The sink supplies its delivery times through
[`GstBaseSink.get_times`](https://gstreamer.freedesktop.org/documentation/base/gstbasesink.html#GstBaseSinkClass::get_times).
PCM reaches Base up to 250 ms early. The clocked build can also
advance video by the selected presentation lead. Both the start and
end of the handoff move. This lets the sound worker drain the
last queued samples when the producer finishes. No deadline crosses
the segment origin. The buffer, its original duration and the
timestamps transmitted to Base stay unchanged.

WebKit can reset the public timestamp offset while opening a direct
media URL. To reproduce that event use `test_clock.py --reset-offset`
in the same private host step as the checks below. It sets the property
on the selected audio sink, advances a synthetic speaker and checks
that the handoff stays ahead of demand in both playbin variants.

## Optional audio clock

The isolated `-DLUMO_MEDIA_CLOCK` build also links `gstreamer-audio-1.0`.
`lumopcm` offers a GstAudioClock and announces its availability after the
parent READY-to-PAUSED transition. This lets playbin discover the clock
through WebKit's outer audio bin and autoaudiosink. The ordinary build
doesn't consume reverse messages or provide a clock.

Only this build accepts fixed 32-byte `LCK1` feedback over the existing
credential-checked PCM connection. The little-endian format `<4s5IQ`
carries magic, pipeline, PCM track, PCM segment, play, state and measured
microseconds relative to the segment's running-time base. Count PLAYING
messages from 1 in each segment. Ignore late replies from an earlier
track, segment or play. Malformed or disconnected feedback breaks the
link. No separate timer or reader thread is needed.

* **1 Preparing** holds the clock. The existing 250 ms PCM lead allows
  initial buffering before any progress is reported.
* **2 Playing** advances to measured progress only. Missing updates
  freeze time. Pause and flush also freeze it. On resume or after a
  paused seek, up to 50 ms allows a fresh picture before sound. Repeated
  resumes cannot stack that advance without measured progress.
* **3 Draining** allows the final pictures to finish after early audio
  EOS. The first terminal sample permits at most 350 ms of additional
  motion and never more than 50 ms past the end of transmitted PCM.
  Repeated terminal notifications cannot extend that interval.

With the clock enabled, `-DLUMO_VIDEO_LEAD_MS=33` can move video dispatch
earlier while keeping original timestamps. The allowed range is 0–40 ms,
default 0. Measure actual presentation before choosing a lead.

### The first picture after a pause

At 24 fps the 50 ms allowance can release two decoded pictures before
the TV sees either. The second can replace the first in the waiting
slot. The clocked video sink records the running time when handing
over the first resumed picture. If the next is already due, it waits
for one microsecond of clock progress, the smallest step in `LCK1`.
Future deadlines, buffer timestamps and the PCM clock stay unchanged.

The wait runs in `render` under GStreamer's preroll lock. A second
pause can interrupt it. If the next play still needs the previously
due picture, it can use it without advancing the clock again. A flush
or stop discards it. The [clock test](test_clock.c) holds picture 49
late enough that both 50 and 51 would otherwise be ready. It also
checks segment bounds, missing timestamps and repeated pauses.
If no picture is due, the wait cannot create one. The ordinary
startup and freshness limits still apply.

The [resume test](test_resume.py) drives the compiled sink with
`GstCheck.TestClock`. It holds the clock at the second picture's
deadline, checks the extra microsecond, then tries a repeated pause,
a flushing seek during playback, a flushing seek while paused and a
stop. Each case checks the exact pictures and state changes on the
wire and that no clock wait survives shutdown. The separate feedback
test supplies the audio clock used in playback.

## Native checks

From the checkout, run the following in private scratch.

Define [`lumo_web_check`](../../README.md#private-scratch-for-host-checks) in this shell first.

```sh
lumo_web_check python3 -BI web/media/sink/test.py --mp4
lumo_web_check python3 -BI web/media/sink/test_clock.py
lumo_web_check python3 -BI web/media/sink/test_clock.py --lead 33
lumo_web_check python3 -BI web/media/sink/test_clock.py --lead 24 --fragmented
lumo_web_check python3 -BI web/media/sink/test_resume.py
```

This compiles and inspects the fixed-identity library, then uses disposable
copies with only local paths and test UIDs substituted. Tests use host
GStreamer and Python GI with `Gst.PadProbeInfo.set_event` and
`GstCheck` (tested with GStreamer 1.28.10). They cover
preroll, pause during a transfer, exact marker sequences, replacement,
interrupted flush, malformed input and stalled or invalid peers. The
optional `--mp4` test uses the cached pinned encoder, generated numbered
pictures, host H.264/AAC plugins, paused and playing seeks, and replay after
EOS. The optional clock tests also require the cached encoder. They check
clock lifetime and invalid input with a deterministic time source, then
run direct playbin and wrapped playbin3 with the real automatic sink bins
and a simulated 235 ms audio delay. These checks cover transport and
scheduling. Presentation, audible output and WebKit require separate checks.

The fragmented control requires both sink ends and a real bus EOS.
An AAC decoder can follow its final buffer with an unflagged GAP of
unknown duration at exactly the next sample time. The clocked PCM sink
accepts that one boundary without waiting for a sub-microsecond fraction
its measured clock cannot report. It adds no samples and grants no time.
A bounded GAP, a missing-data flag, a different timestamp, pre-roll,
pausing and flushing stay on the ordinary path. Only a later EOS ends
the track. See the [before and after results](../../../docs/changes/web-streaming.md).
