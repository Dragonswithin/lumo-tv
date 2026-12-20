# RS232Server — MCU bridge and virtual-key server

`RS232Server` connects the main board to the TV's controller. The
reference build uses it for remote input and controller health checks.
The running program used the controller interface on December 20.

## Why it matters for Lumo

A key can be acknowledged before the UI responds. Check the settled
screen separately. The firmware's watchdog also depends on regular
communication between components. The [emulator comparisons](../changes/README.md)
require a later watchdog request after the last action. They leave
the real controller and its configuration alone.
