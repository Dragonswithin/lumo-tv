# What Lumo TV may change on the M60-D1

These are the rules for every session, contributor and repository: what may
be changed on the TV, what may not, and when. They cover one VIZIO M60-D1 on
SmartCast 11.0.120.1-1, firmware group 215.

**The goal.** The project is finished when nothing of the original runs after the
locked start, and Lumo does everything that a TV has to do.

**The limit.** The TV must always still start. Lumo never touches the locked
start and never makes a change on a real TV that could keep it from starting.

| Part of the TV | May it change? | When, or why not |
| --- | --- | --- |
| [The locked start](#never-change): loader, its settings, kernel, drivers and recovery | **Never** | Secure boot is on, and nothing can repair it. |
| Factory data, protected data and the partition layout | **Never** | They belong to this one TV. |
| The owner's [root access](install.md#keeping-root-access) | **Never** | It is the only way in. Lumo adds its own backup login beside it, with one startup line. |
| [Stock programs, startup scripts and apps](#what-lumo-can-replace) | **Yes** | One at a time, through the [three steps](#when-a-change-is-allowed). |
| The whole system partition, for [Lumo's base](#from-the-ground-up) | **In the emulator** | On a TV Lumo [lies over it](../base/README.md#beside-the-original), and everything of the original stays there. That works in the emulator and has not been on a TV. |
| [Programs the TV needs to stay on](#replace-these-last) | **Yes, last** | Only behind a starter that returns to the stock program by itself. |
| Wi-Fi and network programs | **Yes, last** | Only once an undo works without a network. |
| [Cast, streaming players and other companies' apps](#managed-not-rewritten) | **Managed, not rewritten** | The person using the TV turns each one on or off, removes it or updates it. |
| [Anything Lumo adds to the base system](#the-base-and-the-extras) | **Always optional** | The person using the TV can turn it off or remove it. |
| [Chip firmware and secure hardware](#managed-not-rewritten) | **No** | It is closed and does not run on the main processor. |

## Never change

**Secure boot is on and cannot be turned off.** The setting is burned into
the TV's chip. The TV is built to start only images signed by VIZIO, and
nobody outside VIZIO has that key.

| Never write to | What it holds | Why |
| --- | --- | --- |
| Hardware boot areas | The loader | Without it nothing starts, and no repair is known. |
| `mboot` | Firmware for the picture and sound processors | The loader checks it and starts it before Linux. |
| `env` | The loader's settings | It is not signed, but it is read first. With both copies damaged the emulated TV no longer started. |
| `boot` | One signed image: the Linux 3.10 kernel, `init`, its start list `init.rc`, the base libraries in `/lib`, the tools in `/sbin` and the drivers | Any change breaks the signature. What this TV would do then is unknown. The owner has ruled out that test. |
| `recoveryA`, `recoveryB` | VIZIO's installer | Stock updates need it. |
| `factory`, `protected`, the reserved areas and the secure storage area | Data that belongs to this one TV | It cannot be made again. |

A stock firmware update replaces the system partition. It would remove Lumo
and its backup login. Update choices stay with the owner.

## From the ground up

**Everything on the system partition goes, and Lumo is built on what stays.** The
owner decided this on December 23, 2026. Until then the plan was to replace one
program at a time beside the others. That made Lumo larger with every program that it
had to get along with.

- **The bare system** is the locked start above and nothing else: loader, kernel,
  `init` with its start list, base libraries, the tools in `/sbin`, drivers, and the
  firmware of the chips. In the emulator the system, Cast, cache and data partitions
  are empty before Lumo gets there.
- **A missing part is missing** until Lumo has it. No stock program stays because
  Lumo has nothing for its job yet.
- **No stock app stays either.** The built-in Chromecast [has to come
  back](#managed-not-rewritten) before the project is finished. Others can, as
  [an extra](#the-base-and-the-extras).
- **[Lumo's base](../base/README.md)** does the work: it keeps the TV on, then come
  picture, keys, inputs with sound, settings, standby, network and phones. Home and
  apps come last.
- **On a TV nothing is deleted for it.** Lumo [lies over the
  original](../base/README.md#beside-the-original) while it runs, and the whole
  original is one restart away. This also leaves the built-in Chromecast on the TV until
  Lumo can run it.
- **The owner can then make Lumo the only system.** [This way](alone.md) deletes everything
  else and needs a USB drive with a signed release, because no way back stays on the TV.
- **On a TV this decision alone changes nothing.** The [steps below](#when-a-change-is-allowed)
  hold for the base too. Before anything of the original is deleted there, two things
  must have worked: Lumo's [own root login](roadmap.md#managing-root-access) from another
  computer, and the way back to the whole original.

The rest of this page also covers a TV that still runs its stock programs.

## What Lumo can replace

**The lock ends where the system partition begins.** The stock startup
programs are on our side of it. Three findings support this:

- **The kernel does not check these files.** The saved kernel contains no
  disk verification, no file signatures and no driver signatures. `init`
  mounts the partition like an ordinary disk.
- **The reference TV already runs this way.** It has 19 changed stock files
  there, including the script that starts the TV software. It has restarted
  normally several times since.
- **The start list points at files we can replace.** It names 46 services,
  and 44 of them start from the system partition. The list and its order are
  locked. The programs in those 44 places are not. Three of them belong to
  Cast and Amazon's player, which Lumo [manages](#managed-not-rewritten)
  instead. That leaves 41 for Lumo.

| Kind | Examples | Plan |
| --- | --- | --- |
| Screens and control | SmartCast Home, the phone API, Settings, app switching | Write our own. |
| Background services | Storage, discovery, clock, app installer, logging | Write our own. Leave a function out only if the owner agrees. |
| Network | Wi-Fi, DHCP, web server | Our own, in [`lumo-net`](../net) and [`lumo-phone`](../phone). |
| Hardware services | Picture, sound and panel control, the link to the power controller | Our own, in [`lumo-base`](../base/README.md). They talk to closed drivers whose rules we first had to learn. |

The [service inventory](apps/index.md) lists the programs. The
[roadmap](roadmap.md#finish-line) tracks what has been replaced.

While stock programs remain, keep what they share. Leave the common system
libraries in place until nothing stock uses them. The owner's settings,
remote, HDMI, sound, Cast and privacy choices must work as before.
On December 29, 2026 Ken authorized one [passive listen](roadmap.md#bluetooth)
of ten seconds after guest tests and installation
with Bluetooth off. On December 30 Ken also allowed his computer as
the sole test peer after rehearsal. For each input device require fresh
nearby counts of 0, 1, 0, 1 as the computer stops and starts. Stop on
ambiguity or loss of Wi-Fi or radio service. Remove only the test bond,
leave Bluetooth off and keep all other pairing and passkeys with Ken.

## Replace these last

**A program can be replaceable and still stop the TV.** A separate controller
cuts the power when the TV software stops reporting. In the emulator each of
these alone caused an endless restart loop when it could not run:

- the script that starts the TV software, `dcp_sys.sh`
- the TV interface, `sysapp`
- the launcher of the platform service, `run_plfapp.sh`

Recovery never started by itself. The emulator could be repaired only from
the computer that runs it. A real TV has no such help.

- **Assume that a program belongs here** until a guest test shows that the TV
  stays on without it. The cleanup script that starts the backup login passed
  that test.
- **Use the way back.** Lumo's [starter](../home/starter/README.md) runs our
  version in the program's place. After a failed start the stock program
  runs again without any help. Only a power cut gives our version one second
  try. The stock startup line stays where it is, so a missing or damaged
  starter changes nothing. In the guest it has carried the phone API's manager
  through restarts, a crash, a hang and power cuts.
- **Test each of these programs for itself.** It must not report success
  before the TV has stayed on for a while. If it reports too early and then
  takes the TV down, the next start tries it again. None of them has used the
  starter yet.

## Managed, not rewritten

**Lumo does not write its own Cast receiver or streaming players.** None of them is on
the [bare system](#from-the-ground-up). The built-in Chromecast has to come back before
the project is finished: Google's own receiver, running on Lumo's base. The others may
come back. The person using the TV should be able to turn each one on or off, remove it
or update it. The [roadmap](roadmap.md#managing-cast-and-streaming-apps) describes both.
Nothing of it exists yet. A separate
[Lumo Player](roadmap.md#lumo-player) is planned for media from the owner's
own server.

**Stock software only where copy protection forces it.** The owner set this rule on December 30,
2026. What works with Lumo's own browser, Lumo Player or another program of Lumo has to use that.
A service gets the original's browser only if its films need the TV's licensed path, and this is
checked in Lumo's browser first. The parts that stay for it are as few as possible: the browser,
the libraries it can't start without and the signed programs. The menu, picture, sound, remote,
network and start around it are Lumo's own. If a service later works without them, it moves over.

Secure boot does not protect these files, so managing them is possible. A
rewritten version would most likely be refused:

| Part | Why it is not rewritten | Where updates come from |
| --- | --- | --- |
| Google Cast | Phones need a certificate that Google issues to the TV maker. | Google. The installer accepts only packages signed by Google. |
| Netflix, Prime Video and other protected streaming | The services accept only licensed players, whose keys are tied to this TV. | VIZIO's app and firmware updates for this model. |
| The [browsers](apps/browser-stacks.md) that streaming apps run in | Most of these apps are web pages. Protected video in them needs closed parts that were built for exactly these browsers. | VIZIO's app and firmware updates for this model. |

Lumo cannot offer a version that the maker does not publish for this TV.

Two other parts stay exactly as they are. Firmware for the picture, sound,
HDMI and Wi-Fi chips is closed, including its copies on the system partition.
Programs inside the secure hardware are signed and run outside Linux.

## The base and the extras

**Only the base system is required.** The person using the TV can turn off or
remove everything that Lumo adds to it. Nothing in the base needs an extra.

| | What belongs to it |
| --- | --- |
| **Base** | What a TV needs to be a TV: starting, picture and sound, inputs, menus and settings, the remote and phone control, the network. Here Lumo replaces a stock program with its own. The way back to the stock program stays. |
| **Extras** | Lumo Player, Home Assistant, Bluetooth accessories, AI control, automatic updates, the protection service, the backup login, locked apps, Cast and the streaming players. |

The owner finds them on the TV under **Home → Extras**. That page
[works in the guest](../home/service/README.md#in-the-running-guest), and the
owner's choice survives a restart. Every extra follows these rules:

- **It is separate.** It has its own program, settings and permissions. The
  base starts and works without it and never waits for it.
- **Off means off.** Neither the part nor a program that it has started runs.
  It uses no memory, opens no port and has no tile. It stays off after a
  restart. Its settings are kept for later.
- **Removed means gone.** Its program, settings, sign-ins and permissions are
  deleted. It can be installed again.
- **No surprises.** Before removal, Lumo says what else would stop working. For
  the backup login it says whether another tested way in remains.
- **It is tested that way.** The base must pass its checks with each extra
  missing, turned off, removed and crashed.

## When a change is allowed

1. **In the emulator: any time.** Everything outside the locked start may
   change without asking. Work on [one change at a time](changes/README.md)
   in disposable guests. Check that the reference image stayed untouched.
2. **Ready for a TV: when all of this has passed in the guest.** Each point
   has to pass once. A later version repeats a point only if it changes
   what the point checks.
   - It does the original's whole job, including the phone's existing keys.
   - The TV starts, stays on and returns to its input. Other services behave
     as before.
   - A power cut at any moment of adding or undoing it leaves a TV that
     starts.
   - Keep the known-good fallback available outside the changed program.
     Use the [fixed fallback rule](../AGENTS.md#one-guest-start-and-one-fixed-fallback)
     for reference TV updates. Earlier evidence for undo stands.
   - A new login works through the owner's own SSH server and through the
     backup login.
   - A program from the "last" list returns to the stock version by itself.
3. **On the reference TV during the current Lumo testing stage.** On
   December 26, 2026 the owner granted standing permission for real TV
   testing, replacing the earlier per-build approval rule. Once the
   relevant checks pass, proceed to the set without another prompt.
   This covers normal updates of checked builds, a planned restart,
   input switching, playback and return to the fixed fallback on failure.
   Open a new login first. Combine ready, separately checked changes in
   one update and restart once. Check the files, access, services and
   screen, then record the result before another update.

Coordinate a single slot across sessions before connecting. On
December 29, 2026 the owner waived advance notices for planned
restarts and input changes on this TV. Respect current sound and
screen limits. Return to the original input after testing. When the
owner is away, report measurements and leave in-room observations
unconfirmed.

**An owner hold overrides the testing grant.** Pause all TV access,
including status reads, in every session and helper until the owner
releases the TV. A time estimate does not release it. The standing grant
applies to this testing stage on this set. It never authorizes a
destructive installation, recovery experiment or change to the locked
start. See the [current handoff](handoff.md) for the installed system.

## If SSH is lost

Every way in needs a TV that starts and has a working network. That is true
for the owner's SSH server and for the backup login. Beyond them **there is
no proven repair**.

**Keep a USB drive in the TV empty.** The loader checks the top USB port each
time the TV starts and can act on files there before Linux runs. In the [recovery tests](#what-the-recovery-tests-established)
no drive repaired a TV whose system was missing. In a separate test recovery
erased the owner's data before it looked for the installer. A recovery file
belongs on the drive only after it has passed in the guest. The
exception is the drive for [restore mode](alone.md#restore-mode), which only has a file
that the loader does not know.

## Before building a replacement

Write it from the job it has to do. The stock program may only show how to talk
to the hardware and to a phone. The [project rules](../AGENTS.md#our-own-work)
say what that allows.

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

Root on a running TV gives access to its software. It cannot repair a TV
that never starts the services providing that access. Recovering a device is
outside this project.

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
