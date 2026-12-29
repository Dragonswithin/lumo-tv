# Offline playback sinks

For the [private GStreamer experiment](../README.md) only. The web worker
connects to the lab UI over fixed Unix stream sockets. Each side checks
the peer UID. There is no sound device, GPU access or network endpoint
in the plugin.

The default `lumoframes` sink sends one [LWV1 picture](../../../../../line/src/web.rs)
per clocked render on `/wire/video`. Its `lumo-sample` signal also reports
the preroll buffer for WebKit bookkeeping. That signal borrows a
`GstSample` for the duration of the callback. Retain a reference if
needed afterwards. The first render can refer to the same buffer.
The silent `lumocount` sink reports only `LWA1`, a little-endian uint64
PCM byte count and uint32 nonzero indicator on `/wire/audio` at EOS.

## Optional timing records

Compile the test plugin with `-DLUMO_TIMED_AUDIO` only when using the
matching test UI. This preserves `LWA1`, prefixes every video packet
and adds a private PCM stream. Read a complete 40-byte little-endian
header (`<4sIIIQQQ`) followed by exactly the declared payload.

| Offset | Field |
| --- | --- |
| 0 | `LWT1` on `/wire/video` or `LPC1` on `/wire/pcm` |
| 4 | Nonzero uint32 GStreamer segment event sequence number |
| 8 | uint32 flags. GAP is 1, discontinuity is 2 and EOS alone is 4 |
| 12 | uint32 payload bytes. Video includes the complete 10-byte LWV1 header |
| 16 | uint64 source presentation time in microseconds |
| 24 | uint64 segment running time in microseconds |
| 32 | uint64 duration in microseconds, zero when unavailable |

Compare **running times** across streams. Sequence numbers and source
timestamps can differ. The first record of a segment carries the
discontinuity flag. PCM is signed little-endian 16-bit interleaved stereo
at 48 kHz. One input buffer can cover up to one second. Each record
carries 4–48,000 bytes in whole stereo pairs. GAP buffers carry silence
or black. Invalid timing never produces a data record.

Clean EOS sends a final header with the last sent sequence number and
zero length and times, then closes that socket. Flush, stop or a stalled
reader can close without EOS. Discard partial records. All parts of one
buffer share a 250 ms write deadline. The aggregate counts rendered PCM
independently of the optional reader. Neither reported time nor receipt
of bytes establishes audible playback or panel presentation.

## Optional early delivery for a silent clock

Add `-DLUMO_AUDIO_AHEAD` to `-DLUMO_TIMED_AUDIO` for the synthetic
1× clip only. The audio sink schedules buffers 250 ms early through
`GstBaseSink`'s timestamp offset. Synchronization stays enabled. Source
timestamps, running times, the video schedule and both formats stay the
same. Each PCM buffer must fit in 100 ms (19,200 bytes), advance the
timeline and end at most 350 ms ahead of the clock. The sink keeps no
additional queue. A clipped buffer at a seek or the end of a segment
can contain one extra stereo pair. Its duration still describes whole
pairs. Allow up to 22 µs between its computed end and the next running
time or segment end. The [12-second clip](../cues.sh) can deliver
2,304,004 PCM bytes including that final silent pair.

The silent receiver owns a bounded queue and the presentation clock.
Hold both on pause. Audio EOS can arrive 250 ms before the last sample
is due. Drain through the last running time plus its duration. On seek
or stop, invalidate the old connection and clear pending PCM before
restarting. Closing a socket cannot retract bytes already delivered.
Discard interrupted streams and partial records. A fresh segment starts
with discontinuity and may reset running time to zero.

## Host checks

Run `python3 -BI web/gpu/tests/gst/sinks/test.py` under the foreground
scratch wrapper. Compare `--timed --mp4` with `--ahead --mp4` to measure
delivery against the pipeline clock and exercise pause, resume, flushing
seek and stop. Both use the same generated three-second H.264 and AAC
clip. Omit `--mp4` for the shorter tests. Substitute `--cues` for
`--mp4` to check all 288 tagged frames, 12 alternating chirps, quiet
intervals, and the clipped final AAC block in the longer fixture.

To generate just the test card, run `bash web/gpu/tests/gst/cues.sh`
under the same wrapper. It verifies the pinned encoder and decode and
writes `$TMPDIR/cues.mp4`. An optional argument names a new MP4 inside
the private scratch directory. Read the frame number in decimal, or
sample nine luma values at row 32, columns 64 through 256 in steps
of 24. Values above 128 represent one, most significant bit first.
Each flash starts 500 ms into a second and lasts three frames. Read
row 90 at column 48 on even seconds and 272 on odd seconds. The 125 ms
chirp follows the same left/right pattern.

The host tests use an isolated registry, temporary socket paths and the
local user in a test copy. They never start a browser or run ARM code.
