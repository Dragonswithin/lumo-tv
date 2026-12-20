# Shared background timer

**On hold.** The lower idle CPU time comes with more frequent
voluntary switches and slower first use in both comparisons. The
physical observation has a different input state.

## Scope

The emulator changed how one shared timer worker handles an exact
zero-millisecond result. The candidate requested one millisecond in
that case. Existing positive waits, overdue timers, the Settings
resource and the requested callback periods stayed unchanged. The
worker serves several parts of the interface, including power and
signal handling. A change there has wider effects than a menu edit.

## Matched guest observations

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
