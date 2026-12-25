# Lumo TV handoff

**December 24, 2026** · Build Lumo TV [from the ground up](board.md#from-the-ground-up)
in the emulator. Read the [project rules](../AGENTS.md) and [what may change and
when](board.md) first. Leave the working TV, existing USB storage and
bootloader alone.

## Start here

[The base](../base/README.md) comes first. It runs a TV without any of the original
programs, and `make test-base` checks it on a PC. The [order of the
work](roadmap.md#finish-line) names what is missing.

**Everything below describes the work beside the stock programs** up to December 23,
2026. It stays as a record, and nothing new is built that way.

[Lumo TV installation](install.md) targets an already rooted M60-D1
running its stock firmware. USB and existing SSH access are two ways
to deliver one app package. The project provides neither rooting help
nor device recovery. Plan app rollback independently of Home.

Run `make test-home` and `make check-home-rollback` to exercise
[Lumo Home](../home/README.md) and app rollback offscreen.
Home takes all navigation from Lumo Remote. Retain the [existing client
contract](remote.md), keep accessories inside their apps and use rear
buttons only for initial setup. The [replacement record](changes/home.md)
lists which parts of the manager run in the disconnected guest and what
remains before a real deployment. Test the original and the replacement
separately. Co-installation is optional.

In the guest, the [Apps layout over HDMI-1](changes/home.md#apps-selected-over-hdmi-1)
can leave the previous physical input visible in one API reading.
Keep ordinary input validation strict. Verify the requested layout,
the displayed local page and the return to HDMI independently.
[Remote guide](changes/home.md#remote-guide-in-the-stock-guest) passed
both Back and Exit. [Switching to Signal info](changes/home.md#switching-between-local-apps)
required a new display receipt and no second source command. The guest
reported no app before each presentation or after dismissal and
returned to HDMI-1 without an input key. In a separate [independent
input test](changes/home.md#leaving-an-app-from-another-control),
selecting HDMI-1 cleared the guide from the app readback while
Home still held its previous frame. A late presentation receipt
after the switch also left the app reading empty.

The [lost-phone rehearsal](bluetooth.md#replacing-a-lost-phone)
removed the application grant while the virtual link stayed up.
Fresh pairing succeeded. [Restarting the service](bluetooth.md#service-restarts)
kept the new phone paired, the old phone blocked and prior input
commands invalid. Two [complete TV restarts](bluetooth.md#complete-tv-restarts)
kept the same result from stored key, generation and bonds alone.
The phone and accessories resumed without pairing. A save the
supervisor never recorded was recovered, and a replayed record was
refused.
The owner action exists only in the lab. No new phone commands or
physical controls were added.

Leave the original API manager on the physical TV. In the guest the
replacement passes the [volume comparison](changes/home.md#volume-in-the-stock-guest)
since December 22. All thirteen controls match the original manager.
Settings, keys, power and apps [answer a phone](phone-api.md) like the
original in the same guest. [One manager](../home/service/README.md) now joins
them with Home, inputs, pairing and the optional parts. Some of what
[streaming apps and the TV itself ask](roadmap.md#what-the-tv-asks-of-the-manager)
is still open.

The [PC status viewer](../manager/README.md#pc-status-view) is
installed for the owner. Open **Lumo TV Status** in Applications or
run `lumo-tv-status --text`. Refresh is manual. A separately approved
[observer trial in TV RAM](changes/manager.md#physical-observer-trial)
passed on HDMI-5. The process and temporary directory were removed.
The TV keeps all its services, launchers and existing startup behavior.

Keep this observer separate from Home. A read-only selection cannot
establish that a replacement can control the TV or recover it. No
physical input change or replacement test is pending.

## Existing physical baseline

**Keep changes 1 and 2 installed.**
The [physical follow-up](changes/observations.md#measured-on-the-tv)
is complete. On active HDMI-5, the background thread used 0.127% of
all four cores in two samples about 28 minutes apart. Exit and Back each restored the
picture and each was followed by two UI ticks. The manager and two
servers were stable. Six more storage readings found one unchanged
pair and no sleep child. [Remaining experiments](changes/next.md)
are on hold. All five [file checks](changes/observations.md#installed-files)
matched, with the system read-only. No third installation is proposed.

The [PC controller update](remote.md#faster-pc-commands) is active.
The new `status` checks all six output fields in 305 ms at the median
from a fresh process. Use `status --full` for the original information
page or `input` for just the source. In a connected client, Menu
completed in 26.5 ms and Exit in 29.2 ms. The PC web remote was
restarted and checked. The TV was left on HDMI-5 with no value changes.
Those command measurements ended at the PC.

The [camera comparison](changes/observations.md#fresh-and-connected-menu)
is complete. The phone first saw Settings past halfway at 120–168 ms
connected and 404–457 ms fresh. Both Exit presses restored the card.
One earlier pair failed its final return check and stays excluded.
The temporary app was removed. Run `python3 -sB tools/m60_menu_pair.py`
to verify the comparison offline.

The earlier [timed opening](changes/observations.md#opening-delay)
used a static card after movement invalidated a previous capture.
All five strips crossed halfway on frame 34, **573–630 ms** after
the PC started Menu. One Exit restored the card. The temporary app
was removed. The earlier motion failure stays excluded.

The owner stopped the emulator series after 29 measured cases. Use
brief, safe direct observations when they answer the question. No
guest queue is active. The 63 other cases have no accepted result.
Keep the timer, startup and service-interruption experiments off the
physical set. Confirm with the owner before another change.

The Settings resource matched all 608 installed bytes
[after one restart](changes/settings.md#after-a-normal-restart). On
HDMI-5 at 1080p120 the [three new recordings](changes/settings.md#camera-check-after-restart)
showed the panel appearing at full width. The prior five-position
slide was gone. Exit and Back restored video. The static card tests
bounded the delay from the PC request. No further restart
is needed.
The private record holds the measurements, backup, exact digests
and reversal procedure.

The [storage launcher comparison](changes/storage.md#with-one-step-settings-installed)
kept change 1 in both guests. It eliminated ten sleep processes in the
control interval. Both launchers passed the [client and standby checks](changes/storage.md#storage-sessions-and-standby).
On the first original-launcher attempt the daemon disappeared and was
replaced. The earlier 100 ms cleanup fix remains
in the daemon.

For [change 2 on the TV](changes/storage.md#physical-installation),
the owner approved just the launcher and one normal restart.
The file changed before the shell reported a busy system mount.
The restart restored read-only mode. Check the actual bytes before
interpreting any error during reversal. On HDMI-5 at 1080p120,
the physical checks saw four distinct sleep processes before and
none after, with one stable daemon in each 15-second sample.
Use the installed launcher and shorter panel as the new baseline.

The [Exit follow-up](remote.md#exit-on-the-m60-d1) confirmed the
correct code on this model. The PC and Android remotes now use it
and keep screen wake separate. A successful request alone cannot
establish that Settings disappeared.

Start with the [reproduction guide](reproduce.md) and the
[one-at-a-time records](changes/README.md). From this checkout run
`make reproduce`, `make review`, `make review-changes`,
`make review-candidates` and `make test`.
These local reports need no build, guest boot, login,
device access or network connection. The [input guide](build.md)
explains how to review another redacted capture.

## Decisions and open questions

| Area | Current evidence | Next useful check |
| --- | --- | --- |
| Settings on HDMI-1 | The shorter transition reduced the emulator's repeat median by 41.8%. The source returned on both runs. | Rapid Menu and Down reached Audio 17.4% sooner on repeats with video. The empty input had a 74 ms first-use penalty. Recheck first use separately. |
| Focus and volume | Original and shorter panels matched at nine screen stops. Back restored the input row, then video. Mute and volume ended unmuted at 80. | Keep the stock controls. Speaker sound, remote phone operation and Cast remain separate questions. |
| Settings on HDMI-5 | The [second visit](hdmi.md#revisiting-hdmi-5) showed video before Menu and after all four dismissals on both boots. Reopening was 42.4% quicker. | The [original overlay](hdmi.md#why-the-hdmi-5-preview-went-black) turned black before Menu in single-visit checks, even at the same time since startup. Record the input sequence alongside each observation. |
| Idle UI | The earlier extra work after Exit did not recur in the [camera-confirmed pair](changes/observations.md#dismissals-on-the-tv). | Keep native Exit and Back and the original timer. The samples could miss brief bursts. |
| Home input changes | In the [disconnected guest](changes/home.md#interrupted-switches-on-the-stock-guest), a lost reply caused no retry and two independent selections took priority. [Signal info](changes/home.md#disconnect-and-reconnect-on-hdmi-1) cleared and recovered on HDMI-1. | Check automatic refresh separately from the fixture's requested readings. |
| Idle manager in the guest | The read-only Lumo manager and bridge used [625 KiB of PSS](changes/home.md#idle-cost-before-opening-home) over one ten-second window. The original manager used about 45.3 MiB. | Include the bridge, keep the web pair separate and repeat as more API functions are added. |
| Storage | The [first control](changes/storage.md#following-the-first-retry) lost its child within 611 wall ms. A [separate diagnostic](changes/storage.md#a-second-early-exit) returned 139 after a similar loss. | Keep that emulator failure separate from the observed reduction in polling. The cause of the exit and the sustained CPU saving remain unknown. |
| Process cleanup | [Changing startup](changes/startup.md) removed one exit record. Both modes retried failed launches and passed controlled restarts. Both kept the original server after a normal exit request. | Keep the original parent. Crash behavior is unknown and no speed or memory improvement was measured. |
| Resident services | [Seven processes](changes/services.md) shared 0.019% of total CPU in the saved TV sample. | Leave them running. Keep provisioning, controllers and playback working. |
| Background periods | The [named-worker experiment](changes/timer.md#restricting-the-adjustment-to-one-worker) kept ordinary callback counts in an ARM client. Shorter jobs could still lose calls on the same worker. | Neither active HDMI-5 observation reproduced the old load. Keep the original periods and shared timer. |
| App rollback | Twelve Home package restorations passed, including two display timeouts. In the [running guest](install.md#usb-delivery-in-the-running-guest) an owner request, an expired trial and an undo over a [fresh SSH login](changes/home.md#rollback-in-the-running-guest) each restored the original manager after Home exited. Its saved data stayed the same. | Keep the supervisor independent of Home. Repeat the undo for every new program. |
| Root access | The guest refused an approval over an old connection and accepted one from a [new login](../home/package/README.md#approval-from-a-new-login). The key-only [backup login](../home/fallback/README.md) passed 44 lab checks and worked while the owner's own login was blocked. [One command](../home/package/README.md#starting-the-backup-login-with-the-tv) added it to the running guest and removed it again, and the TV started it by itself. No recorded moment of a power cut left a damaged partition. | Meet [keeping root access](install.md#keeping-root-access) in an installer. |
| Start with the TV | In the guest the [starter](../home/starter/README.md#in-the-running-guest) ran Lumo's manager with the TV, also at the start after a power cut. After two power cuts in a row, a program that ended at once and one that hung, the original manager ran by itself. | Let one installer add the program, the starter and the backup login, and keep an approved trial across a restart. The login's command must first accept other files in `/system/lumo`. Programs [the TV needs to stay on](board.md#replace-these-last) need a test of their own. |
| Optional parts | The [Home Assistant part](../home/assistant/README.md) is the first [extra](board.md#the-base-and-the-extras). In the lab, Home Assistant's own library controlled the TV through it. A phone noticed no difference while the part was missing, on, off, failing or removed. Its keys turned the part off and removed it on [a page of Home](changes/home.md#what-changed-and-why). In the running guest that choice survived a restart. | Build every later extra the same way. |
| Phone keys after Home closes | The guest matched [six Settings frames](changes/home.md#settings-through-the-phone-api) through the Lumo service. Infrared navigation still worked. A separate check [grouped all 19 refused reads](changes/home.md#local-requests-while-switching). | Validate focus changes and the effects of refusing pairing and information requests. Preserve authentication. |
| Input changes | Lumo [switched inputs directly](changes/home.md#direct-hdmi-switching) in two boots. The HDMI-1 chart at 1080p120 returned after the round trip and after Settings. | Check independent changes, audio and interrupted commands. The HDMI-5 destination was empty both times. |

## Coordinate work

- **Public project** owns the Rust manager, comparison tools, examples, tests
  and the guides here. Check new results against the input contract and
  update the measured table and examples together.
- **Stock research** owns the original OS harness, native Settings
  experiments, service comparisons and private evidence. Keep patches,
  vendor files, raw traces, identifiers and backups in that checkout.
  Exchange only reviewed measurements, units and caveats.
- **Emulator** owns device behavior, the display viewer and virtual
  remote. A black viewer overlay should first be checked there.
- **Remote** owns the Android client. A remote-control observation does
  not establish an active Cast session or working administrative access.

The work requires no new equipment or external support. Use existing
evidence before scheduling a test. Stop a run if it cannot distinguish
the proposed outcomes. A failed control or incomplete capture belongs
in the limitations, outside the comparison.

[Roadmap](roadmap.md) · [What may change and when](board.md) ·
[Application and service findings](apps.md)
