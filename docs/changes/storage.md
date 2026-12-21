# Storage launcher

**Change 2 is active on one M60-D1.** In matched 15-second samples on
HDMI-5 at 1080p120, we saw four distinct sleep processes under the
original shell and none under the new one. The [physical check](#physical-installation)
verified one launcher supervising one storage daemon after a restart.
The emulator's early storage exits remain unexplained.

## What changes

Only `storaged-launcher.sh` changes. The original launcher starts the
storage daemon and then starts another five-second sleep process for
every liveness check. The new launcher keeps the first delay, remembers
the child, then waits for that child. If the wait returns early and
the child still exists, the original polling behavior protects against
starting a second daemon. The installed daemon's separate 100 ms
cleanup fix stays intact. The SmartCast manager stays intact too.

## Matched emulator comparison

Use the same offline HDMI-1 checkpoint and both saved service builds.
Start a fresh guest for the original and another for the waiting
launcher. Follow the launcher's own children for at least 30 guest
seconds. Check that the launcher and daemon keep their identities,
Settings reaches Audio, Exit returns to the expected title and the
guest sends a later watchdog request.

| Observation | Original | Wait for child |
| --- | ---: | ---: |
| Readings | 60 | 60 |
| Readings with a sleep child | 59 | 0 |
| Distinct sleep children | 7 | 0 |
| Launcher CPU time | 10.09 ms | 0.00 ms |
| Ticks credited to exited children | 8 | 0 |
| Missed readings | 0 | 0 |

Zero applies to the observed interval after startup. The first delay
remains. The two [other exited children](startup.md) have different
parents. The launcher cannot clean them up.

## Check during menu and volume use

A second comparison used the original panel and active HDMI-1 on
`f9f66b0`. The only change from the control was the storage launcher.
Both guests handled all 13 volume, mute and Settings inputs and had
the same nine settled screen captures. Both retained the original
server parent and two exited children.

| During the control sequence | Original | Wait for child |
| --- | ---: | ---: |
| Host wall seconds | 178.580 | 182.248 |
| Successful service readings | 88 | 90 |
| Readings with a sleep child | 88 | 0 |
| Distinct sleep children | 10 | 0 |
| Launcher CPU ms | 20.58 | 0.00 |
| Ticks credited to exited children | 18 | 0 |
| Missed service readings | 0 | 0 |

The daemon and launcher kept their start times in each run. The
windows differed in length. The result confirms the absence of
periodic polling while controls were in use. It does not establish
how the service handles a real app's storage requests or a crash.
Keep these totals separate from the earlier 60-reading test.

## With one-step Settings installed

The [new matched pair](../../examples/storage-controls.csv) uses the
accepted Settings resource, the earlier System menu and three help
resources, the working storage daemon and SmartCast manager in **both**
guests. The original launcher is the control. Only the 515-byte
launcher differs. This reproduces those seven relevant files on the
offline group 215 installation. It is a partial model of the TV.

Both guests started at the HDMI-1 checkpoint on `bc5d7e7` and
`f9f66b0`, divisor four. The source connected after the empty title.
All 13 inputs matched, including the volume sequence 79, 80, muted 80,
81, 80. All nine settled frames matched. The 1080p120 chart returned
three times. Both display queues drained after 1,457 submissions.

| Observation per completed boot | Original | Wait for child |
| --- | ---: | ---: |
| Startup identity checks, readable / missed | 68 / 0 | 61 / 0 |
| Direct child checks from entry, readable / missed | 493 / 1 | 473 / 0 |
| Missing or duplicate children on readable checks | 0 | 0 |
| Main observation, wall seconds | 178.448 | 171.042 |
| Main service checks, readable / missed | 88 / 0 | 84 / 0 |
| Longest gap in main checks, wall seconds | 2.116 | 2.111 |
| Checks with a sleep child | 88 | 0 |
| Distinct sleep children | 10 | 0 |
| Launcher CPU ms | 17.24 | 0.00 |
| Ticks credited to exited children | 12 | 0 |
| Watchdog requests | 12 | 11 |

The three observation windows overlap. Every readable direct check
found the same launcher and exactly one direct storage child within
that boot. The launcher no longer polled during the measured interval.
This says nothing about audible sound or the amount of CPU time the TV
would save. The first control attempt below was excluded.

## Following the first retry

The first control boot with the accepted Settings file used the
original launcher and daemon from that baseline. It reached neither
the first key nor the source connection. A separate observer read the
launcher's direct child about every 0.1 wall second. The times below
are from guest startup on the host clock.

| Wall seconds | Direct observation |
| ---: | --- |
| 28.026 | First storage child at service entry |
| 28.637 | First confirmed absence |
| 48.054 | Launcher reported the exit |
| 48.095 | One replacement appeared under the same launcher |
| 72.077 | Observation ended with the replacement still present |

The first child disappeared within 611 ms of its first observation.
The shell reported the loss **20.028 wall seconds after entry**, at
the first five-second guest check. Of 418 readable checks, 185 saw
no direct child. None was unreadable or showed a duplicate. The
replacement remained visible for nearly six guest seconds. The
original shell did not print an exit status. This establishes a real
gap in this guest and a successful retry. It cannot explain the loss
or date the failures of earlier guests. The system and full card
passed the restore checks.

## Failure checks

### Reading an exit status

A separate emulator control started a test child that exited with
**23**. The firmware shell returned **127** when asked to collect
the status after a five-second delay. A PC check with the same ARM
shell gave 127 even when the child ID was saved first. Waiting while
the child was still alive returned 23. The late result cannot tell
us why a storage process exited.

The revised diagnostic waits immediately and runs a five-second
timer in parallel. It keeps the minimum retry delay and the liveness
check. The independent child returned **23** on the full emulator
with this method. The actual daemon stayed up in both calibration
runs. This is diagnostic code only. The [controls comparison](#with-one-step-settings-installed)
uses the original and waiting launchers without it. Losing the
status after a delay matters for diagnosis. Neither launcher uses
that value to decide whether to start a replacement.

### A second early exit

In a separate diagnostic boot without the test child the same saved
daemon disappeared again. The recorder retained the original command
through launch and changed how the shell waited afterward. All 424
direct checks were readable, 187 showed no child and none showed two.

| Wall seconds | Diagnostic observation |
| ---: | --- |
| 22.898 | First direct child |
| 23.525 | First confirmed absence |
| 43.138 | Shell reported status **139** |
| 43.206 | Single replacement under the same launcher |
| 67.186 | Observation ended with that replacement present |

The child was gone within 627 wall ms. The first retry followed the
minimum delay. The shell status is consistent with a segmentation
fault. In a separate PC check the same ARM shell returned 139 both
for a test program terminated by that signal and for one that exited
explicitly with 139. **The number alone cannot identify the cause.**
It belongs to this diagnostic run alone. Do not assign it to the
original control, earlier exclusions or the physical TV.

In three further headless starts, a recorder listened for the
shell's signal message while it waited for the daemon. All 691
direct observations found the same child within each boot, with
zero misses. None of these starts can
resolve the earlier 139 or establish that the failure is gone.

### Keeping one child

A separate guest used short-lived test children in a subshell and
left the running storage service alone. Its supervisor used the same
wait as the candidate. Timings below are **guest seconds** from the
start of each case.

| Test child | Expected behavior | Supervisor continued |
| --- | --- | ---: |
| Fails immediately | Keep the minimum five-second retry delay | 5.20 s |
| Finishes after seven seconds | Continue after exit without another polling period | 7.10 s |
| Still running when the wait is forced to fail at 5.06 s | Recheck and delay retry until the child has gone | 10.11 s |

An earlier version passed the host test and failed that last guest
case. The revised version passed. These checks cover the retry logic.
They do not simulate storage corruption or an actual daemon crash.

## Storage sessions and standby

A [separate pair](../../examples/storage-sessions.csv) started with
the same seven files and an empty HDMI-1 input. The launcher remained
the only difference. Each offline guest ran a small test client using
the firmware's runtime and storage SDK. The first process wrote a
synthetic value, read back the exact bytes, closed the storage object
and disconnected. A second process read the same bytes without
writing and disconnected. Both checks passed on both launchers.

The daemon remained the same in each guest. Its worker group went
from empty to one worker, back to empty, then to **a different
worker** and back to empty. The table gives the first observed
transitions in wall seconds from each boot. The observation and
power times mark the sequence of events. Avoid comparing their speeds.

| Guest observation | Original | Wait for child |
| --- | ---: | ---: |
| Daemon checks, readable / missed | 318 / 1 | 320 / 0 |
| Worker checks, readable / missed | 383 / 7 | 386 / 6 |
| First worker seen / gone | 72.111 / 80.815 | 70.717 / 79.214 |
| Second worker seen / gone | 88.970 / 97.598 | 87.371 / 95.782 |
| Virtual power press | 105.775 | 104.481 |
| TV power request | 110.322 | 109.050 |
| Controller removed main power | 158.944 | 155.980 |
| Application watchdog requests | 5 | 5 |

The observer stopped checking identities at the power press and
followed the guest through the first power cut. No watchdog expiry
was reported. The uninterrupted-boot check flags the intentional
power loss. Both guests showed the expected key and request before it.
The check ends at standby. It cannot establish that every service
flushed its data or that an app can read it after a restart.

The client uses a substitute UI notification callback and explicitly
disconnects before skipping global C++ shutdown. Retail apps, external
media, network storage, full process teardown and wake remain untested.
Five earlier attempts to build this check were excluded. Two never
reached the client script. A separate reconstruction showed the
script disappearing during filesystem journal replay. Three more
stopped at the client loader before a session opened. Replaying the journal
first and linking the test client to the guest's runtime resolved
those fixture problems. The storage service was unchanged throughout.

## Exclusions and cost

Four boots across the two studies reported a service exit before
the first key. All used the **original launcher**, and two used the
original panel. None contributes to the comparisons.

| Excluded run | Panel | Wall seconds from daemon entry to exit report |
| --- | --- | ---: |
| Earlier panel timing | Shorter | 20.20 |
| Input-state follow-up | Original | 20.19 |
| HDMI-1 controls, first attempt | Shorter | 20.71 |
| Delayed HDMI-5 connection, first attempt | Original | 20.58 |

At clock divisor four these reports coincide with the launcher's
first five-second liveness check. They record when it noticed the
exit. They cannot date the actual failure or explain its cause. No
comparison here establishes that the panel caused the exit, or that
changing the launcher would prevent it. The delayed HDMI-5 run
stopped qualifying before the source was attached, so it cannot
test the effect of a connection delay. These failed guest boots
are not evidence of a storage fault on hardware.

The HDMI-1 controls run stopped before source attachment or any key.
Only one of 11 startup samples yielded a launcher and daemon identity.
That is insufficient to compare identities. The observer rejected
the boot and verified both the service baseline and the full card
after undo. A follow-up now retains the read failure category and
time without extra process reads or changes to the guest.

A separate [Settings deployment check](settings.md#checks-for-the-first-deployment)
also stopped on an early report, 20.20 wall seconds after service entry.
That guest had the shorter panel and the existing System help. It is
outside the four attempts above. The next boot passed with the same
launcher.

### Additional startup checks with both installed changes

One more **guest** lost its daemon while the harness simulated an
unavailable SmartCast program. One child was present at 24.636
elapsed seconds and absent at 25.178. The launcher reported the loss
at 44.92 and a replacement appeared by 44.963. There was no exit
status. This invalidated the service comparison. The observation
cannot link that loss to SmartCast or to either installed change.

Six subsequent diagnostic boots used an immediate diagnostic wait
and kept the daemon and retry guard. Each covered six nominal guest
seconds after entry. The ordinary controls made 696 successful
observations and the three with the missing first program made 693,
with one additional unreadable observation. None showed a missing
or duplicate child or a changed launcher. These short windows did
not reproduce the loss. They do not establish a fix or determine
how often the installed launcher encounters the problem.

During startup, the observer compares launcher and daemon start times
every half guest second until the first menu command. A changed
identity or a console exit report invalidates the run. Count unreadable
samples separately.

In the earlier physical sample, 244 credited child ticks out of 242,597 total
ticks represented about **0.10 percentage point** of total CPU. That
is an upper bound if all the credited work were removed.

## Physical installation

See the [PC file builder](../reproduce.md#2-storage-supervisor)
and the [optional read-only check](../reproduce.md#optional-read-only-storage-check).

On December 20, 2026 the owner approved the launcher alone on
SmartCast 11.0.120.1-1, group 215, keeping [change 1](settings.md).
The 515 bytes read from the running TV matched the firmware archive.
The private backup contains those bytes, the tested replacement,
metadata, hashes and the procedure to restore just the launcher.

The last headless emulator run used the accepted Settings file. It
matched the previous nine frames and 13 controls. All 499 direct
checks found one daemon. None of 90 main samples saw a sleep process.
The display queue drained and the guest sent 12 watchdog requests.
The virtual system and card passed their restore checks. Separately,
42 PC tests exercised installation and undo with the firmware shell
and utilities and a simulated mount.

On the TV, a single rename replaced the launcher. All 515 new bytes,
mode, ownership, link count and modification time matched. The other
13 checked files were unchanged, including the storage daemon,
SmartCast manager and Settings resource. The running shell held the
old, deleted file open. The system mount was busy and stayed writable
despite two attempts to restore read-only mode. The command returned
75 after replacement. We verified the new bytes independently and
did not repeat the write.

The owner had approved one normal restart. Administrative access
returned after 23 seconds. The system mount was read-only again.
The launcher held the installed script open. The files, metadata and
normal boot settings checked out. The paired remote first reported
HDMI-1 at 4K60, then HDMI-5 at 1080p120. No input command was sent.

### Physical process comparison

All samples below used HDMI-5 at 1080p120 SDR. Six readings spaced
about three seconds apart covered 15 seconds per sample. Count only
sleep processes whose parent was the launcher. Use process ID, parent
and start ticks to check continuity within each boot.

| Physical reading | Original | Wait for child | [Later repeat](../../examples/m60-tv-followup.json) |
| --- | ---: | ---: | ---: |
| Readings with one launcher and one direct storage daemon | 6/6 | 6/6 | 6/6 |
| Readings with a sleep process | 6/6 | 0/6 | 0/6 |
| Distinct sleep processes seen | 4 | 0 | 0 |
| Launcher CPU ticks | 0 | 0 | 0 |
| CPU ticks credited to exited children | 6 | 0 | 0 |
| Total CPU ticks across four cores | 5,967 | 5,943 | 6,122 |

The December 20 repeat covered 15.40 seconds with the installed
launcher and the original timer. The same launcher and daemon were
present throughout. The observer sent no keys and changed no service.
The extra column is a later sample of the same installation.

Another six readings during startup also saw no sleep process. From
19.02 to 96.45 seconds of uptime the sampled launcher, daemon,
SmartCast manager, UI and app manager kept their identities. The
launcher's child tick count stayed at four, including startup work.
These observations confirm the recurring work disappeared during the
sample. They cannot measure a sustained CPU saving, rule out an exit
between readings or establish physical app storage or standby behavior.

## Undo and decision

Restore the pre-trial **launcher alone**. Leave the saved storage
daemon and SmartCast manager unchanged. In the emulator 55 positions
differed in the 515-byte launcher. Both normal and interrupted undo
returned the entire system partition to its reference digest.

The interrupted check was repeated with change 1 in place. The test
raised a host exception after verifying the new launcher, then checked
the full 512 MiB system against the one-step baseline and all sectors
against the outer installation. Both comparisons passed. This models
an interruption that still permits cleanup. It cannot establish
recovery from a power cut or a failed boot on the TV.

A missing or duplicate daemon, changed identity, lost storage function,
early retry, unexplained exit or failed restore stops the comparison.
The original launcher replaced a lost child on the first check. Neither
the successful client pair nor a synthetic failure explains why the
first child vanished. There is no evidence the candidate prevents
that failure, or that a physical TV suffers it. The owner accepted
the small reduction in recurring work with that uncertainty.

For reversal on a working TV, plan for an authorized normal restart.
Verify the current file and restore only the private original. If the
shell still has the old file open and the remount fails, check the
bytes and mount before taking any other action. Two later PC tests
simulated both remount attempts failing. Installation and undo each
returned 75 with the intended bytes already present. Never repeat a
write based on the exit code alone. Verify read-only mode, original bytes,
one daemon and resumed polling after restart. Physical undo and
recovery from a failed boot remain untested. Keep changes 1 and 2
together as the baseline and wait for the owner before moving on.

[Controls and services](controls.md) ·
[Rollback checks](README.md#independent-rollback-evidence) ·
[Apps and services](../apps.md)
