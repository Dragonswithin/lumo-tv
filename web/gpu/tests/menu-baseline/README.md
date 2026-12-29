# CPU menu control for f410fb5604b2

Run from a Git checkout inside `project_step.py`. The private local release
archive supplies only `revision` and `source.patch`. With newer checkouts
the builder extracts the original timing module from the pinned
`menu-cpu-817ba47a89c3/source.patch` so later counters stay out of this
comparison. It verifies the inputs, both source trees, the timing module and the
read-only CLI source. It preserves the CPU layer, Hub, Web and receiver.
Only the three Base hooks, the timing module and the `lumo-base graphics`
command with its help line differ. There is no packaging or installation step.

All [reviewed CLI sources](../main_pins.py) produce the same pinned tree.
Restart reporting, kernel protection, Software Update and the input lock
settings stay outside this control.
All app sources match the archived `817ba47a89c3` source. The archive also
changes `Makefile`, `tools/base.sh` and `tools/hub-release.sh` and adds
`hub/tests/release.sh`. The control keeps f410's build and test files.

```sh
python3 -BI web/gpu/tests/menu-baseline/prepare.py "$TMPDIR/menu-control"
```

Use the fresh source directory in the same project step. For a host check,
substitute `test.py` for `prepare.py` and omit its argument. It prepares the
same tree, verifies the five-file difference and tests rejection of drift.
Run the Rust checks with the checkout's offline vendor configuration.

```sh
cargo test --offline --locked --manifest-path "$TMPDIR/menu-control/base/Cargo.toml" --lib -- screen:: tv::
cargo test --offline --locked --manifest-path "$TMPDIR/menu-control/base/Cargo.toml" --bin lumo-base
```

## Fixed walk in the disposable guest

Start with settled HDMI, no overlays and the menu closed. Use the virtual
remote. Run `lumo-base graphics` in the guest's owner shell before the
walk and after each press settles. Allow the same 600 ms of guest time per
step for both builds. On this menu the second Down highlights Picture.
Stop if focus differs before OK. No setting is changed.

**Menu → Down → Down → OK → Back → Exit**

For each step and for the full walk subtract the earlier snapshot from
the later one. Divide the `scene.total_us` delta by the `scene.count` delta,
and the `cpu.draw_us` and `cpu.display_us` deltas by the `cpu.exchanges`
delta. Compare `burst.total_us` per `burst.intervals` with `gpu_burst` in the
other build. Skip zero denominators. Compare deltas of stalls, misses and
failures. A 60 ms stall can also be a missed refresh. The control should have
zero GPU exchanges. Keep the observer cadence identical because reads can
add scene and unchanged-canvas ticks. The worst values are lifetime maxima.

Newer builds report `handoff` for intervals across canvas and GPU motion
within a burst. Add its deltas to `burst` and `gpu_burst` to cover all three
cases. An older build leaves these intervals unmeasured. At 59.94 Hz,
`missed_one` includes a normal two-refresh step at 29.97 fps.
`missed_two` starts at 41.7075 ms, the boundary for rounding to three
refreshes. Check the mean, three-refresh gaps and stalls together. These
counters measure software completions and exclude movies and the delay
before the first exchange.

Builds that also report `steps` know when the panel takes its pictures, see
[`refresh.rs`](../../../../base/src/refresh.rs). Their intervals run from
refresh to refresh, so a late return from the driver no longer counts, and
`missed_two` starts at 41.70 ms. `steps` counts how many refreshes lie
between two pictures of a movement: `one`, `two` or `more`. `uneven` are
those with another distance than the one before them, `late` those that
missed the refresh they were drawn for. `panel.doubts` counts exchanges that
contradict the expected refresh. If it rises during a walk, the intervals of
that walk are not reliable.
