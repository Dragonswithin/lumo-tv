# Working on Lumo TV

Lumo TV targets the existing SmartCast userspace on the M60-D1. Treat
the locked bootloader, stock Linux 3.10 kernel, boot images, drivers and
base OS as fixed. Start with [the handoff](docs/handoff.md) and the
[current roadmap](docs/roadmap.md).

The product is a set of TV apps for installation from USB or over SSH
on an already rooted M60-D1 running its own stock firmware. Root access must
exist before installation. Do not provide rooting instructions, tools,
links or support. Never remove or break the owner's root access; see
[keeping root access](docs/install.md#keeping-root-access). Lumo may
add a key-only SSH fallback for root on a TV that already has root.
It never obtains root and never changes the owner's existing access.
Do not ship a desktop version, replacement OS, boot
media or stock firmware. Keep the emulator for development only.
Plan and test app rollback from outside the changed app while the TV
is running. Lumo TV does not offer device recovery.

## Protect the TV

- Use saved, redacted observations first. Limit any physical comparison
  to known non-mutating reads with no risk to boot, storage or device
  state. No experimental code, device writes, service restarts, reboots,
  boot changes, unknown buses or registers, or recovery tests on the set.
- Use existing hardware only and keep the case closed. Assume no vendor
  assistance. Use independent evidence and say plainly when recovery is
  unverified. A backup or an emulator result cannot establish recovery
  on hardware.
- Preserve normal startup, administrative access, local remote control,
  Cast, HDMI, audio, privacy preferences and update choices. Do not make
  startup depend on a new tool. An idle service may still be necessary.
- Keep Bluetooth phone pairing exclusive to Lumo TV's virtual setup.
  Do not resume stock proximity tests or change the stock radio. In
  that virtual setup the TV advertises the Lumo service and the virtual
  phone connects. Retain Wi-Fi and Bluetooth on the first screen, rear
  Volume buttons for navigation and Input to select without an IR handset.

## How to work

Build replacement applications in the emulator first. A complete
replacement can occupy the original role in a disposable guest. Keeping
both programs installed is optional. Restore the reference and verify it
after every comparison. Nothing here authorizes a physical rollout.

Design the primary UI for Lumo Remote alone. Every page and escape path
must work with its existing controls. Preserve the Android client's API,
including key meanings, pairing and readbacks. Keep keyboard, mouse and
gamepad events inside an app that explicitly accepts them. The rear buttons
above are for first pairing, before a phone is available.

Prefer `make reproduce`, `make review` and `make test` for the host tools.
Use the shortest check that answers the question. For a new experiment,
state what would distinguish the outcomes and stop when that evidence
is available. Run automated emulator checks headlessly. Keep the
emulator and virtual remote off the desktop unless the owner explicitly
requests a visible session.

Follow [one change at a time](docs/changes/README.md) in the guest and
in any separately authorized future rollout. Record the exact starting
state, intended difference, control, outcome, regressions and undo for
each candidate. Keep independent candidates separate. Before considering
the next change, confirm the previous result or its reversal and update
the baseline. An emulator result never authorizes a physical change.

Keep physical readings, emulator observations and hypotheses distinct.
Record the build, input, units, control, result and remaining uncertainty.
Never publish vendor binaries, dumps, raw logs, identifiers, secrets,
private endpoints or user data. Use a private temporary directory under
`/var/tmp` for large builds and generated media. Clean up on exit or
cancellation.

## Project boundaries

Change each project in its own checkout under `~/Projects`.

- `lumo-tv` holds original Rust applications, public comparison tools,
  redacted examples and documentation. Start with `make test-home` and
  `make test-manager`. Use virtual phone events in the automated checks.
- `lumo-tv-vizio` holds private stock research, hardware observations,
  the stock OS harness and the change and rollback records. Keep the
  copied emulator code frozen.
- `lumo-tv-emulator` owns the QEMU device models, board simulation,
  desktop and virtual remote.
- `lumo-remote` owns the Android client. Preserve its stock SmartCast
  compatibility independently of the TV-side work.
