# Lumo TV

Lumo TV is a set of original applications for the VIZIO M60-D1. We
are building them one at a time alongside the existing SmartCast
system. The first is the [input and app manager](manager/README.md).
The existing TV still handles everyday viewing, remote control, audio
and playback.

**The bootloader stays locked and the base OS stays in place.** The
owner already has root access on one running TV. That access makes it
possible to inspect service behavior and compare installed software.
It depends on the OS starting successfully. There is no verified way
to recover this set from an early OS failure.

## See the TV's current input on Linux

**Lumo TV Status** shows the selected input, resolution, refresh rate
and dynamic range reported by the TV. It checks once when opened and
again on **Refresh** or **F5**. It sends no keys and keeps no connection
open between readings.

![Example of Lumo TV Status showing HDMI-5 at 1080p, 120 Hz and SDR](manager/examples/status.png)

With a [paired Lumo CLI](https://github.com/Dragonswithin/lumo-cli),
Rust, Cargo, Make and Python 3.11 or later, run `make manager-status`
for a single text reading. For the window, install PySide6 and run

```sh
make install-manager-view
lumo-tv-status
```

Open **Lumo TV Status** from Applications, or use
`lumo-tv-status --text` in a terminal. To undo the PC install, close
the window and run `make remove-manager-view`. The [viewer guide](manager/README.md#pc-status-view)
explains how it checks the reading.

The same [Rust observer ran briefly in RAM on one M60-D1](docs/changes/manager.md#physical-observer-trial).
It exited and was removed. The PC viewer works with the original TV
services and needs no root access or TV installation.

## Try the manager offline

Use a Linux PC with Rust, Cargo, Make and Python 3.11 or later. The
first build needs the locked Rust dependencies. No TV, credentials,
stock files or root access are required.

```sh
make manager-demo
make manager-replay < manager/examples/status.jsonl
make test-manager
```

The demo simulates switching to HDMI-5, waiting for an app to become
ready and returning to the last input. It replays verified guest
selections, an interruption by the existing remote and an unavailable
User Manual page. The replay command only observes saved data.
The simulator and replay commands cannot control or install anything
on the TV.
See the [checks and limits](docs/changes/manager.md) and
[plan for moving one function at a time](docs/roadmap.md).

In the emulator, all five HDMI ports matched the requested inputs.
A 1080p120 test picture returned on HDMI-1 after a switch to empty
HDMI-5, and the existing Settings controls worked after Lumo exited.
The ARM observer also ran inside stock Linux alongside the original
apps. It used zero CPU ticks over a 5.06-second guest idle sample.
The physical TV still uses its existing controls.

## Reproduce the results

Start with the [M60-D1 guide](docs/reproduce.md). It explains why
each change was made, the measurements and the limits. The
[offline builder](tools/m60_files.py) can reproduce the two
December 20 edits from your own exact files. No vendor files are
included. The [earlier guides](docs/reproduce.md#earlier-work-in-order)
cover the original storage daemon, SmartCast, privacy and app changes.

Run these commands on a computer with Python 3.11 or later and Make.
They work offline without root, a TV, a firmware download or an emulator.

```sh
make reproduce
make review
make review-changes
make review-candidates
make test
```

Start with `make reproduce` to review Settings, the Exit key, storage,
the PC controller and the separate emulator timing. The [change records](docs/changes/README.md)
track each improvement separately. `make review-changes` shows how
quickly Down reaches Audio
after Menu, compares [controls and services](docs/changes/controls.md),
checks [storage sessions and standby](docs/changes/storage.md#storage-sessions-and-standby)
and reports whether each file was restored in the disposable guest.

Use `make review-candidates` for the [remaining proposals](docs/changes/next.md).
The [HDMI-5 follow-up](docs/changes/observations.md) found 0.127%
background CPU over 15.87 seconds. Both Exit and Back restored video.
Six storage readings again found no sleep child. Keep the two
installed changes and the original timer.

## Faster PC remote

On the same TV, [Lumo CLI](https://github.com/Dragonswithin/lumo-cli)
now reads status in **305 ms** at the median, down from **1,243 ms**
with the full information page. All six values matched across twelve
reads. Use `lumo-cli remote` for repeated keys. On an open connection,
Menu completed in **26.5 ms** versus **164.7 ms** from a fresh command.
These are [PC response times](docs/remote.md#faster-pc-commands).

On screen, Settings reached the same visible threshold in **120–168 ms
connected** and **404–457 ms fresh** in one [camera comparison](docs/changes/observations.md#fresh-and-connected-menu).
Both Exit presses restored the HDMI-5 picture. Open the
[interactive comparison](docs/changes/menu-comparison.html) locally
to see how the time between frames affects the result.

## Settings and storage

The [review tool](tools/stock_review.py) compares two versions of the
native Settings transition and checks whether the source was visible
before and after closing the menu. The [example](examples/settings.csv)
contains redacted **emulator** timings with the existing storage and
SmartCast service fixes in both runs.

| 1080p120 input | Median time to reopen Settings | What the viewer showed |
| --- | ---: | --- |
| HDMI-1 | 1,852 → 1,077 ms | Video returned after all four dismissals on each run. |
| HDMI-5, first visit | 1,728 → 1,093 ms | Both runs showed a black overlay. |
| HDMI-5, [second visit](docs/hdmi.md#revisiting-hdmi-5) | 1,885 → 1,085 ms | Both runs showed video after every Exit and Back. |

On active HDMI-1, pressing Down immediately after Menu reached Audio
17.4% sooner on repeats. All [seven rows](docs/changes/settings.md#all-seven-rows)
also passed a separate screen comparison. With no source attached,
the first trip to Audio took 74 ms longer. On HDMI-5,
[selecting the port first](docs/hdmi.md#selecting-hdmi-5-before-attaching-the-source)
still left the preview black when the source was connected. Video
was visible in a separate pair after a round trip through HDMI-1.
That pair is in the [follow-up measurements](examples/hdmi5-repeat.csv).

These times are from the emulator. On December 20, the owner approved
a [persistent Settings change](docs/changes/settings.md#physical-installation)
on one M60-D1. The [first camera check](docs/changes/settings.md#camera-check-on-hdmi-5)
showed five positions on three openings. After one normal restart,
the panel appeared at full width on [all three repeats](docs/changes/settings.md#camera-check-after-restart).
[Exit](docs/remote.md#exit-on-the-m60-d1) and Back restored the
HDMI-5 picture. In a [separate timed opening](docs/changes/observations.md#opening-delay)
on the real TV, the first camera frame with all five strips past
halfway arrived **573–630 ms after the PC started Menu**. That range
includes controller time. There is no equivalent measurement with
the old animation to compare against it.
Open the [offline frame viewer](docs/changes/menu-timing.html)
in a browser to inspect the recorded numbers.

All four experiments passed normal and interrupted filesystem undo in
the emulator. That cannot establish recovery from a failed physical
boot. In a [fresh emulator pair](docs/changes/storage.md#with-one-step-settings-installed)
with the accepted Settings file, the waiting storage launcher removed
ten periodic sleep processes during the controls check.

The owner approved the [storage launcher](docs/changes/storage.md#physical-installation)
as change 2. After one restart, the TV had one stable storage daemon
and a read-only system mount. Two 15-second checks on HDMI-5 saw
four distinct sleep processes before the change and none afterward.
The sustained CPU saving is unknown. An [early storage exit](docs/changes/storage.md#following-the-first-retry)
in the emulator remains unexplained. The [startup change](docs/changes/startup.md) and
[shared timer](docs/changes/timer.md) remain on hold.

The tool also [ranks a saved process sample](docs/build.md#review-a-process-sample)
without counting a service's exited children as its own CPU time. Try
it with [synthetic data](examples/processes.csv).

```sh
python3 -sB tools/stock_review.py runtime examples/processes.csv --total-ticks 4000
```

## Priorities

- **Inputs and apps.** Confirm selection separately from signal, verify
  the requested app is ready and let the existing controls take over.
- **Native menus.** Measure first opening, reopening, navigation and
  dismissal separately. Keep the stock picture and input controls.
- **Background work.** Focus on repeated polling and service supervision.
  Keep startup, failure handling and the existing owner controls intact.
- **Privacy and local control.** Preserve the owner's choices, the paired
  remote, discovery, casting and playback. An idle service may still
  handle a remote key or a sender request.

[Roadmap](docs/roadmap.md) · [Current handoff](docs/handoff.md) ·
[Offline tools](docs/build.md) · [System and recovery limits](docs/board.md)

| Area | Guide |
| --- | --- |
| Original Lumo input and app manager | [Build, replay and protocol](manager/README.md) |
| Native UI, application services and CPU time | [Apps and services](docs/apps.md) |
| Video return and menu timings | [HDMI and Settings](docs/hdmi.md) |
| SmartCast control and key behavior | [Remote control](docs/remote.md) |
| Receiver, audio, video and streaming | [Playback and Cast](docs/playback.md) |

## Scope

This checkout contains open tools and redacted examples. Stock research,
private backups and hardware change records stay separate. The
[Lumo TV Emulator](https://github.com/Dragonswithin/lumo-tv-emulator)
supports early checks on a PC. [Lumo Remote](https://github.com/Dragonswithin/lumo-remote)
is the separate Android client.

The `m60/`, `lab/` and `apps/` sources are for a separate virtual
system. They do not run on the locked TV. You can reproduce the
SmartCast results without building them.

There is no general TV installer. The earlier, model-specific guides
include optional administrative commands that can change a running TV.
Keep the physical TV assembled, the startup path unchanged and
experiments off the set. See the
[project rules](AGENTS.md).

Lumo TV is an independent project. Original code, documentation and
artwork use [GPL-2.0-or-later](LICENSE). See [attribution](NOTICE.md).
