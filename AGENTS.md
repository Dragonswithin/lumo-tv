# Working on Lumo TV

Lumo TV replaces the SmartCast userspace on the M60-D1. Start with
[what may change and when](docs/board.md), [the handoff](docs/handoff.md)
and the [current roadmap](docs/roadmap.md).

The product is a set of TV apps for installation from USB or over SSH
on an already rooted M60-D1 running its own stock firmware. Root access must
exist before installation. Do not provide rooting instructions, tools,
links or support. Never remove or break the owner's root access; see
[keeping root access](docs/install.md#keeping-root-access). Lumo may
add a key-only SSH fallback for root on a TV that already has root.
It never obtains root and never changes the owner's existing access.
Do not ship a version of Lumo for PCs, a replacement kernel or boot
image, boot media or stock firmware. Keep the emulator for development
only. The [desktop on the TV](docs/desktop.md) is not a PC version. Ken
asked for it as an optional extra, so a release may contain it.
Lumo TV does not offer device recovery.

## One guest start and one fixed fallback

Standing project rule from Ken, December 29, 2026. Applies to every
session and helper working on the reference TV.

- Boot the candidate once in a disposable, headless guest. Check startup
  and the changed behavior only. Use the recorded control. Do not start
  the previous version, run a round trip or repeat a passing check.
  Discard the guest and leave the reference image untouched.
- Keep one known-good release that runs the basic TV functions. The
  [handoff](docs/handoff.md) identifies it. Do not build, refresh,
  promote or test a rollback for each update. A successful update does
  not change the fallback. Change it only when Ken asks.
- Isolate changes during development. Put the ready, checked changes
  into one TV update with one planned restart. Do not install intermediate
  builds just to walk through their version numbers.
- If an update fails, return directly to the fixed fallback from outside
  the changed app, fix the problem and retry. Preserve owner data and
  access. Keep the normal updater's integrity and trial protections.

## Our own work

**Lumo reuses nothing of VIZIO's.** No code, data, text or artwork, whether it
is copied, translated or changed a little. This binds every program, test and
tool, every session and every helper. It is about what is in Lumo itself. The
[locked part of the TV](docs/board.md#never-change) and the firmware of its
chips stay on the TV, and Lumo runs on them.

- **What the stock files may teach.** How to talk to the TV's chips and to a
  phone: names and numbers of calls, registers and messages, what they take
  and answer, units, pins, electrical limits, the order that a chip needs, and
  the paths, words and key codes of the phone interface. A research page may
  quote a few words of a stock message.
- **Our own programs.** Write each one from the job it has to do, never from a
  decompiled function.
- **Our own choices.** Picture modes, sound presets, brightness curves, picture
  sizes, messages and layouts follow from what they are for. Write the reason
  next to the value. "The original has it" is not a reason.
- **Values of one TV stay on it.** Calibration and identifiers are read there.
  They are never in the source or a download.
- **When in doubt, ask.** If a value can be neither worked out nor read on the
  TV, the owner decides before it is used.

Run `make own-work` in `lumo-tv-vizio` before each commit. It compares the
source with the saved files of the TV and finds copied tables, texts and files.
It cannot see a translated function or a rounded value. The author and the
reviewer have to.

## What may change

[The limits](docs/board.md) are binding for every session. In short:

- **Goal.** Nothing of the original runs after the locked part, and Lumo does
  everything that a TV has to do. The project is not finished before that.
- **From the ground up.** Build on the [bare system](docs/board.md#from-the-ground-up),
  never around a stock program. That Lumo has no replacement yet is no reason to
  keep one.
- **Never.** The bootloader, its settings, the signed boot image (Linux 3.10
  kernel, `init`, `init.rc`, `/lib`, `/sbin`, drivers), the picture and sound
  firmware in `mboot`, recovery, partition layout, factory and protected data.
  Secure boot is on and stays on.
- **Yes.** Everything on the system partition, including the stock startup
  scripts. No signature protects it.
- **Last.** On a TV, the programs that it needs to stay on, network programs, and
  the base as a whole. They need a tested way back to the stock programs first.
- **Not rewritten.** The Cast receiver, streaming players and other companies'
  apps. None of them is on the bare system. The built-in Chromecast has to come back
  before the project is finished, as Google's own receiver on Lumo's base. The others
  may come back later. Each is an extra that the person using the TV turns on or off,
  removes or updates. Leave chip firmware as it is.
- **Optional.** Only the [base system](docs/board.md#the-base-and-the-extras) is
  required. The person using the TV can turn off or remove everything Lumo adds
  to it. Build each extra as its own part. The base never needs one.
- **Real TV testing.** Ken grants standing permission at this stage to test
  Lumo on his M60-D1, including normal updates of guest-checked builds,
  their planned restart, input changes and playback. Do not request fresh
  approval per build or test. After the relevant guest checks, prioritize
  real measurements. Change one thing at a time and use the
  [board procedure](docs/board.md#when-a-change-is-allowed).
- **Owner holds.** When Ken asks to use the TV or puts testing on hold,
  pause all physical access, including status reads, across sessions and
  helpers. Resume only when he releases it. An estimated duration never
  ends a hold. Coordinate one TV slot at a time. Ken waived advance
  notices for planned restarts and input changes on December 29, 2026.
  Follow his current sound and screen limits. Restore the original
  input and hand back the verified state.
  When Ken is away, use telemetry and record what remains unobserved.

## Protect the TV

- Use saved, redacted observations first. For hardware investigation,
  use only known non-mutating reads. Keep unqualified prototypes, raw
  device writes, ad hoc service restarts or reboots, boot changes, unknown
  buses or registers and recovery tests off the set. Use the normal
  updater for qualified releases. The testing grant preserves every
  locked boundary and excludes destructive work.
- Use existing hardware only and keep the case closed. Assume no vendor
  assistance. Use independent evidence and say plainly when recovery is
  unverified. A backup or an emulator result cannot establish recovery
  on hardware.
- Preserve normal startup, administrative access, local remote control,
  Cast, HDMI, audio, privacy preferences and update choices. Do not make
  startup depend on a new tool. Use the [starter with a way
  back](docs/board.md#replace-these-last), which leaves the stock startup
  line in place. An idle service may still be necessary.
- On December 29, 2026 Ken authorized one [passive
  listen](docs/roadmap.md#bluetooth) of ten seconds after guest tests and installation
  with Bluetooth off. On December 30 Ken also allowed his computer as
  the sole test peer after rehearsal. For each input device require fresh
  nearby counts of 0, 1, 0, 1 as the computer stops and starts. Stop on
  ambiguity or loss of Wi-Fi or radio service. Remove only the test bond,
  leave Bluetooth off and keep all other pairing and passkeys with Ken.
  Keep Bluetooth phone pairing exclusive to Lumo TV's virtual setup, with
  one exception: **Add a Phone** on Ken's TV. After the first pairing there
  on December 30, 2026 Ken allowed the page to stay in the builds for his
  TV. Only a person at the TV uses it, scans the code and chooses Allow. No
  session or helper starts a pairing there. Public releases leave the page
  out until Ken says otherwise.
  Do not resume stock proximity tests or change the stock radio. In
  that virtual setup the TV advertises the Lumo service and the virtual
  phone connects. Retain Wi-Fi and Bluetooth on the first screen, rear
  Volume buttons for navigation and Input to select without an IR handset.

## How to work

Build replacement applications in the emulator first. A complete
replacement can occupy the original role in a disposable guest. Keeping
both programs installed is optional. Discard the guest after a comparison
and verify that the reference stayed unchanged. Follow the standing TV
testing rule above.

Design the primary UI for Lumo Remote alone. Every page and escape path
must work with its existing controls. Preserve the Android client's API,
including key meanings, pairing and readbacks. Home Assistant's built-in
VIZIO integration uses the same API and
[must keep working](docs/roadmap.md#home-assistant) without an add-on. Keep
keyboard, mouse and gamepad events inside an app that explicitly accepts
them. The rear buttons above are for first pairing, before a phone is
available.

**Test only what changed.** Standing order from Ken, December 28, 2026,
for every version, session and helper:

- A check that passed on an earlier version is not run again, in the
  emulator or on the TV, unless the change touches what it checks.
- A package gets one start in the emulator, because the package is new,
  and one run over its changed parts. Unit tests and lint run only for
  the crates that changed.
- A package ships with what is ready. Unfinished parts go into the next.
- Use the recorded number of an earlier run as the control.
- Follow the [fixed fallback rule](#one-guest-start-and-one-fixed-fallback).
  Run `make own-work` before a commit.

Prefer `make reproduce`, `make review` and `make test` for the host tools.
Use the shortest check that answers the question. For a new experiment,
state what would distinguish the outcomes and stop when that evidence
is available. Run automated emulator checks headlessly. Keep the
emulator and virtual remote off the desktop unless the owner explicitly
requests a visible session.

Follow [one change at a time](docs/changes/README.md) in the guest and
on the TV. Record the exact starting
state, intended difference, control, outcome, regressions and undo for
each candidate. Keep independent candidates separate. Before considering
the next change, confirm the previous result or its reversal and update
the baseline. A guest result cannot override an owner hold.

Keep physical readings, emulator observations and hypotheses distinct.
Record the build, input, units, control, result and remaining uncertainty.
Never publish vendor binaries, dumps, raw logs, identifiers, secrets,
private endpoints or user data. Use a private temporary directory under
`/var/tmp` for large builds and generated media. Clean up on exit or
cancellation.

## Project boundaries

Change each project in its own checkout under `~/Projects`.

- `lumo-tv` holds the [base](base/README.md), original Rust applications, public
  comparison tools, redacted examples and documentation. Start with
  `make test-base`, `make test-home` and `make test-manager`. Use virtual phone
  events in the automated checks.
- `lumo-tv-vizio` holds private stock research, hardware observations,
  the stock OS harness and the change and rollback records. Keep the
  copied emulator code frozen.
- `lumo-tv-emulator` owns the QEMU device models, board simulation,
  desktop and virtual remote.
- `lumo-remote` owns the Android client. Preserve its stock SmartCast
  compatibility independently of the TV-side work.
