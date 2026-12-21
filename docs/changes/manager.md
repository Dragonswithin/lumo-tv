# First Lumo application — input and app manager

**Scope** · M60-D1, SmartCast 11.0.120.1-1. The [current viewer](../../manager/README.md#pc-status-view)
runs on Linux. A separate ARM observer was tested in TV RAM and
removed. The [existing baseline](observations.md#installed-files) keeps the
shorter Settings transition, waiting storage launcher, earlier service
fixes, remote, Cast and privacy choices.

The [Lumo Home comparison](home.md) is a separate replacement experiment.
The observer below established an input baseline. No future deployment
depends on having two copies of the same application installed.

## Physical observer trial

**Result on December 20, 2026** · The original ARM observer ran beside
the stock applications, processed two current HDMI-5 observations and
exited normally. The test verified its removal. Only the PC viewer
remains installed. This was a separately approved one-time trial.

| Check | Reason | Observed on one M60-D1 |
| --- | --- | --- |
| Cross-check the input | The TV can keep an old app ID on HDMI. | Direct input, short status and full status agreed on HDMI-5. The TV reported 1080p, 120 Hz and SDR before and after the trial. |
| Start only the approved observer | Determine whether stock Linux can run this executable. | The 421,672-byte ARM file matched the guest-tested build byte for byte in temporary memory. Both records returned the correct selection with no pending action. |
| Leave the process idle | Check whether it wakes without data. | The same sleeping process accumulated zero CPU ticks and zero voluntary context switches over 2.58 seconds. |
| Close the stream | Confirm stock services continue independently. | No observer process or test directory remained. All eight tracked service processes kept their identities and the system partition remained read-only. |

The paired PC client supplied **only the selected input** to the TV
process. The Rust observer did not read hardware or operate a remote.
Signal details came from the stock API. This test did not verify the
picture with a camera, change inputs, launch an app, test power
consumption or establish a reliable on-device source of status.

Before the live trial, an isolated ARM check verified cleanup after
disconnect, short copy, canceled start, timeout and normal exit.
The first physical preparation stopped before copying any executable
because the shell rejected a signal name. Cleanup was verified. The
successful trial used the equivalent signal numbers. The observer
had a 15-second limit. No service, startup script, boot setting or
persistent TV file was added or replaced.

To repeat the **PC** comparison on a paired TV, use `make manager-status`.
It reads the input before and after a status query in one connection.
The GUI does the same on open and Refresh. It displays an unavailable
state if the input reads disagree. Neither command deploys code to the TV.

## Change, reason and result

| Change | Why | Result in the offline lab |
| --- | --- | --- |
| Track all five HDMI ports by number | One stock voice route skipped HDMI-5. A port can be selected with no signal. | All 25 ordered pairs passed with present, absent and unknown signal. Selecting the same port emits no new request. |
| Require readback after acceptance | A simulated native refusal and success produced the same outward accessory response. | An acknowledgment with the old input still selected cannot confirm the change. Timeout requires an independent new observation. |
| Check foreground app and readiness together | A stock query can still name an old app on HDMI. A receiver launch can fail after the outer call returns the same value as success. | Lumo drops stale HDMI app data and waits for the specific requested app. A visible offline notice is a failure. |
| Let the existing remote interrupt | A late callback could otherwise take the viewer back to a previous request. | A new independent selection cancels pending work, and a late reply cannot reclaim the input. No automatic replay or switch back. |
| Block between events | A separate stock event loop requested a 10 ms sleep on each of 100 empty checks. | The new process waits for input without a recurring timer. A pending request alone sets a deadline. |
| Keep selection history in memory | A burst of preference changes can schedule one save per update. | No preference writer, persisted source, registration or cleanup step. A restart begins with an unknown source. |

The stock behaviors above came from selected methods in an isolated
ARM test with synthetic collaborators. No hardware rejection, missed
key, data loss or CPU saving is inferred. The [stock survey](../apps/index.md)
describes the original responsibilities. The public program contains
original code and synthetic examples.

## Repeat the public checks

Follow the [build guide](../../manager/README.md) from a Linux PC.

```sh
make manager-demo
make manager-replay < manager/examples/status.jsonl
make test-manager
make check-manager-arm
```

| Check | What it establishes |
| --- | --- |
| Demo | Simulated HDMI selection, delayed app readiness and explicit return. Replays of guest input changes, the stock remote taking priority and the hidden manual page. |
| Replay | HDMI-1, HDMI-5, apps, unknown, HDMI-2. The stale app disappears on HDMI. The example never sends a key. |
| Rust tests | 15 tests including 150 port, ordering and signal combinations. A delayed result cannot complete a second request for the same port, whether the second acknowledgment has arrived or is still pending. |
| Executable checks | Default observation only, both saved formats, malformed and oversized lines, a timeout during a partial line, EOF with a request pending, a fresh start with no retained return history and 1,000 observations followed by silence. |
| ARM check | Static 32-bit ARM EABI5 executable under QEMU user mode, Cortex-A9. The process runs the same scenarios as on the PC. |

The release build with Rust 1.99.1 and the locked dependencies measured
421,672 bytes. The native Linux idle sample after 1,000 events showed
zero CPU ticks and zero voluntary context switches in one second.
This is a short scheduling observation on the PC. It cannot quantify
battery use, standby draw or real TV performance.

A clean Linux build also passed after fetching the locked dependencies
into an empty Cargo cache. The demo then ran offline without the local
source archive or any private files.

A separate, network-isolated compatibility check used [Lumo CLI's
status fixture](https://github.com/Dragonswithin/lumo-cli/blob/b67be1d1164a00a281c2912d20b391fc61f9683b/tests/test_status.py)
and six outputs generated from synthetic state. It covered default and full
output, a connected session, an app still listed on HDMI, an apps source
and conflicting selections. The observer kept the unique input,
reported no unverified app readiness and cleared ambiguous state.

## Stock guest comparison

The following comparisons used a disposable,
disconnected stock guest with the two accepted changes. The ARM
manager ran under QEMU user mode outside the board emulator. A fixed
test driver converted its simulation intents into **virtual** IR keys.
The driver checked transmission and stock handling, then used an
independent screen observation. The public program has no IR or
screen capture code. Each comparison started from its own copy of
the same working guest with the clock divisor set to four.

**All five switches passed.** Starting on empty HDMI-1, the screen
confirmed 5 → 2 → 3 → 4 → 1 in order. No device was plugged into
these virtual inputs. Waiting for each full No Signal title took
40.2–41.9 seconds of emulator wall time at clock divisor four. These
times include the guest's delay before showing that title.

After the manager exited, the existing controls opened Settings on
Picture, moved to Audio and closed the menu with Exit. The HDMI-1
title returned. The display queue drained, the storage service stayed
stable, the watchdog continued and the working image verified on
restoration. Discarding a guest does not prove hardware recovery.

### Reading the first matching title

The early input banner can confirm a port before the firmware decides
whether a source is connected. It is easy to miss. A banner-only check
timed out on HDMI-2. A second approach accepts either a stable banner
for the exact requested port or its full No Signal title. Each
request still has a 60-second emulator wall deadline and no retries.

| Empty HDMI tour | Evidence on 5 → 2 → 3 → 4 → 1 | First request to final port confirmation |
| --- | --- | ---: |
| Full titles | Five No Signal titles | 205.414 s |
| First matching title | Banner, No Signal, banner, No Signal, banner | 104.365 s |

The second route left signal unknown on 5, 3 and 1. All five
selections were correct. The difference measures when an observer
can report the port in two emulator boots. It does not measure a
change in TV switching speed.

One earlier run of the second route failed the Settings frame check
despite correct port and row names. It is excluded. In the accepted
run, after Lumo exited, the test waited for the original full HDMI-1
image before pressing Menu. Picture, Audio and the return to HDMI-1
then matched the reference frames. That extra wait is outside the
port confirmation interval.

The [replay data](../../manager/examples/hdmi.csv) gives the request
and readback times in wall milliseconds from the start of each boot.
`make manager-demo` replays the recorded ports immediately. It
checks the same decisions without a guest, private files or waiting
through each title.

### When the viewer uses the existing remote

The guest displayed HDMI-5 after a single Lumo request. The test
withheld that observation from Lumo, then used the existing virtual
remote to select HDMI-1. Its full title arrived before the HDMI-5
result was delivered. Lumo canceled the outstanding request and
ignored the delayed reply, even with a newer delivery sequence.
The complete state stayed unchanged and no new key was requested.
After Lumo exited, stock Settings opened on Picture, moved to Audio
and closed back to HDMI-1. The key order, services, watchdog, graphics
and disk restoration checks passed. The delay was deliberate. This
does not estimate how often the order changes on hardware.

### Returning to a live test pattern

In a separate boot the guest showed a synthetic **1080p120 chart on
HDMI-1**. Lumo selected empty HDMI-5 and waited for the full No Signal
title. Selecting HDMI-1 again brought the chart back. After Lumo
stopped, the stock Menu, Down and Exit sequence showed Picture, Audio
and the chart again. The comparison required both receiver activity
and the visible chart with the panel on. A black screen would fail
even with the right port and timing. This covers one simulated source
on HDMI-1. It says nothing about protected video or audio.

Both active-video boots passed. The public replay uses the second,
which has a complete timestamp record. The empty HDMI-5 title took
51.263 emulator wall seconds from its request. On the way back,
the HDMI-1 chart took 36.650 seconds. After the manager exited, the
guest showed Picture, Audio and the chart again. These intervals
include guest display delays and the time needed for stable images.

### Unavailable app and return

One request opened User Manual in the offline guest. The browser
reported ready, then opened its offline window in the background.
An independent Settings check showed the apps input. Lumo reported
`unavailable` with `ready: false`. It issued no second launch.
After closing that diagnostic menu, an explicit Return went to HDMI-1.
The port banner confirmed the selection. Signal remained unknown.
The browser, storage, graphics, watchdog and restoration checks passed.

Three earlier attempts did not establish a successful return. The
first required a visible page even in the hidden case. The second
timed out waiting for a result. The third tried to return with the
diagnostic menu open and received no verified port title before the
deadline. The final comparison separately verified that the menu
had closed. A timeout never triggers another request.

The [manual replay](../../manager/lab.py) uses only the resulting
observations. It verifies the negative outcome and explicit Return.
A successful foreground launch has only been simulated.

### Input status

**Unresolved in-guest input feed.** An earlier attempt to read the input list
inside the disconnected guest returned an HTTP error. No selection
was verified and the run stopped before the first key. The successful
screen comparison does not validate that API as a live observer.

### Observer inside the stock OS

In a separate trial, the same ARM executable ran **inside** the
emulated TV's Linux system. A temporary test fixture supplied five
synthetic status records over a pipe. All five matched, including a
stale app on HDMI-5 and an ambiguous input list. The stock screen
remained on HDMI-1. This demonstrates that the observer and original
programs can run together in that guest.

The observer slept at both ends of a **5.06 guest-second** sample
with zero additional CPU ticks and zero voluntary context switches.
After normal exit, Menu, Down and Exit returned the guest to HDMI-1.
The storage process stayed stable, the watchdog continued and the
disposable installation verified on restoration. No stock service
was replaced. The guest data source was synthetic throughout.

## Limits and undo

- Close the window or stop the PC process. To uninstall the optional
  PC viewer, run `make remove-manager-view` from the same checkout.
  The physical observer already exited and its files were removed.
- Port selection, signal, rendered video, app identity and readiness
  need separate evidence. A guest title says nothing about active
  video, audio, HDCP, playback or physical responsiveness.
- Before considering control, compare the read-only view against a
  visible input change from the stock remote and verify a return.
  An app needs a separate foreground readiness signal. Review the
  result with the owner before any new physical trial.
- Keep the existing apps until each dependent function and fallback
  has been demonstrated. The [User Manual dependency](../apps/browser-stacks.md)
  makes the browser a particularly poor candidate for early removal.

[Roadmap](../roadmap.md) · [Existing TV measurements](observations.md) ·
[Program and protocol](../../manager/README.md)
