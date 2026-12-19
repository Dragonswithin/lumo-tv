# Working on Lumo TV

Protect the physical TV. Never use a test that could brick it. The emulator
is only for first-pass development and quick checks. A virtual success
does not establish physical compatibility or recovery.

Use saved, redacted observations first. Limit any physical comparison to
known non-mutating reads with no risk to boot, storage or device state.
Do not run experimental code on the set, change the boot path, write a
device, probe unknown buses or registers, or exercise recovery on it.

Keep emulator assumptions, dump observations and measured hardware facts
separate. Never publish vendor binaries, device dumps, secrets or user data.

Keep foreground emulator runs visible and put the remote next to the
screen during interactive testing. Check one change at a time. Use a
private temporary directory under /var/tmp for generated builds and
test media, and clean up on exit or cancellation.

## Phone setup

Bluetooth phone pairing is exclusive to Lumo TV. The custom TV advertises
the Lumo service and the virtual phone connects. Do not resume stock VIZIO
proximity experiments, restart stock services or change the physical set.
Keep Wi-Fi and Bluetooth choices on the first screen. Use the rear Volume
buttons to move and Input to select before pairing. Require no infrared
handset. Develop the Android client in its separate project.
