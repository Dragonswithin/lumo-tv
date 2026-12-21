# Working on Lumo TV

Lumo TV targets the existing SmartCast userspace on the M60-D1. Treat
the locked bootloader, stock Linux 3.10 kernel, boot images, drivers and
base OS as fixed. Start with [the handoff](docs/handoff.md) and the
[current roadmap](docs/roadmap.md). Existing root access on one running
TV lets its owner inspect software. It cannot guarantee a way back into
a system that fails to start.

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
  redacted examples and documentation. Start with `make test-manager`
  for the separate input and app manager. Its replay and simulation
  modes have no live TV adapter.
- `lumo-tv-vizio` holds private stock research, hardware observations,
  the stock OS harness and the change and rollback records. Keep the
  copied emulator code frozen.
- `lumo-tv-emulator` owns the QEMU device models, board simulation,
  desktop and virtual remote.
- `lumo-remote` owns the Android client. Preserve its stock SmartCast
  compatibility independently of the TV-side work.
