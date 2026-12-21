# Resident services

**Keep the current services on the TV.** These checks ask whether a
process can leave and return in an isolated guest. A controlled
restart cannot tell us that viewing, setup or network features will
keep working in its absence.

## Which costs are worth investigating?

| Process | Reason to check it | Function to protect |
| --- | --- | --- |
| TCP diagnostic | One of two resident network test programs. Count each separately. | Built-in network diagnostics. |
| UDP diagnostic | It shares the executable name with the TCP process. One can disappear while the other remains. | The other diagnostic and ordinary network use. |
| [Wi-Fi provisioning launcher](../apps/cirrent.md) | Its resident shell is visible even when setup is idle. | First connection, saved networking and reconnection. Leave credentials and privacy settings alone. |
| [Amazon video helper](../apps/amazon-server.md) | Check the standing memory cost outside playback. | Launch, video and audio through the existing player. |
| [Serial bridge](../apps/rs232-server.md) | Determine which other services depend on its presence. | Input delivery and controller health. Treat this as a dependency check only. |

## Saved HDMI-5 cost on the physical TV

The [full table](../../examples/m60-residents.csv) groups all 67
resident processes in the saved observation. The 66 with stable
identities used 5,763 direct ticks. Processing the picture, showing
menus, managing apps and supporting the browser and Cast account
for 5,453 of them, or **94.6% of the measured direct work**.
That is **2.248% of the whole four-core TV**, including idle time
in the denominator. The native interface alone used 3,147 ticks.
Its [background thread](../apps.md#what-the-running-tv-showed)
used 0.988% of total CPU in that longer sample. The
[December 20 follow-up](observations.md#services-on-the-tv) found
0.127% over 15.87 seconds on the same signal format. Neither
installed change can be credited from these different samples.

| What to keep running | Why keep it | Least disruptive check |
| --- | --- | --- |
| Interface, platform and app managers | Input, sound and picture control | Read the two thread counters on a stable picture. |
| Browser, Cast and SmartCast | Local controls and playback may need them later. | Confirm original process identities during controls. Test playback separately. |
| Web servers, TV SDK, app installer and Cast supervisor | One server is the manager's parent service. The rest support local functions and app lifecycle. | Compare ownership with the existing setup. Preserve update choices. |
| Discovery, networking and clock | Removing a waiting process could prevent reconnecting or locating the set. | Observe ordinary remote operation without resetting connectivity. |
| System management, logging and wrappers | These groups include startup, process supervision and the owner's access. | Check the two known exit records. Leave the supervisors in place. |
| Storage daemon and launcher | They keep persistent data available. | Check one unchanged pair and count any new sleep children. |

The storage sleep child changed identity. Its CPU cells are blank.
The old launcher's 244 reaped ticks and the interface's 70 are kept
separate from the direct totals. The final proportional memory was
220,309 KiB, up 80 KiB. These snapshots predate changes 1 and 2.

```sh
python3 -sB tools/stock_review.py runtime examples/m60-residents.csv --total-ticks 242597
```

### Five service checks

The [four aggregate rows](../../examples/m60-costs.csv) cover seven
of the 67 resident processes in the [December 19 sample](../apps.md#what-the-running-tv-showed).
All seven kept their identities across 41 readings at 1080p120.

A later [five-second read](../../examples/m60-tv-followup.json)
found the same five optional leaders in both snapshots, with no
CPU ticks between them. It did not count the provisioning sleep
child or video helper launcher. Do not compare that short, narrower
total to this seven-process sample as a performance change.

| Group on this TV | Direct CPU ticks | Private KiB | Included |
| --- | ---: | ---: | --- |
| Network tests | 0 | 392 | Both diagnostic instances |
| Wi-Fi provisioning | 0 | 352 | Launcher and sleeping child |
| Amazon video | 39 | 1,696 | Helper and launcher |
| Serial bridge | 6 | 228 | One process |

Together they used **45 of 242,597 ticks**, about **0.019% of all CPU**,
and held **2,668 KiB** of private pages, 1.44% of the final private
total. These rows are a subset of the full table. Even eliminating all of
their measured CPU work would make little difference in this sample.
The two groups with zero ticks accounted for only 744 KiB. Work
outside the sample, dependent processes and user-visible costs
are unknown.

```sh
python3 -sB tools/stock_review.py runtime examples/m60-costs.csv --total-ticks 242597
```

## Guest measurement

Use a fresh offline reference with the accepted Settings and launcher
files for each case. Ask guest init to stop one named service once,
then start it once. Do not force an exit. Record service identities
before the request, during the stop and after restart. Require the
expected process to disappear and exactly one new instance to return.
For a diagnostic, the untouched peer must survive. Require the
interface, manager, servers, browser and Cast shell to keep their
identities. Look for a later watchdog request and requested standby.
Check the complete guest after undo.

Snapshot private pages in KiB for the named leaders. The two diagnostic
processes form one group because their task names are identical. A
missing process has no reading. A private-memory value excludes shared
pages and descendants. Counting pages before and after a process exits
does not measure total memory made available for playback.

## What to verify with the owner

Use the [five-second inventory](observations.md#service-ownership)
without interrupting any service. Stop if a service has already
changed identity. If a feature is in use, keep its dependency. When
requested, check normal remote behavior or a [specific playback session](../playback.md)
with the service intact. Do not reset Wi-Fi, trigger setup, start a
network benchmark or interrupt the controller bridge to investigate
idle cost. Never treat an untested function as unused.

The [SmartCast supervisor](startup.md) is a separate question.
Each stop above takes place in a disposable guest. No corresponding
stop is part of the TV procedure.
