# Cast handoff · December 27, 2026

This is a historical record. The [current handoff](../handoff.md)
supersedes the December 27 schedule. The tests ended with the
receiver idle and the temporary clip server closed.

See the [whole-project handoff](30-fps-handoff.md) for the parallel
menu and Web work. The [graphics review](graphics-review.md) and
[change record](cast.md#shared-pictures-on-the-tv) explain the
measurements. This note records where the Cast work stopped.

## Last verified on the TV

At handback around 15:36 UTC the M60-D1 had kept `3d063de822b2` with
nothing pending. HDMI-5 was back at 1080p120 SDR. TV speakers were
already off. The PC HDMI output and optical soundbar were muted for
testing and **both remain muted at last check**. The PC mute monitor
exited after handback. The existing TV-only firewall rule was left
in place. No camera or microphone was used.

The update changed the Cast launcher and system version. It kept the
Web runtime and apps from `a2333d1a1738`, the GPU Settings work from
`118df28ff87e`, the receiver library and the decoder notice. Fresh
owner access, paired control, all ten files, the running library,
graphics readback, runtime and both enabled app digests checked out.
Cast was idle. The inverse restores `118df28ff87e`. The earlier
`1c246e3aa8d1` package supplied the launcher on an older system.
The current checkout contains other experiments and several people's
uncommitted work. Reconstruct each control from its own archive.

## Where playback falls short

Each row is one ten-second H.264 movie with the audio track removed.
Both plays of each source used identical compressed pictures and
timestamps. The numbers count successful exchanges of new pictures,
excluding redraws of controls. No one measured physical panel cadence
or lip sync. All eight sampled queue readings were zero stereo frames.

| Source | Previous → kept fresh pictures | Kept rate | Kept gaps over 50 ms | Worst gap | Peak arrival lag |
| --- | ---: | ---: | ---: | ---: | ---: |
| 720p30 | 202 → 247 of 300 | 24.85/s | 53 | 166 ms | 0 ms |
| 720p60 | 285 → 370 of 600 | 28.17/s | 62 | 160 ms | 3,066 ms |

**Smooth 30 fps is still open.** At 30 fps all 300 pictures decoded
on time by the arrival counter, but 53 never got a fresh exchange.
The renderer received 181.7 MB across 30 control page changes. Test
the cost of these updates first. At 60 fps the mean decode job took
19.19 ms against a 16.67 ms frame interval. The first to last exchange
spanned 13.10 seconds. Treat sustained decoder pressure separately.
The earlier hardware decoder trial restarted the TV unexpectedly. Only that
build, `cast-playback-1e3f1dbb61da`, stays withdrawn. The decoder itself has
since [played on the TV](graphics-review.md#the-chips-decoder-and-the-memory-guard), and Cast
has to use it.

## Work in progress at the stop

* **Partial control uploads.** The proposed launcher keeps the original
  page coordinates and sends up to two changed strips. Both must complete
  within one two-second deadline. Reuse the comparison page only after
  both succeed. See [the mechanism](cast-presentation.md#replacing-just-the-changed-rows-of-a-control-page).
  The public deadline changes are in `cast/src/gpu/movie.rs` and
  `pipes.rs`. The isolated candidate lives in the private
  `tests/cast_partial_rows.patch`. The helper passed 20 focused Rust
  tests, the C dispatcher test, formatting, Clippy and both patch orders.
  The source reconstruction also matched. The complete public and
  reconstructed suites, ARM packaging, paired guest update, reversal
  and TV trial were **never started for this candidate**. There is no
  new qualified release. Keep the failed-draw pending-page fix separate.
* **Measurement.** Private `tools/cast_delivery.py` and its five tests
  checked the four previous readings. For a partial transfer require
  the crop counters, zero page reads on the presentation thread and
  consistent picture totals. A sender reporting completion alone can
  hide dropped frames and an extended playback time.
* **Resolution coverage.** Private `tools/cast_sizes.py` and
  `tests/test_cast_sizes.py` are unfinished drafts. The digest table
  is empty. No media was generated or verified with them. Planned
  sources are 360p, 480p, 540p, 576p, 720p and 1080p at 30 fps.
  Keep the original silent 720p clips for continuity. Cast uses the
  internal input and a 1920×1080 graphics surface regardless of the
  previous HDMI timing. Separate source size, render surface and final
  display scaling. Native 4K decoding is outside this software path.
* **Decoder catch-up.** The proposed change specifically for silent,
  high-rate input was a discussion and in-memory draft only. No
  `cast_silent_catchup.patch` was saved or tested. Existing
  [audio-clock experiments](cast-presentation.md#when-decoding-falls-behind-sound)
  and smaller EGL surfaces are separate guest results.

## Follow-up checks

1. Read the [board rules](../board.md#when-a-change-is-allowed) and
   private `lumo-tv-vizio/docs/cast-on-lumo.md` section “Cast at the
   owner stop”. Preserve the split Base and receiver source snapshots.
   Check the actual starting release before selecting any upgrade.
2. Finish and verify the silent fixtures in disposable scratch. Establish
   the kept build's baseline across the source sizes. Record first and
   last picture, fresh count, long gaps, elapsed span, end lag and
   control bytes. Count unreadable or missed guest observations separately.
3. Validate only the partial upload change against the same baseline.
   Verify the exact inverse in an isolated paired guest before considering
   the TV. Compare matched clips and page activity. A reduction in bytes
   alone cannot establish smoother playback.
4. Any later TV use needs coordination with Web, Review and Emulator.
   Retain the no-sound instruction until the owner permits audio tests. Recheck all
   three audio paths and use clips without an audio stream. TV mute
   resets on startup and does not cover every output. Give separate
   ten-second warnings before a restart and before interrupting HDMI.
   Return to the original input, close the temporary listener, verify
   the retained version and report the slot handback and mute state.
