# Native apps and background services

[Lumo Home](../home/README.md) uses the [input and app manager](../manager/README.md)
to separate a request from its outcome. The [manager checks](changes/manager.md)
cover ambiguous input reports, stale app IDs and idle wakeups. The
[Home checks](changes/home.md) exercise the interface and a separate
guest with the original API manager replaced. The physical set retains
its app lifecycle, libraries, storage, browser, Cast and local controls.

For a per-program survey of what each process on the TV actually does
(decompiled, read-only analysis), see [the app survey](apps/index.md).

## Existing service changes

Two service builds define the `current` reference in the emulator.
Both were already present on the TV in the December 19 sample.

- **Storage daemon.** Its cleanup thread pauses for 100 ms when there
  is no child to collect. The ordinary wait for a running child remains
  intact. The launcher is a separate process.
- **SmartCast manager.** The event worker waits for a queue notification
  and wakes on shutdown. The socket listener also wakes on queued work
  and retains a timeout if a notification is missed. Both loops
  previously checked every 10 ms.

The two service builds match the saved versions. The virtual TV still
has its own settings, hardware models and installed apps. In a larger
export, `public` uses both original services and `storage` changes only
the storage daemon. Compare panels within one reference. In older
reports, `current` identifies those two service builds. Check the
panel and launcher separately when matching the [installed baseline](changes/README.md).

## What the running TV showed

One HDMI-5 sample at 1080p120 on December 19, 2026 covered 609.59
seconds and 242,597 CPU ticks across all four cores. These are saved
physical observations. CPU is a percentage of the whole TV.

| Component | CPU | Interpretation |
| --- | ---: | --- |
| Native interface, `sysapp` | 1.297% | Includes both threads below. |
| Its background thread, `APPBGThread` | 0.988% | About 76% of the interface's CPU time. |
| Its UI thread, `UIUpdateThread` | 0.031% | The observer sent no menu keys during this sample. |
| SmartCast manager, `manage` | 0.470% | Earlier targeted changes were already present. |
| Storage daemon, `storaged` | 0.006% | Excludes the launcher and its other children. |

Do not add thread shares to their process total. The observer itself
also used CPU. A second, lower-frequency reading showed a similar
share for the background thread. The counters do not identify the
specific callback responsible for the work.

With Settings and the waiting launcher installed, a
[later physical check](changes/observations.md#measured-on-the-tv)
again found HDMI-5 at 1080p120 SDR. Background CPU was **0.127%**
with 5.55 voluntary switches per second. UI CPU was 0.032%.
It covered just 15.87 seconds. The earlier high background share
was absent in all three windows. This is too little evidence for a
timer change or a claim of lasting improvement.

The longer sample tracked 67 resident processes. Only 66 kept their identities.
Total proportional memory increased by 80 KiB. Two additional exited
children retained process records without consuming CPU or resident
pages. Their count was stable. There is no evidence of a growing leak.
Stock research has reproduced both records in a disposable guest.
The parents are distinct from the storage launcher. Its wait change
cannot resolve them. The separate [startup trial](changes/startup.md)
removed one record while changing the parent of a running service.

Use the [local process report](build.md#review-a-process-sample) to
compare direct CPU time, reaped child time and proportional memory.
Preserve zero values and distinguish them from missing measurements.

## Native Settings

The [shorter transition](changes/settings.md#camera-check-after-restart)
is a resource-level change confirmed on one TV. Reopening the menu,
reaching a particular row and returning
to the input are different outcomes. Global animation changes
previously lost the No Signal screen in a lab check. Keep unrelated
animations unchanged.

A separate [Exit versus Back observation](remote.md#closing-settings)
concerns the UI thread. It does not explain the background thread.
Changing a shared timer could also affect power and signal handling.
On empty HDMI-1 in the emulator, the background thread used 197.61 ms
per five guest seconds on the original panel and 196.60 ms with the
shorter transition. It made 25.38 and 25.66 voluntary switches per
nominal guest second. With active video, the main callback never
ran in the idle windows. The physical observation had active video.
Similar CPU use with an empty input cannot establish the cause on the
TV. Leave [shared timer changes](changes/timer.md) on hold.

### Does input history explain the load?

In an independent stock-panel check on emulator `f9f66b0`, HDMI-1
had a 1080p120 source **before startup**. The chart was visible. The
background thread averaged 25.80 ms per five guest seconds and 5.38
voluntary switches per nominal guest second. The main callback never
ran in nine idle windows. The guest still made 45 power checks and
89 No Signal checks. This control had no shorter-panel counterpart.
It rules out attaching the source late as a requirement for seeing
low callback activity in the guest.

A separate, accepted original-panel run measured **214.22 ms** and
98 main calls in five guest seconds on initial empty HDMI-1. Returning
to that input after selecting empty HDMI-5 measured **26.38 ms** and
zero main calls. No source had been attached. Power and
No Signal checks continued throughout. Record the path to an input
when comparing CPU. The later repeat failed its service check and
is excluded.

## Storage supervision

The daemon fix and the launcher change solve different problems.
The original launcher periodically starts a new sleeping process while
the daemon runs. A disposable guest comparison kept the daemon and
SmartCast manager identical and changed only the launcher's wait.

| Emulator observation | Original | Wait for child |
| --- | ---: | ---: |
| Readings with a sleeping child | 59 of 60 | 0 of 60 |
| Distinct sleeping children during sampling | 7 | 0 |
| Launcher CPU time | 10.09 ms | 0.00 ms |
| Reaped child ticks | 8 | 0 |

In a second [active HDMI-1 trial](changes/storage.md#check-during-menu-and-volume-use),
the launcher had no sleep child in 90 observations, while the original
had one in all 88 observations. Both kept the same daemon and passed
the menu, video and volume checks.

The candidate kept the five-second delay before a retry. In separate
guest checks an immediate child failure led to a retry at 5.20 s. A
seven-second child completed at 7.10 s without another polling delay.
When a test forced the wait to fail while the child still existed,
the launcher checked again and continued at 10.11 s, after the child
had exited. An earlier implementation passed on the host and failed
this last check in the guest.

The [repeat after installing Settings](changes/storage.md#with-one-step-settings-installed)
again found ten sleep children with the original launcher and zero
with the waiting launcher. Both completed runs kept one direct daemon.

The [first four excluded boots](changes/storage.md#exclusions-and-cost)
and a separate Settings deployment trial all reported an exit before
the first key. A [new control](changes/storage.md#following-the-first-retry)
tracked the child directly. It was absent within 611 wall ms of the
first observation. The original launcher reported the exit about
20 wall seconds after entry and started a single replacement. The
time of the report cannot establish the cause.

The [storage client pair](changes/storage.md#storage-sessions-and-standby)
passed. Both launchers supported a write, a read from the first
process, a read from a second process and two worker exits. Both
virtual controllers cut main-board power after a requested standby.
Keep these checks separate from retail app and USB behavior.

On the physical TV the launcher's exited children accounted for
244 of 242,597 ticks. Eliminating all of that work would have saved
about **0.10 percentage point** of total CPU in that interval. This is
an upper bound. The [physical comparison](changes/storage.md#physical-process-comparison)
saw four distinct sleep processes before the launcher change and
none after. The observed child CPU ticks fell from six to zero.
The samples are too short to estimate sustained savings.

## SmartCast and optional services

Earlier HDMI-1 measurements on the physical TV put the SmartCast
manager at 1.913% of total CPU before two fixes and 0.451% after them.
The 76.4% reduction describes that process in two-minute samples.
It freed about 1.46 percentage points of the TV's total CPU capacity.

Preserve those fixes as the baseline. Review one responsibility at a
time, including event waits, timeouts, launch failures and shutdown.
A system-wide Python or browser upgrade would affect other consumers
and may leave embedded code unchanged. Low activity in a diagnostic,
discovery, update or casting service is not a removal recommendation.

The [resident service checks](changes/services.md) separate the two
diagnostic instances from provisioning, the video helper and the
controller bridge. The [short inventory](changes/observations.md#service-ownership)
checks ownership without changing it.

[Roadmap](roadmap.md) · [Receiver behavior](playback.md) ·
[What may change and when](board.md)
