# M60-D1 follow-up and remaining proposals

The active work is [Lumo Home and the control service](home.md).
The [input and app manager](manager.md) provides source confirmation.
Check [app rollback in the running guest](home.md#rollback-in-the-running-guest)
before considering a replacement for the TV. The stock experiments
below remain on hold as reference results for later comparisons.

**Keep the two installed changes.** The [physical comparison](observations.md#measured-on-the-tv)
found little background work while the TV displayed 1080p120 SDR
on HDMI-5. Nothing in this sample justifies changing a timer,
replacing another launcher or disabling a service. Any new TV test
needs a separate decision with the owner.

## What the TV showed

| Question | Result on one M60-D1 | Decision |
| --- | --- | --- |
| Does the earlier 0.988% background load recur? | 0.127% of total CPU in each of two idle samples on active HDMI-5, about 28 minutes apart. | Keep the original timer. The larger cost did not recur. |
| Does Exit leave extra UI work? | [Exit and Back](observations.md#dismissals-on-the-tv) both restored video from Audio. Two UI ticks after each. | No sustained difference observed. A very short spike could escape this check. |
| How long until Settings appears? | One [camera pair](observations.md#fresh-and-connected-menu) first showed all five strips past halfway at 120–168 ms connected and 404–457 ms fresh. | Keep the one-step animation. Both openings used it, so the comparison measures the choice of client. |
| Can remote keys finish sooner? | [Connected Menu](../remote.md#faster-pc-commands) returned in 26.5 ms versus 164.7 ms from a fresh command. | Use `lumo-cli remote` for consecutive requests. A reply can precede a visible panel. |
| Can the PC read signal details sooner? | Fresh status returned in 305 ms versus 1,243 ms for the full information page. All 12 status replies agreed. | Use `status` for the signal, `input` for the source alone and `status --full` to compare. |
| Are service identities stable? | [Two readings](observations.md#service-ownership) found the same manager, two servers and one storage pair. | Retain the current supervisor. One fewer exited process offers no demonstrated speed gain. |
| Is the launcher still waiting? | [Six readings over 15.40 seconds](storage.md#physical-process-comparison) found the same daemon and no sleep child. | Keep the waiting launcher. Investigate intermittent exits in the guest separately. |

The [five files](observations.md#installed-files) matched the expected
versions. The system remained read-only. No service was interrupted.

## What the guest changes

Each boot starts with the same two accepted changes, two earlier
service fixes and four System menu resources. Each experimental
difference is independent. The reference is called `stock` in
this series. The earlier per-file comparisons used different references.

| Variant | Difference from this reference | Why test it |
| --- | --- | --- |
| `startup` | The last SmartCast launch replaces its shell with the running server. | Does collecting one exited shell alter failure handling or restart behavior? |
| `timer` | A computed zero in the shared timer requests 1 ms. | Can the worker avoid polling at an exact deadline? |
| `round` | Add 1 ms to each nonnegative computed wait. | Account for the timer scan requiring a full millisecond past the target. |
| `ceil` | Add 2 ms to each nonnegative computed wait. | Cover the discarded fractional millisecond as well as the one-ms scan condition. |
| `scoped` | Limit that two-ms adjustment to the named background worker. | Protect short jobs on other workers. Check short jobs on this same worker separately. |
| `guard` | Also leave remaining waits under 49 ms alone. | Test whether fast jobs on the same worker retain their callback counts. |
| `period` | Change only the main background period from 50 to 58 ms. | Test a small reduction in work without changing the shared library. |
| `tenth` | Change only that same period from 50 to 100 ms. | Quantify the cost of checking half as often. Check responsiveness and source loss separately. |

The main background callback can handle pending changes to sound
and video. A longer period gives that work fewer opportunities to
run. Neither app experiment changes the requested 500 ms signal or
1,000 ms power period. The shared-library experiments affect other
clients and stay in the emulator. None is a TV installation package.

### What was tested

The offscreen series stopped after 29 of 92 planned cases. It covers
eight empty-input timer and reference runs, six dismissal comparisons,
one rapid navigation control, two controls sequences and twelve
SmartCast service cases. The other 63 cases have no accepted result.
The separate short storage observations and rollback checks are
outside that count. A return to a saved HDMI-5 title failed to produce
receiver lock in the [standby control](../hdmi.md#remembering-hdmi-5-across-standby).
No waiting guest run or real-TV service interruption is required.

## Reproduce the comparisons

```sh
make review-candidates
make test
```

The report reads the [window counts](../../examples/m60-activity.csv)
and [opening phases](../../examples/m60-dispatch.csv) without a TV
or a firmware image. The [input guide](../build.md#compare-the-remaining-candidates)
explains the two clocks and validation checks. Do not pool these
numbers with older visible emulator trials.

## Reversing one file at a time

**All 16 reversals restored the reference.** The
[eight candidate records](../../examples/m60-reversals.csv)
give the file length, number of changed bytes and the results of
two separate checks. One exited normally. The other raised a
software exception after verifying the changed bytes and the
predicted full-system digest. Each restored the complete reference
with both accepted changes. Each transform rejected all three bad
inputs, a truncated file, an already changed file and an altered
first byte.

```sh
python3 -sB tools/m60_trials.py --reversals
```

This [offline report](../build.md#checking-the-new-undo-records)
uses a different reference from the earlier independent rollback
checks. Neither test interrupts an actual write or cuts power.
There is no proven repair if a physical TV stops booting.

[Timer evidence](timer.md) · [Startup evidence](startup.md) ·
[Controls](controls.md) · [Decision process](README.md)
