# Smooth 30 fps across Cast, menus and apps

This is a historical record. The [current handoff](../handoff.md)
supersedes the December 27 pause and the test schedule below.

Testing paused on December 27. Check the current procedure and
owner instructions before resuming any work on the set.

The goal is smooth 30 fps playback and animation at all resolutions
across Chromecast, every menu and every app. **The goal remains open.**
Nothing started for this goal was installed. Keep each experiment
independent. There are many uncommitted and untracked files from
multiple sessions. Preserve them and reconstruct controls from the
release archives instead of building the entire working tree.

## Last known physical state

At 15:36 UTC the TV had kept `3d063de822b2` with no pending update.
HDMI-5 was back at 1080p120 SDR. The paired remote, fresh owner login,
all ten files, running Cast library, Web runtime and both enabled app
digests verified. Cast was idle, browser app workers had exited and
the clip server was closed. No one assessed the room or panel directly.

TV speakers were already off. Review muted the PC's Lumo TV HDMI output
and Cast muted the optical soundbar. Both stayed muted. The temporary
PC monitor exited after handback. Startup clears TV mute and some
outputs bypass it. Keep silence until the owner permits audio tests.
If physical testing resumes, coordinate a single slot, recheck the
actual baseline and all three audio paths, and use video-only clips.
Follow the [board procedure](../board.md#when-a-change-is-allowed),
including the guest and external rollback checks and separate advance
notices before restarts and input interruptions.

| Kept step | Change | Previous system |
| --- | --- | --- |
| `a2333d1a1738` | Hub and Web support, then viewer 3 and two app updates separately | `fcdfe79587ee` |
| `118df28ff87e` | GPU Settings slide | `a2333d1a1738` |
| `3d063de822b2` | Cast shared picture launcher | `118df28ff87e` |

The last archive's root revision and patch select Web and Base.
Its separate `receiver/` sources select Cast. See the
[build instructions](../../web/gpu/BUILD.md) and private archive
`build.txt`. Keep the Web engine and app receipts from the first step.
The inverse in the final archive restores the immediately preceding
system. Later reversals must preserve the other installed components
and respect app and engine compatibility. See the private
`lumo-tv-vizio/docs/handoff.md`, `lumo-web-install.md` and
`cast-on-lumo.md` for exact receipts and reversal order.

## Observations that matter for 30 fps

* [Silent Cast comparison](cast.md#shared-pictures-on-the-tv).
  With the same ten-second 720p30 video, fresh exchanges improved
  from 202 to 247 of 300, or 20.20 to 24.85 per second. All 300 decoded
  with zero peak arrival lag. There were still 53 gaps over 50 ms and
  a 166 ms worst gap. Thirty control updates sent 181.7 MB. Test the
  cost of controls separately from decoding. The 720p60 control rose
  from 285 to 370 of 600 and lag fell from 4.410 to 3.066 seconds.
  These were single runs with no audio track, using an elapsed clock.
* [Native Settings](web-graphics.md#settings-over-hdmi-5). Opening three
  times went from 13 of 20 intervals at least 1.5 refreshes long to one
  of 16. Focus moves missed none. Entering Picture and returning used
  the CPU and had 12 of 16 such intervals. Three closes recorded only
  six GPU exchanges, three CPU exchanges and three same-path intervals.
  Two of the three were long. Neither opening nor closing has a complete
  measurement across switches on the installed release.
* [Installed Web apps](web-graphics.md#silent-checks-on-the-reference-tv).
  Litefin reached its first frame in about 5.5 seconds and Immich Lite in
  3.8 seconds. In a fresh Litefin visit, Down, a wait, then OK opened the
  TV keyboard. No sign-in was used. Launch speed gives no evidence for
  30 fps video. Normal Web playback still requires integration.

Record source dimensions and rate, drawing layer, selected input and
panel evidence separately. Cast selects its own internal route. Its
software H.264 path currently has a 1080p visible ceiling. Both Cast
and the menu draw into 1920 × 1080 layers. The active HDMI source can
be 4K, but changing it before selecting Cast cannot establish 4K Cast
support. The physical scaler target during Cast playback remains
unverified. Do not infer panel timing from software exchanges.

## Review session changes still in the workspace

1. **Menu texture reuse.** In `base/src/graphics/renderer/panel.rs`
   the worker retains one acknowledged image. An identical allocation
   takes the fast path. A newly allocated print can reuse the texture
   only if bounds and every pixel match. At rest the view releases its
   print, so Exit used to resend 672 × 956 × 4 bytes even for an
   unchanged page. The possible saving is 2,569,728 bytes per hit.
   The cost is one retained image and a comparison on new prints.
   The TV loop still checks offer identity, cancellation, slot order
   and its 33.366 ms deadline. No measured speedup yet.
   `base/src/graphics/renderer/panel/tests.rs` now expects an equal
   fresh print to send only move command 15 and a one-pixel change to
   send upload 14 before 15. The Rust checks pass. Not measured in memory
   or in a guest: since `0f4e97db91b3` the processor draws Settings, see
   [the canvas at the pace of the panel](graphics-review.md#the-canvas-at-the-pace-of-the-panel).
2. **Cadence measurement.** `base/src/screen/timing.rs` adds a
   `handoff` group to `lumo-base graphics` and a mixed path regression.
   The other fields stay intact. For each active action sum deltas of
   `burst`, `gpu_burst` and `handoff`. Divide total microseconds by
   intervals when nonzero. Never subtract lifetime maxima. At 59.94 Hz,
   `missed_one` includes a normal two-refresh step. `missed_two` begins
   at 41.7075 ms, rounded to three refreshes. Also report 60 ms stalls,
   failed exchanges and final clear. Idle, movies and initial key latency
   are outside these counters. Measure the first visible change separately.
   The Rust checks pass, and the counters are in the release.
3. **Comparisons.** The private `tools/web_graphics_check.py` now sums
   the disjoint intervals and labels legacy results incomplete. Four
   synthetic tests in `tools/test_web_graphics.py` passed. The public
   [menu baseline](../../web/gpu/tests/menu-baseline/README.md) preparation
   uses the pinned CPU archive's timing file so the historical tree
   stays unchanged. The extracted file matched `20f892ffe643`. The full
   baseline test needs rerunning after this edit.

## Follow-up checks

1. Start with the [project instructions](../../AGENTS.md). Use
   `project_step.py` for each foreground build or test, the offline
   vendor configuration, and private scratch for guest assets. Run
   `python3 -BI web/gpu/tests/menu-baseline/test.py`, the private
   `tools/test_web_graphics.py`, Base formatting, Clippy and
   `cargo test --offline --locked --manifest-path base/Cargo.toml --features menu-gpu --lib`.
   Check the non-GPU build too. Apply the new panel test to the archived
   worker in scratch and verify it fails on the duplicate upload. Check
   the changed worker, including cancellation, deadline fallback, slot
   wrap and renderer loss.
2. Recreate the disconnected M60 guest using the verified Web kit.
   The established menu comparison used engine `721563b79e095835`
   and the viewer 3 payload with 148 files. No previous scratch
   directory, running monitor or prepared menu package is available.
   Compare the timing-only build with the same build plus texture reuse.
   Count uploads, bytes, memory, intervals and pixel matches. Use
   Menu, Down twice, OK, Back, Exit, then two Menu and Exit pairs.
   Confirm the original HDMI pattern after every Exit. Include changed
   clock, changed focus, interrupted close and overlays. Verify both
   control and candidate before drawing conclusions about cadence.
3. Cover the input chooser, keyboard, pairing, notices, volume, Hub,
   static and animated app pages, and menus over movies. Exercise
   SD, 720p, 1080p and UHD input patterns where supported. For movies
   count unique samples, gaps, first and final progress, elapsed time
   and lag. A repeated frame or a controls redraw cannot count as a new
   picture. Keep static screens idle. Preserve native source timing for
   lower-rate content.
4. Read `cast-handoff-2026-12-27.md` in this directory and the final
   entry in the private `lumo-tv-vizio/docs/cast-on-lumo.md`. Coordinate
   with Cast on changed control rows, source sizes and separate decoder
   work. The proposed 1080p second texture
   bank check never ran. Keep the [Level 3.1 limitation](graphics-review.md#level-31-in-the-disconnected-receiver)
   out of production. It blocked a working 720p30 MediaSource stream.
   Movies go through [the chip's decoder](graphics-review.md#the-chips-decoder-and-the-memory-guard).
   Only the old player build stays withdrawn.
5. Web owns Picture and Back, browser paint and app playback. Read
   `web-handoff-2026-12-27.md` in this directory. One review idea is to
   skip unchanged landscape redraws behind Settings or Inputs while
   retaining the latest Web frame for uncovering. Test ticket, source,
   clock and loading changes against a full canvas. No shared change
   was made. Overlapping draws with identical overlays passed isolated
   host checks only. Establish that a third sample is actually available
   before considering it. The emulator session's handoff is in
   `lumo-tv-emulator/docs/HANDOFF-2026-12-27.md`.

The review session stopped before building either new candidate. All
its helpers stopped, its temporary files were removed and it has no
queued work. No commit or push was made.
