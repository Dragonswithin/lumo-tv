# viziomDNSApp — mDNS discovery and identity

`viziomDNSApp` handles local discovery of the TV.

## What it does

The service advertises the television on the local network. It
uses information from the platform and the [SmartCast manager](manage.md).
Its presence explains how a phone can discover a TV. Discovery alone
does not establish that pairing, a remote action or playback succeeded.
Do not include identity caches or pairing information in reports.

## Why it matters for Lumo

[lumo-tv's virtual setup](../../AGENTS.md) keeps Bluetooth phone pairing
exclusive to Lumo TV: the TV advertises the Lumo service and the virtual
phone connects. The stock advertisement path is this program's
`_viziocast._tcp.` registration; anything lumo does to presence
(mDNS names, cast name, pairing tokens) should account for viziomDNSApp
re-registering from the manage values — changing the cast name in the
TV menu changes what this program advertises.
