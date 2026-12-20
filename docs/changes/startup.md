# SmartCast startup and exited children

**On hold.** One process-table entry disappeared. The service changed
parents, and its behavior during shutdown and failure remains open.
There is no measured performance gain.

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

## Risks and next evidence

The server now determines when its wrapper sees completion. Check a
failed launch, an unexpected exit, normal shutdown and restart before
considering the ownership change further. A missing, extra or restarted
server, a missing manager or a change in the other exit record invalidates
this comparison. Server presence cannot establish local phone control
or end-to-end Cast playback.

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
