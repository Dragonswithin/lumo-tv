# Lumo TV roadmap

**December 20, 2026 · M60-D1 · SmartCast 11.0.120.1-1**

Keep the installed system. The bootloader, Linux 3.10 kernel, drivers,
panel control and base system libraries are fixed dependencies. Work on
one application, menu resource or background task at a time. Existing
owner-authorized root access is useful for understanding this specific
installation. It provides no independent recovery path.

Review the [per-change records](changes/README.md) before comparing a
new candidate. Test each change against its own control. Keep the live
baseline unchanged throughout these emulator trials.

## 1. Make Settings feel faster

**Shorter transition verified on one M60-D1.** After a normal restart,
the [HDMI-5 camera check](changes/settings.md#camera-check-after-restart)
showed the panel appearing at full width on three openings. The prior
five-position slide was gone. Exit and Back both restored video.
The physical delay from pressing Menu remains open. Keep the
installed resource in the baseline for subsequent comparisons.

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
removed one exit record in the guest. Keep it on hold while failed
start, unexpected exit and shutdown behavior remain unverified.

**Background CPU.** Keep the [shared timer](changes/timer.md) unchanged.
The UI and background threads have different symptoms. Account for the
order of input changes before comparing idle CPU. A rise in UI work
after Exit is a separate question.

## 3. Keep local control and privacy intact

Review the work each resident service performs during idle viewing,
remote use, input changes, casting and playback. Preserve the existing
privacy and update choices. Check dependencies before proposing changes
to an optional component. Zero CPU in one idle sample cannot establish
that a service is dispensable.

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
