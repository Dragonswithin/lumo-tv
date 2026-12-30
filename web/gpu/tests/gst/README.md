# Private offline Web media experiment

Each fixture admits one app in a disposable M60 guest. It runs the
synthetic `film-lab` page or the pinned [Litefin client](../litefin)
with generated local responses. The test launcher refuses online apps,
saved login and other apps. No browser process gets a GPU or audio device. Normal
releases have Web media and sound disabled. These tests require no
physical TV access and provide no installation path.

The [paired audio and video experiment](../../../media/README.md) adds
`platform-preview-`, `platform-tracks-` and `platform-clock-` modes
with `cues`, `litefin-ui` or `size` as the suffix. These modes use the
unmodified platform media sources, a different pair of sinks and a
separate Base test build. Use the linked instructions for that build.
The clock build also accepts `platform-clock-drift` for a continuous
four-minute clip, `platform-clock-range` for direct seeks on that file,
`platform-clock-litefin-direct` for a direct load by the publisher,
`platform-clock-litefin-https` for the separate [loopback test](../../../media/loopback/README.md),
`platform-clock-litefin-stream` for playbin3 with the same loopback
fixture and in-memory buffering,
`platform-clock-litefin-info` for the same pipeline with a synthetic
[PlaybackInfo request](../../../media/loopback/README.md#playbackinfo-before-the-movie), and
`platform-clock-mse` for twelve separately appended fragments.
The [buffering cases](../../../media/README.md) add `-managed`, `-delay`,
`-refill` or `-timeout` to the MSE mode. Use a fresh guest for each.
The earlier one-play and seek controls follow below.

## Trial modes

[trial.sh](trial.sh) stages one mode per scratch build. The local H.264
video is 24 fps SDR with stereo AAC. The first seven modes use the same
three-second 320 × 180 MP4. The others use [12 seconds of numbered
frames and alternating channel cues](cues.sh) or its shorter
[resolution control](resolution.sh).

| Mode | What changes |
| --- | --- |
| `control` | Standard WPE video sink and silent PCM counter |
| `sink` | WPE custom sink setting selects `lumoframes` through accelerated compositing |
| `diagnostic` | Same as `sink` with private GStreamer warnings |
| `timed` | Same as `sink` with frame timestamps and silent PCM records |
| `external` | Private WPE hook selects `lumoframes` with page acceleration disabled |
| `external-timed` | Adds timing and PCM records to `external` |
| `external-ahead` | Schedules PCM delivery 250 ms early while preserving media timestamps |
| `external-cues` | Exercises early delivery with the longer clip and a silent reader |
| `external-pcm` | Forwards the long clip to the separately built, one-play guest worker |
| `external-controls` | Uses a generated page and fresh segments for pause, resume and two seeks |
| `external-size` | Same 72 tagged frames at four sizes with silent PCM collection |
| `external-litefin` | Opens Sample 01 in the publisher's player with a silent reader |
| `external-litefin-pcm` | Plays Sample 01 with the one-play guest worker |
| `external-litefin-ui` | Adds the player's own translucent title and transport controls |
| `external-litefin-ui-pcm` | Combines the player strips with the one-play worker |
| `external-litefin-seek` | Tests one real Left seek back to zero with a second audio generation |
| `external-litefin-ui-seek` | Adds Litefin's own player controls to the same seek and audio trial |

For every row from `external-ahead` through `external-litefin-ui-seek`,
keep the suffix and compare three browser builds. Use identical media,
keys, guest clock and the same argument to the audio test below.

| Prefix | WPE 2.54.6 input | Video path |
| --- | --- | --- |
| `external-` | [Local build](../wpe-build/README.md) in `$TMPDIR/wpe-external` | The [sample hook](external.py) reports the first sample, dimensions and timing. Only this build uses `LUMO_WPE_EXTERNAL=1`. |
| `autoplug-` | Four unchanged files compared to the ordinary SDK | WebKit's built-in hole-punch route lets playbin select the ranked [private sink](sinks/README.md). |
| `platform-` | Local `--platform` build in `$TMPDIR/wpe-platform`. The recorded runs used upstream media sources. The build now adds [our patches](../wpe-build/README.md#the-library-on-the-tv). | Same automatic sink selection, without the sample hook in WebKit. |

[engine.py](engine.py) verifies the complete four-file local build,
hashes, variant markers and imports. The automatic selection experiment
sets the quirk and sink rank only for this isolated client. Never apply
them to a normal browser. See the [platform comparison](../../../../docs/changes/web-platforms.md)
for the intrinsic size limitation and control tests. The ordinary
browser root lacks loadable GStreamer plugins.

## Validation

From the checkout with cached inputs, run the native checks in private
scratch. The [sink tests](sinks/test.py) use an isolated registry. The
[worker tests](pcm/test.sh) use a disposable source copy.

Define [`lumo_web_check`](../../../README.md#private-scratch-for-host-checks) in this shell first.

```sh
lumo_web_check bash -eu -c '
    lab=web/gpu/tests/gst
    cc -std=c11 -Wall -Wextra -Werror "$lab/check-timing.c" -o "$TMPDIR/timing" \
        $(pkg-config --cflags --libs glib-2.0)
    "$TMPDIR/timing"
    cc -std=c11 -Wall -Wextra -Werror "$lab/check-strips.c" -o "$TMPDIR/strips" \
        $(pkg-config --cflags --libs glib-2.0)
    "$TMPDIR/strips"
    python3 -BI web/gpu/tests/player_overlay.py
    python3 -BI "$lab/sinks/test.py" --mp4
    python3 -BI "$lab/sinks/test.py" --timed --cues
    python3 -BI "$lab/sinks/test.py" --ahead --cues
    bash "$lab/pcm/test.sh"
    bash "$lab/planes/test.sh"
'
```

The overlay check uses a headless software renderer on the build host.
The separate ARM pbuffer checks pass `player_overlay.check` and
`player_overlay.check_rows` the same byte exchange used by `patterns.check`.
Start a fresh pbuffer for each malformed stream in `player_overlay.reject`
and `player_overlay.reject_rows`. The expected exit is 22 and no reply
may acknowledge a rejected command.

For an ARM fixture, set `LUMO_WEB_SDK` to the read-only SDK containing
`sysroot` and `payload/foreground`. Supply the eight pinned [inputs](inputs.lock)
in `LUMO_GST_ARCHIVES` or the SDK's `downloads`. Only an explicit
`--fetch` permits the builder to fetch missing packages. In one step
run `python3 -BI "$lab/build.py"` and repeat with `--check`, using an
absolute `lab` path. Use the matching WPE build in that step for
`external*` and `platform-*`. The SDK alone suffices for `autoplug-*`.
From a separate [window build](../../BUILD.md) in the same scratch
directory set `mode=external-timed` or select another mode, then run
`bash "$lab/trial.sh" "$mode"`. Build a temporary controller against
`$TMPDIR/media-$mode/engine.json`. Use the matching `fixture.lwa` and
discard the trial tree after use.

For each `*-size` set `LUMO_PATTERN_WIDTH` to 320, 640, 1280 or 1920.
The height follows 16:9. Keep the same window and clock. Compare all
72 source numbers at the panel, including a check for missing and
out-of-order numbers. The expected PCM payload has 576,000 bytes.
After event 9, the page reports 10000 plus its video width, then
12000 plus its height, each dimension capped at 1999. Compare these
to the sink's actual format. A 1280 × 720 input hides a browser that
always returns that size, so start with 320 × 180.
The Litefin modes also need the pinned
`$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk`. The fixture builder verifies
it before adding the generated library and movie. Only the isolated
[observer](player.js) reports the player's state. It sends numeric events
and leaves playback and navigation to Litefin.

The builder verifies the 16 selected GStreamer 1.28.10 plugins and their
dependencies against the SDK. The private [FFmpeg 9.1 build](libav.sh)
enables just H.264 and AAC decoding. Registry discovery runs in process.
No network transport or audio backend is staged. For offline provenance,
[verify-index.py](verify-index.py) takes a directory containing the
signed `InRelease`, armhf `Packages.xz` and `Sources.xz`, followed by
the trusted Debian archive keyring. [sdk.lock](sdk.lock) identifies
files reused from the browser SDK.

In the silent guest compare `sink` and `external` for reported width,
then check pause, two seeks, stop, clean end and page restoration. Compare
running time across streams. Count delivered pictures and captured panel
frames separately. For sound, [link.py](pcm/link.py) prepares only a
verified source copy in `$TMPDIR/audioguest`. Each run needs a fresh
copy of the checked base, line and start sources. Build that temporary
base with the same receipt as the chosen viewer.

After a change to `base/src/main.rs`, review its diff before adding a
row to [the shared checks](../main_pins.py). Each row matches the source
to the exact PCM result, then that result to the two-plane version.
The [menu comparison](../menu-baseline/README.md) borrows only the
graphics command and its help line. Check that it still produces the
same historical tree. Keep the older rows for archived comparisons.

| Mode | Argument to `link.py` | Keys after the first complete page |
| --- | --- | --- |
| `external-pcm` | None | OK for one play |
| `external-controls` | `--controls` | OK to play, OK to pause, OK to resume, Right to 8 s, Left to 3 s |
| `external-litefin-pcm`, `external-litefin-ui-pcm` | `--litefin` | Down, OK for Details, OK for one play |
| `external-litefin-seek`, `external-litefin-ui-seek` | `--litefin-seek` | Down, OK, OK, then Left with controls hidden at about 5 s |

In the one-play modes, a further key revokes sound. The controls fixture
permits a resume only in the quiet part of a second, at frames 0, 1 or
17 through 23. Fresh timestamped segments must agree before resuming.
Do not substitute its scripted timeline for Litefin's key handling.
Check both virtual audio taps against the visible flashes. Also test
interruption, a lost renderer and stale input. The
[independent layer comparison](planes/README.md) needs a separate
temporary base and an internal route free of other presenters. See the
[guest measurements](../../../../docs/changes/web-graphics.md) and
[remaining checks](../../../../docs/changes/playback-prerequisites.md).
