# Lumo TV roadmap

**December 20, 2026 · M60-D1 · SmartCast 11.0.120.1-1**

Build original applications alongside the working TV software. Keep the
bootloader, Linux 3.10 kernel, drivers, panel control and base system
libraries in place. Existing root access depends on a working OS.
There is no verified way to recover the physical set if startup fails.

## First application — inputs and launches

The [Rust manager](../manager/README.md) tracks HDMI-1 through HDMI-5,
checks app readiness and remembers the last selected HDMI input for an
explicit return. The [first comparison](changes/manager.md) separates
the CPU tests, stock guest and hardware evidence. There is no change to
the installed TV, no startup dependency and no vendor service to stop.

| Stage | What changes | Evidence required to advance |
| --- | --- | --- |
| Observe | Lumo reads saved status in a separate process. | Match single selections, discard stale app IDs and report unknown on ambiguous data. |
| Simulate | A local adapter acts on one request at a time. | Confirm actual selection, distinguish a missing signal, handle an unavailable app, give the stock remote priority and verify exit. |
| Compare on the guest | Exercise the unchanged stock controls alongside Lumo. | Compare each visible result to a separate observation. Check Settings, storage, watchdog and normal controls after Lumo stops. |
| Observe on the physical TV | One owner-approved [temporary observer](changes/manager.md#physical-observer-trial) processed two HDMI-5 selections. | Passed and removed. Eight stock service identities were unchanged. No control, startup change or permanent installation. |
| Transfer one function | Give the approved function to Lumo only after repeated verified use. | Preserve normal controls, prove fallback with Lumo absent and check every other consumer of the stock service. Get the owner's decision before the next function. |

No stock application is scheduled for removal. Separate **choosing an
input** from driving a display, and **requesting an app** from installing,
starting or supervising it. Keep the stock renderer, browser, receiver,
audio, storage and paired remote available throughout. A process that
uses little CPU may still provide an essential function.

### What the first application leaves in place

| Lumo can verify in the lab | The existing software still owns | What could be lost if removed early |
| --- | --- | --- |
| Selected port and separate signal state | [Native controls](apps/sysapp.md) and [platform services](apps/plf-app.md) | Source selection, picture and audio settings |
| An explicit launch request and its observed outcome | [App lifecycle and key routing](apps/amapp.md) | Handset keys, focus and recovery when an app exits |
| A failed User Manual launch and an explicit return | [App browsers](apps/browser-stacks.md) and [Cast control](apps/cast-control.md) | Help pages and receiver playback |
| Independent input changes | [The paired remote path](remote.md) | Phone control while Lumo is stopped |

**Read-only input status is available on the PC.** One HDMI-5
reading path has been checked against direct input and full status.
The next comparison needs a visible active port, an empty port and
a selection from the original remote. Verify the return with Lumo
closed. Agree on that step with the owner before changing the picture.
No stock service can be removed on the strength of a status read.

Later candidates include a source picker, a local app catalog and
individual Settings pages. The [service inventory](apps/index.md)
helps identify shared dependencies. The next component is an owner
decision after the manager comparison.

## Baseline to preserve

Review the [per-change records](changes/README.md) before comparing a
new candidate. Test each change against its own control. Keep the live
baseline unchanged throughout these emulator trials.

The [prepared comparisons](changes/next.md) keep the one-step Settings
resource and waiting storage launcher together as the reference.
The [active HDMI-5 reading](changes/observations.md#measured-on-the-tv)
showed 0.127% background CPU over 15.87 seconds. Exit and Back both
restored the picture with the same UI tick count. The storage pair
was stable with no recurring sleep child. No third installation is
scheduled.

## 1. Make Settings feel faster

**Shorter transition verified on one M60-D1.** After a normal restart,
the [HDMI-5 camera check](changes/settings.md#camera-check-after-restart)
showed the panel appearing at full width on three openings. The prior
five-position slide was gone. Exit and Back both restored video.
A [separate timed opening](changes/observations.md#opening-delay)
first showed all five sampled strips past halfway 573–630 ms
after the PC started Menu. A single opening includes controller
overhead and cannot quantify how much faster the TV became.
Keep the installed resource in the baseline.

The [PC remote comparison](remote.md#faster-pc-commands) reduced
median Menu completion from 164.7 to 26.5 ms by keeping the client
connected. In one [matched camera pair](changes/observations.md#fresh-and-connected-menu)
the first sample past halfway arrived at 120–168 ms connected and
404–457 ms fresh. Keep the client open for consecutive keys. Both
openings used the same installed Settings file.

In paired emulator observations on HDMI-1, the median repeat opening
fell by 775 ms. On HDMI-5 the menu also opened sooner. On the
[second visit](hdmi.md#revisiting-hdmi-5) to the empty port, both
panels returned to visible video and the repeat median fell by 800 ms.
Three single-visit pairs showed a black overlay on both panels.

- Compare the same input, signal, service versions and clock settings.
  Record whether the source returns after both Exit and Back.
- On active HDMI-1, [rapid Menu and Down](hdmi.md#reaching-audio-quickly)
  reached Audio 648 ms sooner on first use and 17.4% sooner on repeats.
  With no signal the repeat gain was 12.5%, but the first trip took
  74 ms longer. Keep both results visible.
- Both panels passed [all seven rows](changes/settings.md#all-seven-rows)
  and returned to No Signal twice with the original services. Keep
  other animations unchanged. The current-service pair
  [restored focus and video](remote.md#back-from-the-input-list)
  across two Back presses. [Selecting HDMI-5 first](hdmi.md#selecting-hdmi-5-before-attaching-the-source)
  did not clear the black overlay. Keep that display issue separate.

The [offline review](build.md) reproduces the timing comparison. The
[HDMI guide](hdmi.md) defines what remains unresolved. A faster median
alone cannot establish an improvement on the physical TV.

## 2. Reduce unnecessary background work

**Storage launcher installed as change 2.** The [emulator pair](changes/storage.md#with-one-step-settings-installed)
kept the accepted Settings file and matched on all 13 inputs. Waiting
removed ten polling processes in the guest observation. The physical
CPU saving from those children is bounded by about 0.10 percentage
point in the saved sample. The [first control](changes/storage.md#following-the-first-retry)
lost its original daemon and launched a replacement. The [client
pair](changes/storage.md#storage-sessions-and-standby) saved and
reopened the test data before requested standby. A [separate loss](changes/storage.md#a-second-early-exit)
returned status 139. Its cause remains open. The owner approved
the [launcher change on one TV](changes/storage.md#physical-installation).
Preserve the existing daemon and its 100 ms cleanup fix.
See the [service notes](apps.md#storage-supervision).

**SmartCast supervision.** The [startup change](changes/startup.md)
removed one exit record in the guest. Both versions returned to one
manager and two servers after a controlled restart. A local client
could read the guest power state before and after. The original
records used no CPU or resident pages. Keep the original startup
script. The proposed version changes who supervises the server
without a measured performance benefit.

**Background CPU.** Keep the [shared timer](changes/timer.md) unchanged.
Two direct idle checks each measured 0.127% background CPU with
active HDMI-5. A matched row comparison showed two UI ticks after
each dismissal. Neither result justifies changing a period. Two
app-only experiments reduce how often one job can respond. Several
shared alternatives increase voluntary switches or reduce callback
counts in [fast timer tests](changes/timer.md#separate-arm-client-check).
The guarded alternative kept the tested counts but changes a shared
system library. No hardware benefit is established.

## 3. Keep local control and privacy intact

Review the work each resident service performs during idle viewing,
remote use, input changes, casting and playback. Preserve the existing
privacy and update choices. Check dependencies before proposing changes
to an optional component. Zero CPU in one idle sample cannot establish
that a service is dispensable.

The [saved costs](changes/services.md#saved-hdmi-5-cost-on-the-physical-tv)
for two diagnostics, the provisioning launcher and its child,
the Amazon helper and its launcher, and the serial bridge totalled
0.019% of the four cores. Preserve those functions. Compare their
identities without stopping them on the TV.

Keep the stock receiver and compare [Cast and playback](playback.md)
and [remote behavior](remote.md) independently. Continue to support the
owner's existing controls. Keep Android client work in Lumo Remote.

## How a change advances

1. Identify a viewer-visible problem or a measurable cost in redacted
   records. Label the input, build and conditions.
2. Compare one candidate against its control on a disposable stock OS.
   Use a short focused check. Stop when the result answers the question
   or a prerequisite is missing.
3. Record regressions, confounders and unknowns alongside any improvement.
   Check that discarding the experiment restores the known state.
4. Keep hardware conclusions separate. Work that could prevent normal
   startup stays off the physical TV. A lab pass alone does not authorize
   rollout. After a separately approved installation, verify the live
   file and ask the owner to confirm the result before the next change.

The [handoff](handoff.md) lists the current decisions. The [system
boundaries](board.md) explain why changes to the boot path, a replacement
kernel and a blanket swap of runtime libraries are out of scope.
