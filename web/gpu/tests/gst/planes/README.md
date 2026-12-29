# Independent movie and menu layers

These optional [offline media](../README.md) regressions run only in a
fresh headless M60 guest. Use either the synthetic `film-lab` app or the
closed [Litefin fixture](../../litefin/README.md) with generated Sample 01.
The base exchanges completed GPU movie frames on layer 1 and uses its
two existing CPU menu slots on layer 2. The three GPU slots, calibration,
presentation acknowledgements and audio clock stay unchanged.

## Host check

Run from the checkout with cached Rust sources.

Define [`lumo_web_check`](../../../../README.md#private-scratch-for-host-checks) in this shell first.

```sh
lumo_web_check bash web/gpu/tests/gst/planes/test.sh
```

Append `--page-gpu` to run just the 1080p page and player transition
checks. They include late offers after the content changes, reuse of
a held slot and a page arriving before movie handback.

The script rejects mismatched sources and incompatible PCM modes, runs Clippy,
then tests the presenter with a file and mock driver. It removes its own
copy on exit. It checks the visit's video serial before and after a seek,
stale paints, and raw and compressed controls. It compares every former
strip pixel in both menu slots after dismissal and renderer loss.
For clocked visits it checks staged pictures, the two surface sizes,
the stride and the hidden calibration offers. It also checks that an
unexpected window adapter or compositor header stops preparation.

## Clocked movie window

Use a fresh copy for each comparison. Follow the
[clocked media setup](../../../../media/README.md) through the SDK
and viewer build. Use the same Web payload, controller and fixture for
both widths except for the three GPU files and matching receipt. Copy
`base`, `line`, `start`, `home/src/settings/m60-d1.txt`, `cast`, `tools`,
`web/gpu` and `web/runtime` into the empty `$TMPDIR/audioguest`,
preserving their relative locations. From the original checkout run

```sh
lab=web/gpu/tests/gst
python3 -BI "$lab/planes/patch.py" --movie-height 1080 "$TMPDIR/audioguest"
```

For the smaller surface use `--movie-height 720`. Add `--litefin-seek`
for the generated Litefin library or `--captions` for the generated
subtitle movie. Both accept timed control strips. Each keeps its own
app ID for the playback grant. The script calls the visit
preparer with `--prime --clock --sync-start` itself. Do not run
`pcm/link.py` or another injection step on this copy. Build
`lumo-base` and run the copy's `web/gpu/build.sh window` in a private
SDK build directory. Package the matching GPU output before making
the receipt and compiling the guest Web controller.

Both variants require a full-screen 16:9 test clip of at most 1280 × 720.
The 1080p window has a 7,680-byte pitch and the 720p window 5,120.
Both keep the same three reserved addresses. The independent upper
layer stays at 1920 × 1080. By default the renderer receives only movie jobs,
so Base waits for all four calibration checks without requiring any
browser page upload. Ordinary pages in this comparison use the canvas.
These are fixed-size comparisons in separate guests. They do not
switch the window size during playback.

### Sharing the 1080p window with Litefin

Add `--page-gpu` to `--movie-height 1080 --litefin-seek` to compare
page motion in the same guest. Base sends the ordinary Web transitions
to the primary layer and movie pictures to the lower layer. Both use
one calibrated window and the same three slots. The two uses need
identical geometry. Reject a held slot or an offer for the wrong kind
of frame before granting it. Restore the primary canvas before the next
GPU page and on shutdown. This option excludes a 720p movie window.
Omit it to restore the movie-only comparison.

Use the [two-title fixture](../../litefin/README.md) to cross that
boundary repeatedly in a single visit. Check both shelf positions,
the timeline of each movie and the return to HDMI.

### Volume, mute and notices

For either clocked fixture, compare the command above with the same command
on a fresh copy adding `--notice-damage`. The default traverses the full
1080p menu. With this flag each hidden slot rebuilds only the 16-pixel
blocks covering its old and current TV artwork. A new card, a changed
app paint or return from the menu forces a full pass in each slot first.
The presenter saves bounds only after exchange. No extra picture is kept.

The [host check](#host-check) runs both paths for both movie sizes.
Compare the `full` and `damage` lines for each card, solid fill, raw
strip and compressed span. After the first cold slot, it counts exchanges,
rows composed, pixels compared, app literals converted, driver writes and
bytes during volume changes, mute and dismissal. It requires fewer rows
and pixels with equal exchanges, writes and bytes. Both runs check every
displayed pixel against the same reference composition and check the held
slot for changes. These are host operation counts. The guest has no meter.

## Earlier one-play cue tests

Compare each variant against the same single-plane mode. Start a separate
private step with fresh copies of `base`, `line` and `start` in
`$TMPDIR/audioguest`. For `external-controls` run the following before
building the temporary base.

```sh
lab=web/gpu/tests/gst
python3 -BI "$lab/pcm/link.py" --controls "$TMPDIR/audioguest"
python3 -BI "$lab/planes/patch.py" "$TMPDIR/audioguest"
```

For `external-litefin-ui-seek` use a **fresh copy** and these two commands.

```sh
lab=web/gpu/tests/gst
python3 -BI "$lab/pcm/link.py" --litefin-seek "$TMPDIR/audioguest"
python3 -BI "$lab/planes/patch.py" --litefin-seek "$TMPDIR/audioguest"
```

## Starting any two-layer guest

Use a clean guest with networking disabled, HDMI-1 selected, no Cast or other layer owner,
and zero initial plane origins. Before the sole base starts with no
arguments, have the guest launcher run as root

```sh
/sbin/toolbox mkdir /tmp/lumo-dual &&
    /sbin/toolbox chmod 700 /tmp/lumo-dual &&
    echo 0 >/tmp/lumo-dual/card || exit 1
export LUMO_M60_DUAL=isolated-guest
```

This gated base routes HDMI-1 internally at 1080p60 SDR. Launch Hub,
then the selected test app. Check `/tmp/lumo-dual/state` for `idle`.

## Litefin

Keep `card` at 0. Use Down, OK, OK to play Sample 01. The real player
sends raw LWO1 or compact LWO2 rows. Look for `strips` when the controls
appear and `clear` when they disappear. Straight alpha should let the film
show through. A control change alone should exchange only layer 2. Check
the lower frame number and audio start against the first LWV1 of each
segment. With the controls hidden near five seconds, send one Left to
seek back to zero. Old controls should clear until a fresh paint arrives.

In a fresh one-play cue visit, pause with OK around frame 23. The last picture should
stay visible under the controls and the audio lease should end immediately.
With the controls visible, press Back once to hide them, again for Details,
then again for the library. Check for silence after each key. A second OK
while paused ends this one-play trial. It cannot restart audio.

For the clocked build, the app handles pause and resume. Also test
Back from the playing title and OK from Details in the same visit.
Look for an empty movie layer between the two players, a second
grant only after the fresh OK, and the last numbered picture.

The title and transport strips can obscure the corner markers. Count
numbered panel frames only when those markers are visible.
Compare menu pixels across the former top 180 and bottom 360 rows after
leaving playback, then again after a partial repaint. This fixture omits
the base's single-layer exchange measurements. Use the panel captures and
layer exchange counters to verify both layers.

## Generated cards

Expect `0` after the first movie presentation. Pause in a quiet part
of the clip. Once the frame number settles, change cards in the guest.

```sh
cd /tmp/lumo-dual && echo 1 >card.new && mv card.new card
```

Try 1, 1 again, 2, 0, then 2. Allow 80 guest milliseconds plus the
exchange for each change. Wait for matching state and stable panel captures.
Only layer 2 should advance on changes. Repeating 1 should advance neither
layer. Sample the 320 × 180 panel image at y = 136. Column 160 stays clear.

| Card | x = 120 | x = 200 |
| --- | --- | --- |
| 0 | Movie | Movie |
| 1 | RGB 6040E0 | RGB E06020 at alpha 128 |
| 2 | RGB 20C0C0 | RGB 20C060 at alpha 128 |

Resume with card 2 visible. Only layer 1 should advance.
In the 12-second clocked fixture, check all 1920 × 1080 pixels while
paused. Require exact color outside the translucent rectangle and
allow one rounding level per channel inside it. A change on the menu
alone needs no new GPU work. After dismissal the whole captured
picture should match the original.

## Both variants

Compare frame numbers, flashes and virtual PCM taps. Exercise Back, Exit and a lost
renderer in independent runs. Require `restored`, layer 1 hidden, origins
reset and normal menus free of residual pixels. A display error can disable
the trial with `failed`. Discard each guest after use. Abrupt loss of the
base itself can bypass cleanup. No release or physical TV uses this path.
