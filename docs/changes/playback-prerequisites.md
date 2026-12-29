# Playback prerequisites for Lumo TV

**M60-D1 · December 2026 · Host controls and disposable guest**

Web media and sound remain disabled in normal releases. A separate
private M60 guest runs either the generated `film-lab` page or the
[publisher's Litefin player](../../web/gpu/tests/litefin/README.md)
against a generated, offline library. No household account, physical TV
access, change to Cast or installation is part of this experiment. The
results establish no hardware playback speed, 4K or HDR support.

The [latest offline build](../../web/media/README.md) pairs the two
streams in Base, returns measured sound progress to WPE and holds the
first picture during a silent restart. It has completed pause, resume
and two seeks with generated controls, plus a separate rewind using
Litefin's own controls. See the [clock comparison and display counts](web-graphics.md#scheduling-pictures-from-the-sound-worker),
[direct reads and MediaSource](web-streaming.md) and the
[final picture transfer](web-graphics.md#sharing-the-final-picture-buffer).
The one-play and two-generation builds below are still useful as
controls. They stay out of the normal viewer.

## What worked in the guest

* The three-second H.264 and AAC clip delivered all 72 `LWV1` pictures
  and 576,000 PCM bytes. Both tracks ended at 2,999,999 µs of running
  time. Two seeks completed in the silent trial. The original custom
  sink reported video width zero to the page. The opt-in WebKit build
  reported the expected 320 pixels.
* The [longer fixture](../../web/gpu/tests/gst/cues.sh) flashes one
  side 500 ms into each second and chirps on the matching channel.
  Both virtual speaker and optical taps reproduced all 12 alternating
  cues in the one-play audio experiment. Steady panel captures contained
  267–288 distinct pictures out of 288 across runs and loads, including
  all 12 flashes. With the actual Litefin player and its own direct-play
  selection, a one-play test showed all 288 numbered frames. Both taps
  matched all 12 visible flashes. Median sound onset was 4 ms before the
  panel marker at the speaker tap and 18.25 ms before it at optical.
  This is a short guest observation and includes host capture latency.
* A separate [control page](../../web/gpu/tests/gst/controls.js) stopped
  on picture 42, resumed at 1.750 s, jumped to 8 s, returned to 3 s
  and ended at picture 287. The first combined run saw 14 flashes and
  14 matching sounds on each output. This page uses deliberate flushing
  seeks and generated silence at restart points. It cannot establish
  that the publisher's own pause and seek procedure works.
* In the silent Litefin control, Left with the controls hidden at about
  5.7 s paused the real player, sought from picture 136 to 0, restarted
  and ended at 287. A paused movie retained the same picture when Back
  hid the controls. A further Back returned to Details.
* The separate audio seek build followed Litefin's own pause, Left
  seek and restart. One delayed first load previously sent the first
  valid boundary at 2,419 ms, after the 2,000 ms start deadline. The
  guest now allows eight seconds for that specific first load without
  reserving audio. Once the first valid segment arrives, playback
  still needs a fresh displayed picture and continuous PCM within two
  seconds. The restart deadline remains two seconds from Left. A
  350 ms progress check remains active during playback.
* In the delayed control without player strips the sinks emitted
  130 and 288 pictures. The panel observer saw 414, including a jump
  from 128 to 0 and a clean end at 287. All 17 flashes matched the
  correct channels at both virtual audio taps. The median sound onset
  relative to each flash was −4.5 ms at the speaker and −13.7 ms at
  optical. This experiment only allows a single rewind in Sample 01.

See the [guest measurements](web-graphics.md) for the controls and
individual runs. The [validation recipe](../../web/gpu/tests/gst/README.md)
lists the separate trial modes and host checks.

### Sound left in the speaker path after a rewind

On M60 engine `499b4fa15a259f4b` at divisor one, send Left at picture
126, just before the sixth chirp. Observe the speaker ring before the
amplifier, the amplifier gates, the optical output and visible flashes
independently. The emulated speaker counter stops with 960 stereo pairs
already written ahead, equivalent to 20 ms at 48 kHz. In an unprimed
run, 956 of those pairs contained signal. On restart **all 960 pairs**
matched the frozen contents byte for byte. The old right-channel tail
reappeared with the amplifier enabled before the new left cue. A simple
threshold and debounce counter could mistake that for the new cue.

The [test worker](../../web/gpu/tests/gst/pcm/guest.rs) now queues
240 ms of zeros before the first real packet, starts the player with
both routes gated and returns to the normal worker loop. Permit opening
only after 32 ms of new player clock progress. Reject a wait beyond
65 ms, reserving 165 ms for the amplifier and one 10 ms worker turn.
Recheck the visit, clock and packet age. The timestamp adjustment may
consume only the known quiet lead of this generated clip. A general
player cannot discard arbitrary opening samples.

In the matched private-hook run, all 960 pairs repeated with 785
nonzero. In the rebuilt browser with upstream media code, all 960
repeated with 896 nonzero. In both tests the amplifier was muted at
both polls around the restart. Both raw speaker captures still contain
two extra partial signals around the interrupted sixth chirp. Keep these
in the report. All 17 visible flashes matched optical. In a separate
rewind just before this boundary, both sound taps matched exactly 17
flashes and there were no extra bursts. These are observations of the
emulated delay and gate timing. They cannot establish physical audibility.

## What the browser needs

The ARM headers for [WPE WebKit 2.54.6](https://wpewebkit.org/release/wpewebkit-2.54.6.html)
expose a fullscreen request without a player, frame or sink delegate.
WebKit owns the GStreamer pipeline. The reviewed [upstream source](https://wpewebkit.org/releases/wpewebkit-2.54.6.tar.xz)
and Debian patches matched the [2.54.6-1 manifest](https://deb.debian.org/debian/pool/main/w/wpewebkit/wpewebkit_2.54.6-1.dsc).
These locations are under `Source/WebCore/platform/graphics/gstreamer`.

* The [platform comparison](web-platforms.md) takes an earlier branch
  of `createVideoSink()`. WebKit can select an external GStreamer sink
  without accelerating the whole browser. With upstream media code in
  the local ARM build, Litefin rewound from frame 130 to zero and ended
  at 287. The fixed 1280 × 720 intrinsic fallback in `naturalSize()`
  still makes geometry a separate requirement. A selected sink alone
  does not guarantee correct layout.
* `MediaPlayerPrivateGStreamer.cpp` lines 3892–3895, 4468–4479 and
  4583–4609 require accelerated compositing for
  `WEBKIT_GST_CUSTOM_VIDEO_SINK`. Disabling the GL sink skips this path.
  The CPU path creates its own BGRx or BGRA sink directly.
* The [private hook](../../web/gpu/tests/gst/external.py) supplies
  `triggerRepaint` with the negotiated sample, caps and time segment.
  This retains first-frame and dimension updates while skipping the CPU
  draw for the external picture. Ordinary pages keep their existing
  renderer. The hook grants no fullscreen permission or device access.
* The [ordinary browser](../../web/stage.py) stages no loadable
  GStreamer plugins. The [private build](../../web/gpu/tests/gst/build.py)
  adds 16 pinned plugins for playback, MP4 demux, parsing, software
  H.264 and AAC decode, and conversion. WebKit needs an audio sink even
  when muted. The [test sinks](../../web/gpu/tests/gst/sinks/README.md)
  send I420 and optional 48 kHz stereo over peer-checked Unix sockets.
  Compare running times because segment numbers and source timestamps
  can differ.

## Hardware risks from the earlier player

The [earlier physical trial](cast.md#on-the-tv) reached a playing state
at zero seconds. The restart most likely came from [a cached mapping of a
buffer that only the chip may read](graphics-review.md#the-chips-decoder-and-the-memory-guard).
The points below are separate weaknesses of the same player. Five native
host tests used the verified withdrawn source based on `be79f5e` with
its recorded changes and private socket pairs. These findings refer to
that source only.

| Host observation | Required protection |
| --- | --- |
| Holding the first clock call for 2.25 s kept the caller blocked past the 2 s queue timeout. | A blocked chip request must never hold the worker responsible for TV health. Keep watchdogs intact. |
| Starting before selection waited for visibility. Starting after selection attempted the timer before the picture was ready. | Gate the first request on session ownership, a ready picture and muted outputs. |
| Silence failed both tracks after 4.5 s. Repeated zero-time replies kept both pending. A 300 ms clock reply released them. | Track actual progress separately from replies, deliberate pauses and buffering. |

The earlier paths ran synchronously through `base/src/media.rs`,
`base/src/chip.rs` and the health-reporting `base/src/worker.rs`.
Connect Web Engine to the chip's decoder only after the Cast player on
it has these protections and has passed on the TV.

## Before enabling playback in an app

1. Limit output to the active fullscreen visit. Keep network requests
   and credentials in WebKit. Bound queues by bytes and time, validate
   every segment and discard stale frames and sound on a seek.
2. Keep the [guest worker](../../web/gpu/tests/gst/pcm/guest.rs) and
   [bounded control tests](../../web/gpu/tests/gst/pcm/controls.rs)
   separate from a general player. Check repeated pause, resume, seek,
   buffering, mute and drain under the publisher's real timeline. Verify
   that exit, standby, another input, a full queue or a lost peer revoke
   access promptly and restore HDMI sound and controls. A host clock or
   virtual tap cannot confirm physical output.
3. Account separately for decoded frames, GPU draws, display exchanges,
   captured frames and samples consumed. Check long-run drift and
   failure under load. The [Web Engine plan](../web-engine-plan.md)
   tracks broader app validation.
