# Web Engine, GPU and menu handoff

This is a historical record. The [current handoff](../handoff.md)
supersedes the December 27 pause and the test schedule below.

Read the [project handoff](../handoff.md), [hardware limits](../board.md),
[graphics review](graphics-review.md), [30 fps handoff](30-fps-handoff.md)
and [Cast handoff](cast-handoff-2026-12-27.md) alongside this record.
The emulator session's handoff is in `lumo-tv-emulator/docs/HANDOFF-2026-12-27.md`.
The private companion checkout has the release
identifiers, source selection, package receipts and undo order in
`docs/lumo-web-install.md`. Keep private archives, driver, presets,
account details and device data off the public tree.

## What is on the TV

Watch is the starting page for Lumo Hub. Hub is an input independently
of the phone's Home mapping. The app setup used Litefin and Immich
Lite with separate saved sessions. These tests used no personal accounts.

1. Web had the exclusive silent slot from about 15:19 to 15:29 UTC.
   The first system update changed Base and the Web controller. The
   paired runtime upgrade installed viewer 3, WPE WebKit 2.54.6 with
   the local NEON build and a separate restricted Mali renderer. Each
   app was upgraded and verified separately. Litefin groups poster
   changes. The WebKit page still paints on the CPU. The GPU can reuse
   those pixels for motion, clipped scrolls and fades. A focus change
   need not run an animation.
2. A separate Base update enabled GPU slides of the outer Settings
   panel. Focus, Picture entry and Back still use the canvas. Both
   updates used the normal updater, with one restart each. Web checked
   ten system binaries, the running receiver bridge, runtime and both
   app digests. The final visit exited to HDMI-5 with no Web workers.
3. Cast then changed the receiver launcher and version. Its handback
   at 15:36 UTC confirmed a kept release, no pending update, HDMI-5
   1080p120 SDR, paired control, receiver idle, all ten files, live
   bridge, Web Engine and both apps matching. All three sound guards
   remained set. The PC mute monitor ended. This is the last report
   received by Web. Use the latest coordinated handoff on resumption.

**The installed viewer does not play Web audio or video.** The media
work described below uses a separate guest controller and runtime.
Cast has its own playback path. No TV-side media or decoder trial is
pending from this session. The chip decoder was left out at that time. It
has since [played on the TV](graphics-review.md#the-chips-decoder-and-the-memory-guard), and
Web apps are to use it.

## What the measurements establish

The [silent TV comparison](web-graphics.md#silent-checks-on-the-reference-tv)
includes the exact input sequence and counts. The combined status
request returned `URI_NOT_FOUND`. Separate paired input, sound,
foreground and graphics readbacks worked. The following times include
command transport and polling.

| On the set | Original | Updated |
| --- | ---: | ---: |
| Screen check to first reported frame | 6.71 s | 2.96 s |
| Litefin to first reported frame | 11.14 s | 5.56 s |
| Immich Lite to first reported frame | 9.36 s | 3.81 s |
| Screen check Right, OK, Left, OK | 7.32–9.83 s | 0.26–0.60 s |
| Settings opening, late intervals | 13 of 20 | 1 of 16 |
| Picture and Back, late intervals | 11 of 15 | 12 of 16 |

The four Screen check commands added twelve motion flips. Four Litefin
arrows gave changes in 243–263 ms with no motion flips. On a fresh
Litefin form, Down once, wait for focus to settle, then OK opened the
TV keyboard in 533 ms. Back closed it empty. Exit returned to HDMI-5.
The earlier attempt after extra arrows did not reach the keyboard.
Immich Lite Right took 2.60 s and the walk ended early. Focus, saved
login, private browsing, real library playback and visual quality still
need independent checks. Use generated content for repeatable trials.

The menu's late threshold was 1.5 nominal refresh intervals, about
25 ms. The old counter omits the first completion and changes between
CPU and GPU. It cannot establish continuous 30 fps. Both Picture/Back
walks had two intervals of at least 2.5 refreshes. Closing had only
three measured GPU intervals. Separately, Cast reported 247 of 300
fresh presentations at 24.85 Hz in its last silent 720p30 comparison.
Keep that result separate from Web and from panel measurements.

## Exact stopping point in the emulator

The interrupted comparison used isolated M60 guests, engine
`721563b79e095835`, divisor one, a fixed app fixture and a 1920×1080
RGB reference. The installed WPE library was the control. The first
private variant joined damage only when the exact union was one
rectangle. The second used a Skia region clip that preserved holes.
Both touched only the CPU drawing loop in
`NonCompositedFrameRenderer.cpp` at unit scale with identity transform,
up to 64 nonempty rectangles contained in the page. The reported
damage and transfer path were unchanged.

The run order was ordinary Litefin, ordinary Screen check, rectangular
union Litefin, rectangular union Screen check, then region Litefin.
The fifth guest exited cleanly as the parent loop stopped. There is
no region Screen check result or reverse series. The first Screen
check pair reported median queue-to-display times of 73.54 and
70.11 ms and dispatch-to-damage times of 32.11 and 30.90 ms for
20 moves. One visit per case is insufficient. Do not select a patch
from these numbers. The [previous, different experiment](web-graphics.md#does-repainting-overlapping-regions-explain-the-wait)
reversed its apparent gain when the test order changed.

To repeat after resumption, use identical host load and a frozen
engine, then reverse the complete six-visit order. The Litefin walk
was Down, seven Rights, OK, Back and seven Lefts. Require 18 settled
RGB frames. Screen check used Right, Right, Left, Left five times and
four OK presses, with 25 settled frames. Record pressure, gaps, GPU
rejections, hash equality, dispatch, damage, transfer and completed
display times. A later paint can belong to an earlier key. Verify the
expected settled state before assigning a key latency. The proposed
numeric WebKit draw timer was never built. The temporary library
variants and instrumentation were discarded. The ordinary platform
remains selected.

For Picture/Back, a [saved parent canvas](web-graphics.md#reusing-the-page-behind-picture)
did not give a repeatable benefit. A later disposable comparison
prepared a direct-store shortcut for runs of up to four pixel pairs.
Only the ARM control ran through nine round trips on a 1080p60 HDMI-1
pattern. All 18 settled pictures matched. It chose stores already
(4 ns per pair versus 6 ns by call). That run would not exercise the
new branch. The candidate was never tried in a guest or installed.
The separate helper's proposed sparse-tile comparison never ran.

## Web playback evidence retained in source

* [Pipeline and display ownership](web-graphics.md#sharing-the-final-picture-buffer)
  cover I420 transfer, three output slots, graphics grants and separate
  movie and control surfaces. The [ARM build notes](../../web/gpu/BUILD.md)
  document the initial four marker checks. Preserve both the flip
  receipt and the command grant. A delayed reader can otherwise see
  the fourth pattern in the first slot.
* [Guest playback](web-streaming.md) covers range reads, local HTTPS,
  segmented playback, pauses, seeks, end, Back and a fresh Play. The
  [media fixtures](../../web/media/README.md) and
  [GStreamer trials](../../web/gpu/tests/gst/README.md) use synthetic
  media only. The private tools `web_loading_check.py`,
  `web_stream_back.py`, `web_caption_check.py` and `web_movie_meter.py`
  check actual outcomes. Preserve their negative cases and tests.
* Litefin's optional `platform-clock-litefin-info` fixture exercises a
  generated playback profile and start ticks via loopback HTTPS. The
  staged guest completed interrupted play, Back, a fresh range request
  and all 12 cues on each tap. The untrusted case produced zero HTTP
  requests and no media. Verify the integrated builder from clean
  inputs separately. Guest tests have no real account or server token.
* In two 24 fps caption controls the mixer and panel each saw all
  288 frame numbers, with 576 GPU passes and 12 matched audio events
  per tap. Another run saw all mixer numbers while the panel observer
  missed number 152. Retain both observations and keep strict panel
  failure reporting. Never infer panel delivery from submissions.
* For [subtitle scheduling](web-streaming.md#checking-the-playback-clock),
  the target on/off frames were 24/72 and 156/216. Choosing the next
  valid cue start alone gave 30/76 and 161/220. Adding a main-loop
  wake checked against the actual media clock gave 26/73 and 157/217
  in one run. The first start varied in other runs. Neither change is
  in the installed library. A proposed numeric trace and bounded
  retry comparison were prepared in memory only.
* With a 640×360 raw stream, WebKit initially reported 1280×720 to
  the page. A private check of negotiated sink caps after preroll
  corrected subsequent reports. The first resize was still wrong.
  Moving that check before ready-state notification and comparing
  suppression of the placeholder were ideas only. Check rotation,
  pixel aspect ratio and first-frame visibility before adopting either.

## Follow-up checks

1. Establish a common 30 fps measurement. Count distinct accepted
   pages and edge spacing during intended motion, first-frame waits,
   long gaps and CPU/GPU handoffs. Keep source resolution, composition
   surface, HDMI timing and final display target separate. Repeat at
   1080p and UHD targets. Neither a 120 Hz input nor a 1080p UI
   establishes a 4K decode or presentation result.
2. Coordinate with Review on outer panel texture reuse, mixed-path
   timing and CPU paint coalescing. Web was covering Picture/Back,
   page drawing, scroll and movie presentation. Cast owns receiver
   timing and the emulator session owns the per-layer observer. No
   future reservations survive the stop. Check other sessions' current
   handoffs before editing overlapping files.
3. Localize the delay before changing more code. Compare the first
   affected frame and the settled state for each arrow. Split page
   work from upload, GPU completion and display acceptance. For the
   inner menu check the selected layer writer and measure initial draw,
   slide, exchange and handoff independently. Preserve HDMI transparency,
   changed labels, lazy panel initialization and prompt cancellation.
4. Extend the numbered guest movie to 30 fps with matched 360p, 720p
   and 1080p sources and controls both visible and hidden. Check
   every number, independent sound taps, pause, seek, Back, clean
   shutdown and return to input. Keep WPE media development separate
   from the ordinary install. Do not enable it solely on the strength
   of the 24 fps or Cast results.
5. Recreate disposable inputs with the project's foreground scratch
   wrapper. Run the focused checks below before wider integration.
   The latest combined host pass was interrupted by a temporary
   missing language input while the shared checkout changed. The
   frozen checks do not certify the present tree. No commit was made.

Host targets are `make test-web`, `make check-hub-release`,
`make test-base`, `make test-hub`, `make test-home` and
`make test-manager`. Focused checks include
`web/gpu/tests/litefin/check-info.py`, the Litefin fixture test with
its pinned package, both host modes of `web/media/loopback/build.sh`,
`web/gpu/tests/scroll_clip.sh`, `web/media/pool/check.sh`, the caption
strip checks and the companion `test_web_*.py` suite. Keep all guests
headless. The source checkout has concurrent changes and untracked
files belonging to several sessions. Preserve them. No scratch image,
compiler output, private probe or terminal session is required to resume.

Any later TV work requires an explicit release of the hold, a coordinated
exclusive slot and the current [board procedure](../board.md). Retain
the sound restriction until the owner permits audio tests. Recheck actual release
and sound guards before any operation. Protect normal startup and
owner access. Never deploy from this historical note alone.
