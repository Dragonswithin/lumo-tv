# Lumo TV roadmap

**December 21, 2026 · M60-D1 · SmartCast 11.0.120.1-1**

Replace applications in a disconnected emulator, one role at a time.
Keep the bootloader, Linux 3.10 kernel, drivers, panel control and base
libraries fixed. The guest can run the original or a replacement at
the same path. A comparison starts from a known reference and ends by
restoring it. There is no requirement to ship two copies.

The [installation target](install.md) is a running M60-D1 with existing
root access and stock firmware. USB and SSH deliver the same package.
Lumo provides app rollback planning, no rooting assistance and no
device recovery. It must [keep the owner's root access](install.md#keeping-root-access),
add a key-only SSH fallback and accept a change only from a fresh root
login. The physical TV remains on its working software.

## First application — inputs and launches

[Lumo Home](../home/README.md) presents five HDMI inputs, Signal info
and Remote guide. Its [Rust manager](../manager/README.md) separates
a request, an acknowledgment and a fresh selection. An independent
input change takes priority. [Original observations](changes/manager.md)
and the [Home comparison](changes/home.md) document different stages.
The [direct switching check](changes/home.md#direct-hdmi-switching)
confirmed both directions between HDMI-1 and HDMI-5 in an offline
guest. The platform title and fresh readback agreed. HDMI-1 video
returned after the round trip and after leaving Settings. A separate
[Settings check](changes/home.md#settings-through-the-phone-api)
confirmed that Menu, navigation, Exit and Back reached the original
panel after Home closed. The [Signal info page](changes/home.md#signal-info-on-the-stock-guest-display)
showed 1080p120 SDR from the virtual chart and cleared the timing on
the empty input. In [interrupted switches](changes/home.md#interrupted-switches-on-the-stock-guest)
Home followed both independent input changes and ignored late replies.
The [Apps layout](changes/home.md#apps-selected-over-hdmi-1) in the
guest changed while the physical input still reported HDMI-1. Keep
source selection and visible app identity separate. The replacement
manager [switched from Remote guide to Signal info](changes/home.md#switching-between-local-apps)
with a single source selection. An [independent HDMI selection](changes/home.md#leaving-an-app-from-another-control)
cleared the active app before the presenter received the new input.
The same switch during launch kept the app empty even when the old
presentation receipt arrived. Check unsolicited changes and external
app readiness separately.

The [guest volume comparison](changes/home.md#volume-in-the-stock-guest)
blocks a manager rollout. Restore the original volume and mute
sequence before combining the service with an installer. The
[audio meter](changes/home.md#reading-the-audio-meter) passed separate
readback checks with a synthetic phone and in the stock guest.

| Stage | Reason | Evidence to keep |
| --- | --- | --- |
| Observe | A stale app ID can survive a change to HDMI. | Match unique selections and discard ambiguous results. The earlier temporary physical observer passed and was removed. |
| Exercise Home | Every primary screen must work with Lumo Remote alone. | Reach and exit every tile with the existing handset keys. Never activate an unpresented selection. |
| Replace a whole program in the guest | The control API and UI cross several processes. | Verify the original program is absent during the trial. Confirm the new API, health responses, input readback, Settings, storage, display and disk restoration independently. |
| Preserve the full phone contract | A working Home key is a small part of the handset. | Pass the [client checks](remote.md#lumo-home-control-contract) and implement every affected operation with paired identity, observable results and failure handling. |
| Validate app rollback | A broken app cannot undo its own changes. | The [independent supervisor](install.md#usb-delivery-in-the-running-guest) restored the original manager and a synthetic preference after a request or a timeout. The [public receiver](changes/home.md#rollback-in-the-running-guest) decided an undo in the guest. A [fresh SSH login](changes/home.md#rollback-in-the-running-guest) then requested an undo, a blocked login ended in expiry, and the original manager's saved data matched both times. The guest also accepted [approval only from a new login](../home/package/README.md#approval-from-a-new-login). The key-only [backup login](../home/fallback/README.md) worked in the guest while the owner's own login was blocked, and [one added line](../home/fallback/README.md#start-with-the-tv) started it at boot without changing the rest of startup. Next, write and remove that line from inside the running guest, as an installer would. |

### Primary controls and accessories

- **Lumo Remote owns the primary UI.** Use Home, arrows, OK, Back and
  Exit. Keep existing API methods, paths, codes and response meanings.
  Do not require pointing, typing, a gamepad or a stock handset.
- **First pairing** happens before Home. Keep Wi-Fi and Bluetooth on the
  first setup screen. The rear Volume buttons move and Input selects.
  The virtual phone connects to the service advertised by Lumo TV.
- **App input** can include a Bluetooth keyboard, mouse and gamepad.
  The isolated [accessory test](../home/README.md#bluetooth-labs) models
  all three. Stop input on focus loss or disconnect. Check the actual
  Xbox controller's reported capabilities before supporting it.
- **Phone integration** belongs in the Android project when the TV service
  is ready. Keep the existing network remote usable independently.

### Remaining dependencies

The [service inventory](apps/index.md) maps the programs that still own
functions outside Home. Check one dependency at a time.

| Function | Current owner | Evidence needed for replacement |
| --- | --- | --- |
| Source, picture, audio and power | [Native controls](apps/sysapp.md) and [platform services](apps/plf-app.md) | Confirm the resulting source or value, playback and return after errors. |
| Focus, keys and launch supervision | [App lifecycle](apps/amapp.md) | Report a launch only when the intended UI is visible. Return on exit, offline errors and process loss. |
| Content and receiver playback | [Browsers](apps/browser-stacks.md) and [Cast](apps/cast-control.md) | Exercise supported media, idle transitions and recovery. |
| Discovery, pairing and existing remotes | [API manager](apps/manage.md) | [Owner changes](bluetooth.md#service-restarts) survived service restarts and [complete virtual TV restarts](bluetooth.md#complete-tv-restarts) on both links, including stored bonds and one unrecorded save. Verify the real client contract, protected key storage and Wi-Fi and Bluetooth transitions. |

### Updating Lumo TV from GitHub

**Planned. Nothing is built.** An owner who has installed Lumo TV should
be able to move to a newer version published in the
[project's GitHub releases](https://github.com/Dragonswithin/lumo-tv/releases).
An update is another app change. It uses the same package, trial,
[approval from a new login](install.md#keeping-root-access) and
[rollback](install.md#rollback-plan) as the first installation.

1. **Publish a release.** Attach the signed package, its version and
   its notes to a GitHub release. Lumo trusts the release signature.
   A download from GitHub is not proof that a package is genuine.
2. **Update through the owner's computer first.** The owner downloads
   the release and sends it over SSH or USB. This needs no new network
   code on the TV.
3. **Then let the TV fetch it.** The owner starts the check. It downloads
   to a staging area, verifies the signature and stops on any mismatch.
   Confirm secure connections, a wrong clock, a lost connection and a
   full disk in the guest before relying on it.
4. **Keep the way back.** Save the running Lumo version before the trial.
   Undo returns to it, and the original app remains available. Refuse an
   older or repeated package unless the owner asks for that version.

Lumo does not check for or install updates on its own unless the owner
turns that on. It leaves stock firmware updates and their settings alone.
This work depends on a permanent release key, the installer and keeping
Lumo across a restart.

### AI control for every Lumo app

**Planned for Lumo TV. A first server for the command line is in
development and not released.** An AI assistant should be able to use each
Lumo app through a built-in [MCP](https://modelcontextprotocol.io) server.
The model is the ArtCraft desktop apps, such as
[PhotoCraft](https://github.com/storytold/photocraft). Every action there is
a named command, and the app, its command line and its MCP server all run
the same commands.

1. **Name every action once.** Give each command an ID, a description and
   typed parameters. The screen, scripts and the MCP server use that one
   list, so an assistant can do what a person can and nothing hidden.
2. **Add the server to the command line.** `lumo-cli mcp` runs on the
   owner's computer over standard input and output. Offer direct tools for
   status, inputs, apps and volume, and a way to list and run the other
   commands.
3. **Reach the TV as a paired remote.** Use the existing paired API. Lumo
   TV opens no new port for this. Report what the TV confirmed, not only
   what was sent.
4. **Work without a TV too.** Let the same server use the development
   emulator, so an assistant can try something and see the screen safely.

The owner turns this on. Begin with reading. Show what a change will do
before making it, and check the result afterwards. Installing, approving,
undoing, pairing, resetting and changing root access stay with the owner.
Text shown on the TV is content, never an instruction to the assistant.

Start with [Lumo CLI](https://github.com/Dragonswithin/lumo-cli), which already
answers one command per line in JSON. Then cover Lumo TV's own pages and
the Android client.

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
