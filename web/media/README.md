# Playback in the offline M60 guest

This experiment connects the ordinary ARM WPE WebKit build to Lumo's
video compositor and the Base sound worker. The installed Web Engine
and the installed system exclude it. Keep its controller,
media plug-in, generated apps and Base overlay inside a disposable
guest. All of the tests use synthetic media.

For the current comparisons see [direct and fragmented input](../../docs/changes/web-streaming.md),
[independent controls and picture](../gpu/tests/gst/planes/README.md)
and [shared pictures between Base and the renderer](pool/README.md).

## Ownership and timing

* Only Base can authorize playback. The guest build selects one app,
  either the generated video check or Litefin with its local mock
  library. A foreground visit needs a real remote OK, a matching
  ticket, the graphics worker and a pair of streams with a common
  pipeline, group and running-time origin. There is no media command
  from JavaScript. A page event can withdraw a presentation. Back or
  a menu covering the page cancels an unused Play request. In Litefin,
  Back also interrupts a start that has received PLAYING but has yet
  to present its first picture. After both streams stop and the return
  page reaches the display, a fresh OK can start another movie.
* WebKit uses GStreamer's software H.264 and AAC decoders. The
  [two sinks](sink/README.md) emit validated I420 and stereo PCM on
  separate, per-visit Unix sockets. The Web process cannot open the
  Mali device, the TV layer or an audio output. The offline fixture
  permits a zero peer PID between sibling namespaces only with one
  Web process and an exclusive visit mount. It refuses online apps
  and account storage. Only the [loopback comparison](loopback/README.md)
  lets WebKit's network worker reach a single guest test helper.
* The [viewer](reader/view.h) combines validated records, controls and
  ordinary page updates on one pipe. Base checks identities, phases,
  packet bounds and timestamps again in [track.rs](visit/track.rs).
  It issues a new sound grant on a matching start, resume or completed
  seek. Flushing either stream interrupts the old grant immediately.
  A slow partner cannot make an earlier packet current again.
  On a video segment change the viewer drops pending paints. After
  the next picture it forwards the first fresh paint even if it
  looks identical. This keeps a subtitle visible when a paused seek
  lands within the same cue without carrying the old line to a
  different scene.
* The [worker](base/output.rs) shares the TV's normal routing and
  amplifier policy. The early startup experiment retires the old
  decoder, writes generated silence with both outputs closed and
  measures at least 32 ms of progress before releasing the pending
  picture. The reader can still receive PCM and control updates during
  that time. It keeps at most one pending video presentation. Frame
  numbers retain gaps when one supersedes another.
* Opening sound still requires a new video sample at the display
  exchange. A control repaint or a repeated slot cannot renew it.
  There are two seconds to start and 350 ms between fresh exchanges.
  A pause freezes the worker's measured position. Unheard samples can
  resume once, after a fresh presentation. A seek discards them.
  The worker also checks ownership independently of the TV loop.
  A menu covering active playback withdraws the grant before drawing
  its first frame and wakes the sound worker immediately. This wake
  carries no media or authority. It closes the player and leaves the
  user at Apps after dismissing the menu.
* The audio sink advertises a `GstAudioClock` and sends
  `GST_MESSAGE_CLOCK_PROVIDE` after the transition from READY to PAUSED.
  This matters with WebKit's nested audio bin. The selected pipeline
  can then schedule video against measured audio position. See
  [GStreamer clock selection](https://gstreamer.freedesktop.org/documentation/additional/design/clocks.html)
  and [bin message handling](https://gstreamer.freedesktop.org/documentation/gstreamer/gstbin.html).
  A bounded advance after a pause lets the first fresh frame arrive
  before the clock restarts. End of audio permits a bounded video tail.
* Both streams can reach a natural end without closing the app.
  A replay needs another remote OK. Flushing keeps the same track IDs
  and advances the segment IDs. Fresh sockets require new track and
  segment IDs. The next pair can preroll while the previous output
  closes. The worker must confirm that closure before another grant.
  Inside Litefin, Back can dismiss controls or close the player.
  The first STOP or withdrawal within two seconds of Back interrupts
  the old segment. Both stops and an exchanged return page must then
  arrive within two seconds. A new player requires a fresh OK, a newer
  pipeline and a new matched pair. A seek before the first PLAYING on
  that player cannot borrow the paused player's 50 ms advance. Any
  other stop, exit or loss of the output route remains terminal.
* The reverse path shares the remote's nonblocking input pipe. A byte
  outside UTF-8 introduces one 32-byte clock record. The viewer can
  forward it only to the current PCM socket. A full socket can drop a
  whole measurement. A partial send ends the visit. The last measurement
  gets another opportunity every 30 ms while the tail is active. A
  duplicate cannot extend the tail. The clock never substitutes elapsed
  wall time for missing speaker progress during the movie.
  Independently, the worker checks the age of the timer read before
  opening the gate or writing PCM. Video progress cannot extend a
  stale timer reply.

## Reproduce the checks

From the project root on the development host run

```sh
"$HOME/AIControl/scripts/project_step.py" bash web/media/check.sh
```

This runs the GLib receiver, delayed and immediate control paints,
the plug-in, the clock with direct
`playbin` and wrapped `playbin3`, the key and feedback stream with
sanitizers, and the independently prepared Rust variants. It needs
the project's verified sources, the normal Rust and font inputs, Clang,
GLib, GStreamer development files and the host Python GStreamer
bindings including `GstCheck`. The [resume checks](sink/README.md#the-first-picture-after-a-pause)
use a controlled clock to interrupt a pending picture. No speaker or TV
connection is used.

The [existing ARM fixture](../gpu/tests/gst/README.md) prepares the
isolated platform, SDK, GPU window and decoder dependencies in a single
private foreground step. From the prepared window build directory run
`bash "$repo/web/gpu/tests/gst/trial.sh" MODE` once per empty output
directory. Use one of the following controls.

| MODE | Purpose |
| --- | --- |
| `platform-preview-cues` | Validate both tracks and submit only pictures. |
| `platform-tracks-cues` | Connect the sound worker with system-clock scheduling. |
| `platform-clock-cues` | Use the measured PCM clock with the same generated card. |
| `platform-clock-litefin-ui` | Exercise the publisher's player and controls with the generated library. |
| `platform-clock-litefin-direct` | Let the same player load the generated file through the app scheme, without a Blob. |
| `platform-clock-litefin-https` | Move the clip to an isolated HTTPS fixture and test resume and rejection of an unrelated issuer. |
| `platform-clock-litefin-stream` | Use playbin3 for the same [private HTTPS origin](loopback/README.md). Interrupt startup or a running movie without spooling to a file. |
| `platform-clock-mse` | Feed the same 288 pictures and stereo cues as twelve movie fragments through Media Source Extensions. |
| `platform-clock-mse-managed` | Add the test page's buffer monitor, with no delayed fragment. |
| `platform-clock-mse-delay` | Withhold fragment four, with no monitor. This reproduces the original loss of playback. |
| `platform-clock-mse-refill` | Withhold the same fragment with the monitor running. |
| `platform-clock-mse-timeout` | Never deliver fragment four. Check the bounded failure and teardown. |
| `platform-clock-size` | Set `LUMO_PATTERN_WIDTH` to 320, 640, 1280 or 1920 for a matched three-second card. |
| `platform-clock-captions` | Show two native WebKit subtitle cues over the numbered film. Compare the timing of the upper layer with the movie. |
| `platform-clock-drift` | One continuous [four-minute card](drift.sh) with 5,760 numbered pictures and 240 alternating cues. |
| `platform-clock-range` | Load the same four-minute MP4 directly, then seek with the browser and check partial responses. |

The preview and tracks variants also accept the `litefin-ui` and
`size` suffixes. Clock builds default to zero presentation lead.
`LUMO_VIDEO_LEAD_MS` allows a whole number from 0 through 40 for a
separate latency experiment. It changes scheduling only. It does not
change timestamps, add progress or grant the speaker earlier.

For a single-package comparison use the
[fixture guard](fixture/bind.py) on a fresh copy of the controller.
Keep the trial output and the copy in the same private project step.
Set `trial` to the staged directory containing `fixture.lwa`, `sum`
and `engine.json`. Use the app ID and package SHA-256 from an
independent review of that fixture. Taking the expected value from
the same `sum` would approve whatever happened to be staged.

```sh
controller="$TMPDIR/controller"
mkdir -m700 "$controller"
cp -R "$repo"/{web,line} "$controller/"
python3 -BI "$repo/web/media/fixture/bind.py" "$controller" "$trial" "$app" "$approved_sha256"
export LUMO_WEB_RECEIPT="$trial/engine.json"
```

Build the copied controller with this receipt. Use a fresh empty
guest store. The controller checks the app ID, offline status, receipt
and package digest whenever it verifies the assets, including on
reopening a disabled app. A different build of the same title needs
its own controller. The [host test](fixture/test.py) compares the
ordinary and restricted controllers for both fixture IDs and tries
an altered receipt. Run it with `python3 -BI` in a fresh project step.
The guard is for isolated comparisons and does not change the
installed app store.

Preview can use the matching graphics-enabled Base.
For tracks and clock, in the same private step copy the clean `base`,
`line`, `start` and `home/src/settings/m60-d1.txt` preserving the
layout beneath `$TMPDIR/audioguest`. Prepare the copy with

```sh
python3 -BI "$repo/web/media/visit/inject.py" --prime --clock --sync-start "$TMPDIR/audioguest"
```

Add `--litefin` only for that fixture. Omit `--clock` and
`--sync-start` for the tracks control. Omitting `--prime` with
`--sync-start` is rejected. Build only the copied `lumo-base` for
the ARM guest. The preparer checks the scratch path, ownership, source
fingerprints and injection sites before changing the copy. No production
build selects this overlay.

For the separate [movie window comparison](../gpu/tests/gst/planes/README.md#clocked-movie-window)
start from a fresh copy and use the planes preparer instead. It applies
the clocked visit itself. That guest gives the movie its own EGL window
and keeps controls on the 1080p menu layer.

For the caption test, select `--movie-height 720 --captions` in that
preparer and `platform-clock-captions` in the viewer. The [two
cues](../gpu/tests/gst/captions.js) use a showing text track and
WebKit's own layout. A yellow line is due over pictures 24–71 and
a cyan one over 156–215. Record the cue event, changed WebKit paint,
strip submission and first visible color separately. Only the panel
number identifies the movie picture after a seek. A viewer counter
also includes earlier segments and preroll.

The normal caption test forwards each changed paint immediately.
For the control, rebuild only that viewer with
`LUMO_CAPTION_WAIT_MS=125` to use the same timer as Litefin's
animated controls. The comparison changes no timestamps. Pause near
41 and wait for a fixed picture. After resuming, press Right near 55
and Left near 186. Check for the right color on 168 and 48, the
disappearance of the previous line, the natural end and both audio
outputs. This fixture covers generated bottom subtitles. Other cue
positions, downloaded tracks and Litefin's subtitle selector remain
separate work.

Boot a fresh offline M60 card with the paired temporary binaries.
Use virtual phone events to open Hub, Apps and the selected fixture.
For the control sequence press OK, pause near frame 50, wait, resume,
then move Right near 83 and Left near 136. Use Left near 126 on
Litefin with controls hidden. Count visible numbers and matching channel
bursts at the emulated speaker and optical taps, independently of GPU
exchange counts. Check the end event, exit, worker cleanup, reference
card and graphics rejection counters. The [observations](../../docs/changes/web-graphics.md)
separate these experiments from measurements on the set.

For a return to the title page, request Back near picture 92. Check
that the movie is gone, Litefin is still foreground and a new OK
resumes within one second of the previous picture. Confirm progress
to the last cue and that no tap retains a second copy of a burst.
This fixture gives the app sole control over its saved position.

For the replay control press OK twice more after clean ends of the
three-second card, without closing the app. Expect three complete
sequences and nine matching channel cues. For the long run, let the
card finish without another key. The picture numbers cycle every
288 frames while timestamps continue increasing. Match each tap to
panel flash times within 250 ms and report missed cues separately.
Compare the first and last groups of 30. Do not extrapolate this
low-complexity file to a streaming bitrate or to TV performance.

For the [direct-file page](range/index.html), start with OK. Use
Right, Left and Right to jump to 183, 24 and 236 seconds. Expect
events 41, 42 and 43 only after the page reports each requested
position, then 9 at the natural end. Match the actual picture numbers
and both sound taps independently. The page has no playback grant.

This private build maps only the generated, read-only `/app/clip.mp4`.
It serves whole or single-range responses through the existing app
scheme and rejects malformed or unsatisfiable ranges. It records only
the response status and byte counts. See
[HTTP byte ranges](https://www.rfc-editor.org/rfc/rfc9110.html#section-14.1.2)
and the [WebKit 2.54.6 source](https://github.com/WebKit/WebKit/blob/wpewebkit-2.54.6/Source/WebCore/platform/graphics/gstreamer/WebKitWebSourceGStreamer.cpp).
WebKit can suspend and resume a request before a key arrives. Check
offsets and completed seeks instead of expecting one request per key.
This comparison keeps networking and profile storage disabled.

The direct Litefin check uses the same app, generated library and
Back/OK sequence as the Blob control. The player receives a direct
app URL. In the guest launcher the WPE option
`WPE_SHELL_DISABLE_MEDIA_DISK_CACHE=1` keeps automatic preload from
spooling a movie in the Web process. Verify both an actual partial
request on resume and a natural end before leaving the app.

For the [Media Source Extensions check](mse/index.html), press OK once.
The [builder](mse/build.py) uses the same encoded pictures and presented
audio as the cue card. The page feeds WebKit the initialization segment
and two one-second fragments before OK. Each further append requires the
player clock to advance. All bytes are local. Confirm twelve successful
appends, both track ends and event 9 after event 17. End of input alone
cannot prove that the browser or the TV drained its buffers.

Use separate clean guests to test starvation. In the delayed cases the
page withholds the fourth fragment after the first three appends. Only
the test injector knows when it will be released. The [monitor](mse/buffer.js)
uses contiguous playable time, including any change during a pause.
Check that both tracks pause before the buffered tail runs out. Observe
the last panel number, amplifier state and movie exchanges through the
hold. Once the fragment arrives, expect the next number and one end
per track. Repeat with OK during the hold. That choice takes priority
over a refill until another OK. Exit or a missing fragment must leave
no playing track or surviving worker. This code belongs to the test
page. It does not intercept playback in third-party apps.

See [streaming checks and limits](../../docs/changes/web-streaming.md).
