# Shared background timer

**Keep the shared timer unchanged on the TV.** The original zero-wait
experiment increases voluntary switches. A second approach avoids
that penalty with the ordinary background jobs but changes the
cadence of faster jobs. All five library variants are emulator-only
diagnostics.

The [active HDMI-5 follow-up](observations.md#measured-on-the-tv)
found **0.127% total CPU** and 5.55 voluntary switches per second
for the background thread with the original timer. The earlier
609.59-second reading was 0.988%. The new 15.87-second observation
does not reproduce that load. No physical saving from a timer
change has been established.

## Scope

The emulator changed how one shared timer worker handles an exact
zero-millisecond result. The candidate requested one millisecond in
that case. Existing positive waits, overdue timers, the Settings
resource and the requested callback periods stayed unchanged. The
worker serves several parts of the interface, including power and
signal handling. A change there has wider effects than a menu edit.

## Earlier matched guest observations

Empty HDMI-1, after the initial title, normal animation mode. Each
column describes one guest boot. Each boot supplied one initial idle
window and one after each of Exit, Back, Exit and Back. CPU figures
are mean milliseconds of **guest thread time per five guest seconds**.
Menu figures are **host wall milliseconds**, with clock divisor four.

| Metric | Original services, control | Original services, timer | Current services, control | Current services, timer |
| --- | ---: | ---: | ---: | ---: |
| Background CPU | 200.12 | 59.26 | 197.61 | 32.01 |
| UI update CPU | 52.63 | 69.32 | 55.13 | 44.30 |
| Background voluntary switches per nominal guest second | Unmeasured | Unmeasured | 25.38 | 66.22 |
| Background calls in five windows | 492 | 483 | 486 | 486 |
| Power checks | 25 | 25 | 25 | 25 |
| No Signal checks | 50 | 50 | 49 | 50 |
| First Menu to Picture | 2,460 | 5,459 | 2,784 | 4,773 |
| Median of next three openings | 1,861 | 1,809 | 1,699 | 1,728 |

Only compare columns with the same services. With the current services,
background CPU fell 83.8% but voluntary switches rose to 2.6 times the
original rate. The first opening took 1,989 ms longer. A single first
press per boot cannot establish causation. Power draw was not measured.

## Separate ARM client check

The shared worker truncates fractional milliseconds when it computes
the next wait. Its timeout check can require a full millisecond past
the target. Waking too early can send it through the wait again.
The [new comparison](next.md#what-the-guest-changes) includes adding
1 or 2 ms to every nonnegative result. Overdue waits and the
callback scan stay unchanged. Adding 2 ms is an experiment in
avoiding retries. It can also delay a callback.

To test those effects separately, a synthetic ARM program used the
release's timer library in an isolated process. One worker handled
all jobs in each set. The first set requested the three nominal
background periods. The second deliberately used faster jobs. Each
implementation ran twice per set with the trial order reversed. No
physical TV or full-system emulator was involved in these numbers.

| Isolated worker | 50 / 500 / 1,000 ms calls in 5.2 s, both runs | Process voluntary switches | 5 ms calls in 2.5 s | 16 ms calls in 2.5 s |
| --- | --- | --- | --- | --- |
| Reference | 102 / 10 / 5 | 116, 116 | 417, 417 | 147, 147 |
| Zero only to 1 ms | 102 / 10 / 5 | 315, 339 | 402, 401 | 141, 141 |
| Add 1 ms | 102 / 10 / 5 | 209, 189 | 405, 405 | 143, 143 |
| Add 2 ms | 102 / 10 / 5 | 117, 118 | 384, 386 | 143, 143 |

The last row kept the ordinary callback counts, yet the fastest job
got about 7.7% fewer calls. Every worker paused, resumed, handled a
separate pause and resume with a trigger, then stopped delivering the
first timer after deletion. The test does not identify any particular
app as a 5 ms client. It shows why a shared change needs a wider
compatibility check. Review [all nine requested periods](../../examples/m60-timers.csv)
with `python3 -sB tools/m60_trials.py --scheduler`.

### Restricting the adjustment to one worker

The 5 ms job lost calls when the whole library added two milliseconds.
The next experiment applies that allowance only to nonnegative
waits on the worker named `APPBGThread`. It still changes code
shared by all clients. It stays in the lab.

Two synthetic clients ran the same jobs under the interface's
worker name and an unrelated name. For each name and workload
the order was original, adjusted, adjusted, original. The
[16 measurements](../../examples/m60-workers.csv) include the
two process CPU readings for each combination. Times below are
**process CPU ms per 5.2 seconds** of the ordinary workload.

| Worker name | Original CPU ms | Adjusted CPU ms | Original switches | Adjusted switches |
| --- | --- | --- | --- | --- |
| `APPBGThread` | 202.74, 200.43 | 5.34, 6.58 | 116, 116 | 117, 117 |
| Other name | 202.49, 195.70 | 207.72, 200.25 | 116, 116 | 116, 115 |

All eight ordinary runs recorded 102, 10 and 5 calls for the
50, 500 and 1,000 ms jobs. Process CPU fell **97.0%** on the
named worker in this isolated workload. The other name showed
no comparable reduction.

With faster jobs, the other name kept all six counts, including
417 calls at 5 ms in each run. Moving those jobs onto the named
worker cut 417 to 385 and 386. Its voluntary switches rose from
521 and 526 to 713 and 686. That deliberate adverse test matters
if a shorter job ever uses the same worker. There is no evidence
that the TV has a 5 ms job on it. The test excludes the app's
actual audio, video and signal work.

```sh
python3 -sB tools/m60_trials.py --worker
```

### Leaving shorter waits alone

The next diagnostic adds a second condition. The worker name
must still match, and the **computed wait must be at least 49 ms**.
The shortest ordinary period is 50 ms. Its remaining time may
already have rounded down by a millisecond. The condition applies
to the remaining wait for the next deadline, regardless of which
job set it.

| Isolated measurement on the named worker | Original | Adjusted |
| --- | ---: | ---: |
| CPU ms in the 5.2 s ordinary schedule | 193.94, 201.17 | 41.15, 38.98 |
| Voluntary switches over the same period | 116, 116 | 116, 115 |
| Calls at 50 / 500 / 1,000 ms, both runs | 102 / 10 / 5 | 102 / 10 / 5 |
| Calls at 5 ms in the separate fast workload | 416, 417 | 417, 417 |
| Calls at 10 / 16 / 25 / 33 / 100 ms, both runs | 227 / 147 / 96 / 74 / 25 | 227 / 147 / 96 / 74 / 25 |

The reduction in ordinary process CPU was **79.7%**. There was no
loss of calls in either fast run. The other worker retained 417
calls in all four fast runs. A schedule with other jobs can still
behave differently. The [full measurements](../../examples/m60-ordinary.csv)
include interval statistics for both names.

```sh
python3 -sB tools/m60_trials.py --ordinary
```

## Why it stays off

The [physical sample](../apps.md#what-the-running-tv-showed) involved
active HDMI-5. In the guest the main callback did no work during the
matched active-input windows. A similar CPU percentage with no source
does not identify the real cause. In a separate stock guest, returning to
empty HDMI-1 after selecting empty HDMI-5 reduced background work from
214.22 to 26.38 ms in five guest seconds with no timer edit. A
[source present at startup](../apps.md#does-input-history-explain-the-load)
also produced no main callbacks in nine idle windows. Keep the input
history and original timer fixed when investigating the cause.

Reject a change that delays first use, changes the callback schedule,
increases wakeups without a justified benefit or breaks signal and
power transitions. Do not extend this experiment to replacement of
the shared runtime on the TV.

## Undo and verification

The disposable system regained its original `libUtility.so`. The
normal and interrupted [rollback trials](README.md#independent-rollback-evidence)
verified the original partition with the saved services intact. No
library on the physical TV was changed. Further work should isolate
the responsible callback before attempting another timing adjustment.

[All changes](README.md) · [Apps and services](../apps.md)
