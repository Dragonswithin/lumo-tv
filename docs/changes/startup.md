# SmartCast startup and exited children

**On hold.** One process-table entry disappeared. The service changed
parents. Both modes reached requested standby in the emulator.
There is no measured performance gain.

On the [installed TV](observations.md#services-on-the-tv) the
manager, two servers and storage pair stayed present between the
two checks five seconds apart. The manager's server still had
`init` as parent. Both exited records were present. The original
SmartCast launcher remains installed.

## What changes

The original `init_scpl.sh` starts its last service in the background
and finishes. Its parent, `logwrapper`, can retain the shell's exit
record. The candidate lets the same shell become the service with
`exec`. It keeps the command arguments, previous startup checks,
both saved service builds and the other server instance.

The change does not affect the second exit record. That child is a
different `logwrapper` owned by `amapp`. The live wrapper supervising
the manager is distinct from both exited children. The public project
has no proposal to replace all wrappers or modify the app manager.

## Emulator result

Use one fresh current-service guest per variant. After the HDMI-1
title, identify the manager's server by following its live parent
chain. Require the same process start times, two readings that agree,
working Menu → Audio → Exit and a later watchdog request. Each guest
ran through at least 30 nominal guest seconds of observations.

| Observation | Original | Shell becomes service |
| --- | --- | --- |
| Server parent | `init` | `logwrapper` |
| Exited startup shell under its wrapper | 60 of 60 | 0 of 60 |
| Exited wrapper under the app manager | 60 of 60 | 60 of 60 |
| Running servers and managers | 2 and 1 | 2 and 1 |
| Missed readings | 0 | 0 |
| Sample span, host wall seconds | 120.852 | 120.805 |

The hardware records showed two recurring exited children with zero
resident pages and zero CPU consumption. They did not grow in number.
The guest result offers no evidence of an accumulating memory leak on
the TV.

## Check during menu and volume use

On active HDMI-1 the original and candidate each handled the
[13-input sequence](controls.md), including both levels of Back and
the final unmuted volume. Their nine settled screen captures matched.
The original server had `init` as its parent with two exited records
in 88 readings over 178.580 wall seconds. The candidate had
`logwrapper` and one record in 90 readings over 182.074 wall seconds.
Each retained the expected two servers and one manager. No service
reading was missed in either observation window.

Both boots had the original storage launcher. Each had ten distinct
sleep children. This reinforces the separation between the polling
change and the server's parent. The startup change should stay on hold
despite the matching controls.

## With Settings and the waiting launcher installed

Both fresh reference guests ran the same read-only UI, server and
storage observers on empty HDMI-1. The parent change was the only
experimental difference. Each provided 91 application readings,
including 76 after settling, without a miss.

| Observation | Original final launch | Shell becomes service |
| --- | ---: | ---: |
| Manager / servers | 1 / 2 | 1 / 2 |
| Parent of the manager's server | `init` | `logwrapper` |
| Exited startup shell / other exited wrapper | 1 / 1 | 0 / 1 |
| Direct observations of the same storage pair | 520 | 518 |
| Sleeping children in six separate launcher checks | 0 | 0 |
| Keypad press / OS power request / power removed, wall s from guest entry | 310.020 / 314.574 / 363.900 | 310.313 / 314.874 / 362.055 |

The controller cut main-board power after each request. That verifies
the guest standby sequence. It cannot establish how all user sessions
ended. Use
`python3 -sB tools/m60_services.py` for the [interval records](../../examples/m60-services.csv).

## Service restart and a client check

On a new guest, ask the operating system to stop the manager's
service group once and start it once. Check which processes left
and which survived. Repeat on a separate boot with a local client
reading the power state before the stop and after the restart.
Exercise both startup scripts independently. The observation window
starts before the stop and ends before requested standby.

| Settled interval on all four boots | Managers | Servers | Original servers still running | Readings per boot |
| --- | ---: | ---: | ---: | ---: |
| Before stop | 1 | 2 | 2 | 12 |
| After stop | 0 | 1 | 1 | 14 |
| After restart | 1 | 2 | 1 | 24 |

All four boots had 99 service readings including transitions, no
missed observations, and 16 watchdog requests. A new manager and
one new server appeared. The independent server kept its identity.
Each supervisor returned to its own original parent and exit counts.
In the two client tests, all four local reads returned HTTP 200,
the success token and the expected power value. These checks kept
the guest disconnected and retained no response body.

One observation during startup of the replacement in the client
test with `exec` saw four browser processes. The surrounding samples
and the settled interval had the same three. The cause is unknown.
The process counts in the table apply only to settled intervals.
This test cannot establish external phone access or Cast playback.

## Failed first start

**Both versions retried on their own.** In one pair of disposable
guests the first launch pointed at a missing program. In another
pair a substitute ran for five guest seconds and exited with code
23. The next launch always used the ordinary server. Each row
below measures one guest, using the guest clock.

| First launch | Startup | First attempt to automatic retry | Exit notice to retry |
| --- | --- | ---: | ---: |
| Missing program | Original | 5.60 s | Unmeasured |
| Missing program | Shell becomes server | 4.11 s | Unmeasured |
| Five-second substitute | Original | 5.19 s | 0.11 s |
| Five-second substitute | Shell becomes server | 5.24 s | 0.20 s |

The last column starts at the substitute's final message just
before it exited. The retry marker precedes launching the server.
Neither timestamp says when the client was ready. One example per
condition cannot establish a faster restart.

The prediction was that the manager would stay absent until an
explicit restart. The [report](../../examples/m60-services.csv)
flags that prediction as failed in **all four** cases. By the
first settled interval each already had one manager and two
servers. A later stop and start produced a separate launch.
All four completed 99 service readings apiece with no missed
observations, a surviving independent server and requested standby.

Across the four restart comparisons per startup mode, three of
the proposed boots briefly showed a fourth browser process after
the explicit start. The ordinary cycle without a client read
and the four original boots showed three. All eight retained
the original three browsers and five Cast processes at each
successful reading. The final sets matched. The observations
cannot determine why an extra process appeared or whether a
playback session would continue.

Two earlier attempts with the original startup script were
excluded. One lost its first storage daemon before the service
measurements. The other had no confirmed stop marker. The
retries repeated each phase label so a missing event would be
less likely to go unnoticed. Duplicate labels with the same
timestamp count as one event.

## Request to exit while serving

The next pair tested a running server. Each guest recorded the
identity of the server launched by its own startup script. After
confirming that identity twice and reading the power state, the
guest requested an orderly exit exactly once. It never requested a
restart. The expected replacement was **not observed**.

| Observation | Original | Shell becomes server |
| --- | ---: | ---: |
| Service readings across the trial | 104 | 104 |
| Missed readings | 0 | 0 |
| Original manager and servers still present at the end | 1 and 2 | 1 and 2 |
| Successful power reads before and after | 2 of 2 | 2 of 2 |
| Guest seconds from request marker through final marker | 32.05 | 32.05 |
| Storage identity readings | 537 | 538 |

Both guests continued servicing the watchdog and reached requested
standby. The request itself succeeded. The original process
identities remained visible throughout the readings. This leaves
the behavior after an actual serving-process crash unknown.

## Risks and next evidence

The server now determines when its wrapper sees completion. A
controlled restart does not cover the loss of a serving process or
session continuity. A missing, extra or restarted
server, a missing manager or a change in the other exit record invalidates
the ordinary steady-state comparison.

## Undo

Restore only the original 1,097-byte startup script. The trial changed
86 byte positions. Both normal and interrupted undo preserved the
two existing service builds and restored the complete system digest.
The original behavior includes the startup shell's retained record.
Undo should also restore its original service ownership, so a later
behavioral check must look for the original parent again.

[Controls and services](controls.md) ·
[Rollback checks](README.md#independent-rollback-evidence) ·
[Playback limits](../playback.md) · [Service notes](../apps.md)
