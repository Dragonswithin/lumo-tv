# Installing the optional Jellyfin client

December 29, 2026 on the M60-D1. [Lumo Player](../lumo-player.md)
is a native app. Litefin uses Web Engine and keeps its own sign-in.
The tests here start on the owner-only system. The
[first installation for another TV](../install.md) has separate
requirements.

## Preparing the updater

The application updater on `d429e9fe61ab` predates the inventory
check for Player, its CA notice and its connection to Base. The
new version also requires [separate confirmation](../alone.md#removing-lumo-player)
before keeping an update that removes Player and its local login.

Built the updater pair twice from `1fe7813e4046`. Both builds
matched. Only `lumo-start`, `lumo-update` and the release number
changed in `50f39774f5b3`. The saved inverse matched every byte
of the previous package. Web Engine kept its receipt. The isolated
guest verified all 11 programs and libraries, a new login, the
same host key, phone pairing and HDMI-5 in both directions.

The ordinary TV updater kept the trial. Both updater programs,
Base and Cast matched the saved hashes. A new login worked. The
receiver kept its identity and the same Web Engine was enabled.
HDMI-5 returned at 1080p120 SDR with low latency on and the same
processing and audio settings. No new kernel fault messages.
No change to the USB restore reader. No app was removed.

## Watching the services

Base in `b3e8e85e78f5` watches for a missing service socket or
a stalled reply. The guest checked Hub's Apps page without Player.
The TV started one Hub under its own user with both address space
limits at 64 MiB. Paired status, login, Cast, Web Engine, HDMI-5
and sound settings survived the update. The previous package is
`50f39774f5b3`. Only the guest was used to simulate failures.
The current Hub needs a separate update for namespace isolation.

## Keeping the reset decision across interruptions

In `59cdf33af641` a confirmed reset includes Web apps and their
local sign-ins. The next startup finishes pending cleanup before
it opens saved sessions. Guest checks cover incomplete cleanup
and continued administrative access. In the update guest a
disposable Web file survived an ordinary update. The inverse
restored the previous package.

The owner TV had no pending reset before or after installation.
All three Web app receipts remained. Login, phone control and
the previous HDMI and audio settings worked. We counted receipts
without opening any sign-in. No reset was performed. Rollback
restores the programs in `b3e8e85e78f5`. Rolling back a program
cannot restore data deleted by an intentional reset.
