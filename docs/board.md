# M60-D1 system boundaries

The working baseline is one VIZIO M60-D1 on SmartCast 11.0.120.1-1,
firmware group 215. Treat the bootloader as locked and the installed
Linux 3.10 base as fixed. Lumo TV works above that boundary. Root on
a running OS provides access to software state. It cannot repair a TV
that never starts the services providing that access.

The [installation plan](install.md) assumes existing root access.
USB or SSH delivers an app package to the running TV. Lumo's rollback
scope is the previous app and its own settings. Historical boot
observations below document limits. Device recovery is outside the project.

## What belongs where

| Layer | Project decision |
| --- | --- |
| Bootloader, boot settings, kernel, recovery and partition layout | Leave intact. No startup dependency on a PC or USB stick. |
| Drivers, system libraries, panel, storage and audio hardware | Keep the interfaces used by SmartCast. No replacement of common libraries across the system. |
| Native Settings, app manager, per-service behavior | Compare one narrowly scoped change in a disposable guest. Track what else uses the same resource. |
| Original Lumo applications | Test one complete replacement per disposable guest. Keep physical startup and normal operation unchanged. |
| Bluetooth | The [saved driver inventory](bluetooth.md) describes the shared USB device. Use a software radio for Lumo pairing and app input. |
| Owner settings, local remote, Cast, HDMI and privacy controls | Preserve the existing behavior and choices. Verify regressions separately. |
| Review tools | Run on the owner's computer against redacted records. No device address, password or elevated host privileges required. |

The recorded CPU is a four-core ARM Cortex-A9. Before considering a
userspace component, check its architecture, calling convention, dynamic
loader, required libraries and system calls against the stock guest.
An ARM build alone cannot establish compatibility. The SmartCast
manager embeds its own runtime. Replacing a system interpreter would
not update that embedded code.

The [first Lumo observer](changes/manager.md#observer-inside-the-stock-os)
is a static ARMv7 Linux executable. It processed five synthetic
observations on the stock kernel in a disposable guest. The stock
remote and Settings still worked after it exited. In a separate
[physical trial](changes/manager.md#physical-observer-trial) the same
executable processed two PC-supplied observations on the M60-D1
and was removed. Direct hardware control remains untested.

## What the recovery tests established

**No independent physical recovery procedure is verified.** In a
disposable stock emulator the OS filesystem was absent while the
normal boot image, boot settings and recovery banks remained intact.
The experiment first verified a failed start without USB. It then
restarted with a read-only medium in the modeled top socket.

| Files present | Normal Linux starts | Watchdog resets | Recovery starts | File contents read |
| --- | ---: | ---: | ---: | --- |
| Two published update files | 8 | 7 | 0 | None |
| Matching signed installer alone | 8 | 7 | 0 | None |

The loader read directory entries. The disk remained without a usable
system until the emulator host supplied the missing filesystem. The
resets kept the virtual controller running. They are not separate AC
power tests. No fixed number of retries is known to trigger recovery.

In a separate factory configuration that already selected recovery,
the signed installer completed in the direct-display model. The
installer skipped two unconnected components. Recovery formatted cache
and data before checking for the installer. With the two published
files alone it then stopped without installing. These observations
provide no procedure for starting recovery on a failed physical TV.

## What the emulator can undo

The [independent rollback checks](changes/README.md#independent-rollback-evidence)
verified one changed file at a time against the whole disposable system
partition. Both existing service fixes remained present after undo.
A second cleanup restored the pristine virtual card. This works because
the host controls the guest disk even when guest software is unavailable.
The physical set has no equivalent verified path.

## What a backup can do

A saved file can support comparison while a working system is
reachable. Several historical changes affected the same launcher and
registration files. The December 19 record accounts for modified
versions of 14 of 17 changed system files. Three final versions and
a complete snapshot of the current state are unverified. Count added
files and deletions separately.

The [December 20 Settings change](changes/settings.md#physical-installation)
has its own original file, verified replacement and metadata. A fresh
read after installation covered this single file and checksums of
eleven related files. The [storage launcher](changes/storage.md#physical-installation)
has a second backup. Its check covered the script and 13 companion
files. The system mount stayed busy after the file changed and was
read-only again after one normal restart. Neither check repeated
the full inventory. Restoring either file requires a working TV.

Preserve the exact prior bytes, metadata, links, intentional absences
and the order of overlapping edits in the private research record.
Test restoration on the disposable copy. Reject a stale or partial
set. A working shell, a one-time fallback and an offline copy each
depend on different parts of the system.

## If a failure is observed

Keep a working authenticated session and preserve power. Record the last
change, visible state and timing. Avoid repeated power cuts, resets and
improvised recovery media. Leave an active update uninterrupted. A
network address or a working picture alone cannot establish access.
Keep the TV assembled and use only existing hardware. See the
[project rules](../AGENTS.md) and [current work](handoff.md).
