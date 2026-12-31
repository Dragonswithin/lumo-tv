# Lumo TV roadmap

**December 29, 2026 · Lumo TV on the M60-D1**

The [release issue register](issues.md) tracks the current evidence, repair
status and acceptance tests. Historical comparisons below apply only to the
builds they name. A public release requires Netflix and Disney+ playback
through Cast and each official TV application, plus Jellyfin and everyday
TV operation. No subscription playback has been verified.

Build Lumo TV [from the ground up](board.md#from-the-ground-up) in a disconnected
emulator. The bootloader, Linux 3.10 kernel, base libraries, drivers and the
firmware of the chips stay as they are, and nothing else of the original does.
[What may change and when](board.md) sets the limits.

The reference M60-D1 now runs [Lumo as its only system](alone.md).
The owner confirmed the clean installation. Build new apps against this
base. Keep [the owner's root access](install.md#keeping-root-access)
and the [fixed fallback](handoff.md) for reference TV testing. Initial installation requires
existing root access. Lumo provides no rooting assistance or device recovery.

## Finish line

**The project is finished when nothing of the original runs after the locked start,
and Lumo does everything that a TV has to do.** The order is that of a house: each
row stands on the ones above it.

**Lumo TV runs on the TV alone** (Ken, December 29, 2026). No feature may need a
computer or a helper program on one. Servers are places to read media from, never
a part that Lumo relies on to make a file playable.

| Order | Part | State |
| --- | --- | --- |
| 1 | Stay on, answer the power controller, standby | [The base](../base/README.md) does it in the emulator, and it did so for 25 minutes on the TV. |
| 2 | Lumo's own picture and menu | [Opening Settings](changes/menu-rows.md#the-first-separate-frames-on-the-tv) reached 15/15 single-refresh steps during 4K60 playback. The first two Down presses still had seven doubles in 17 intervals. Across 18 destinations 209/226 were single. All 1,440 movie frames counted. The 60 fps goal remains open. |
| 3 | The remote and the buttons on the TV | Works in the emulator, and on the TV with the small remote that comes with it. |
| 4 | HDMI inputs with picture and sound | Works in the emulator. On the TV, HDMI-1 and HDMI-5 were right in 4K, with sound at the optical socket. HDR10 in 4K came in at HDMI-1 as well. Nobody has listened to [surround sound](../base/README.md#surround-sound) there yet. |
| 5 | Settings, clock and network | On the TV. [Quick Start returned HDMI-5 in 1.829 s](hardware.md#inputs-standby-and-network-on-the-reference-tv). Wi-Fi was associated beside Ethernet. Test independent Wi-Fi service. [Some settings](../base/README.md#what-works-in-the-emulator) are missing. |
| 6 | Phones, [Home Assistant](#home-assistant) and [AI assistants](#ai-control-for-every-lumo-app) | Lumo Remote worked with the [phone interface](phone-api.md) on the TV. [Home Assistant Core](changes/hub.md#core-across-the-m60-firewall) paired with the guest through the firewall. Verify Core on the physical network. |
| 7 | [Root access](#managing-root-access) with a login of Lumo's own | [The login](../base/README.md#two-logins) works in the emulator and on the TV. Its page in the menu is on the TV as well, but has only been tried in the emulator. |
| 8 | Installing the base and restoring a Lumo release | [Lumo as the only system](alone.md) runs on the reference TV. The USB restore mode accepts a Lumo release. The [signed first trial](install.md#evidence-and-remaining-checks) preserved the original system in a guest. Both SSH and a mounted FAT32 drive started the trial. An [update from the menu](alone.md#an-update-from-the-menu) works in the emulator, with a signed package on a USB drive. |
| 9 | The built-in [Chromecast](#managing-cast-and-streaming-apps) | On the TV as an [optional input](alone.md#chromecast), with Google's own receiver and the chip's decoder. Phones and PCs cast films up to 4K at 60 with HDR10, and YouTube up to 1440p at 60. The owner has seen both, see [what is right and what is not](handoff.md). The [licensed sample](changes/cast.md#first-licensed-test-with-an-aac-track) advanced with sound muted. Verify the panel, audio, subscriber services and YouTube at 60 without skips. |
| 10 | [Lumo Hub](#lumo-hub), [Lumo Player](#lumo-player) and other extras | Hub and [Lumo Player](lumo-player.md) are installed. [Jellyfin and Immich](changes/player-install.md#two-signed-in-libraries) use the native client. Open on source selection, with separate server browsing and search. [USB Drive](lumo-player.md#usb-drive) also works offline. A small [desktop](desktop.md) opens from its card in a guest. |

Everything that Lumo adds beyond the base is
[an extra](board.md#the-base-and-the-extras) that can be turned off or removed.
Rows 7 and 8 are prerequisites for installation. Follow the
[current TV testing procedure](board.md#when-a-change-is-allowed)
after the relevant guest checks. Record one change and its result
before moving to the next.

### Earlier: one program at a time

Until December 23, 2026 Lumo replaced single stock programs and lived beside the
others. **Nothing new is built this way.** The results stay useful: they show what
phones expect, how a signed package gets onto a TV and how it is undone. So the table
and the sections about the manager, Cast and the streaming apps are kept as they were.

| Order | Stock part | State |
| --- | --- | --- |
| 1 | SmartCast Home | [Lumo Home](../home/README.md) works in the guest. |
| 2 | [Phone API](apps/manage.md): `manage` and `lighttpd` | [One manager](../home/service/README.md) does it all in the guest: Lumo Home, [every phone request](phone-api.md), pairing, optional parts and the TV's announcement. The original one is not running then. [Apps on the TV](#what-the-tv-asks-of-the-manager) and the first setup still need answers. The web server is still the original. |
| 3 | Independent services: [storage](apps/storaged.md), [discovery](apps/mdns-app.md), [clock](apps/sntpd.md), [app installer](apps/install-manager.md), [first setup](apps/cirrent.md), [messages](apps/viziosdkd.md), logging | Not started. |
| 4 | [Web server](apps/index.md) and network programs | Not started. Build current open-source versions. Network programs wait for the [restore from USB](#restore-from-a-usb-drive). |
| 5 | [Settings](apps/sysapp.md), the [app manager](apps/amapp.md) and the script that starts them | Not started. The TV restarts endlessly without them. They need the [starter](board.md#replace-these-last) and a test of their own. |
| 6 | [Picture, sound and panel service](apps/plf-app.md) and the [controller link](apps/rs232-server.md) | Not started. The driver interfaces must be understood first. |

The locked start stays. The [page for extras](changes/home.md#what-changed-and-why)
works in the guest, and the choice survives a restart.

## Lumo Hub

**Lumo Hub is an input.** Choosing Hub stops HDMI picture and sound.
Home opens Hub when available. Home and Exit within Hub go to the
[first screen](../hub/README.md#the-first-screen). Back stays there
or moves up one page. Closing Player, a Web app or a local app restores
focus to its card, including after a phone launch. To watch another
input, choose it directly. A sender that switched the TV to Cast can
return it to the previous input, including Hub.

Standby and restart keep the selection unless a startup preference overrides
it. If Hub cannot open, show the input chooser. Preserve the owner's Home
destination in Lumo Remote. Phone Control and Home Assistant report
**Lumo Hub** throughout a visit and can identify the foreground app separately.

The [first page](../site/lumo-hub.png) puts Lumo Player first when enabled,
then installed apps, App Store and Inputs. Left and Right scroll through
the cards. Down reaches Settings and Up returns to the same card.
**Settings → Favorites** changes the order on one page. Manage apps, TV
settings, Remote guide and Home Assistant are also in Settings. Keep
navigation available offline and preserve focus on Back. Media titles,
history and Resume belong in [Player](#lumo-player).

Hub pages follow Auto Power Off like an input without a signal. Actual
playback and [apps made to stay on](../hub/README.md#automatic-power-off)
suspend that countdown while active. The sleep timer still applies.

| Work | Evidence and next step |
| --- | --- |
| TV controls and devices | [The updated guest](changes/hub.md#update-rehearsal-on-an-isolated-m60-d1) kept phone pairing and previously restored HDMI at 1080p60, 1080p120 and 4K60. Check that Hub now stays selected until an explicit input choice and that standby restores it. Expose a composite input or a Cast receiver only when the base can select and confirm one. |
| Local App Store | Three original [small apps](../hub/catalog) install, open, turn off and remove in the lab. The [ARM capacity test](changes/hub.md#arm-guest-at-capacity) filled all 12 slots with synthetic packages. A [separate catalog build](../hub/catalog.md) checks the full set before export. [Publisher checks](../hub/catalog.md#prepare-a-catalog-for-the-lab) recognize the three bundled definitions and label other offers unverified. Independent publishers and approval of delivery from a phone or USB remain open. |
| Media | Use [Player](#lumo-player) for playback, accounts and history. Verify pause, seek, resume and offline behavior per source. |
| Compatibility | Measure startup, idle use, memory, input latency, playback and cleanup per app on this board. A phone app, an Android package or a streaming logo is no evidence it works here. Keep [vendor players](#managing-cast-and-streaming-apps) separate from local Hub packages. |
| [Lumo Web Engine](#lumo-web-engine) | The published Litefin and Immich Lite interfaces opened on the TV before removal. [Isolated server tests](changes/web.md#browsing-on-isolated-servers) showed a Jellyfin library and an Immich photo with a server-side proxy. Check each client's server requirements, usability and media support separately. |
| Third-party apps in the store | The TV itself installs, updates, turns off and removes a web app [from a USB drive](../web/README.md#install-an-app-from-a-usb-drive). It shows the publisher, version, size, network access and an experimental mark first. It also gets [apps from the Internet](../web/README.md#get-an-app-from-the-internet), from a signed list with license and source. The list gets only apps that Lumo Player doesn't cover and that run unchanged. In the closed guest so far, not on the TV, and the list is not published yet. This way is ready and waits for an app that Ken wants. Ken declined WeatherStar 4000+, 2048, xkcd, Uptime Kuma and neTV on December 30, 2026, so the list stays empty and hidden. Next: keep a sign-in without a server in the package, and show what has been verified about an app. |
| [Android compatibility](#android-compatibility) | Planned as a separate feasibility study. Start with one published Android TV package and measure what it takes to run on this board. |
| [Native Lumo apps](#native-lumo-apps) | Keep library work in the original Lumo Player using documented server APIs. |

### Lumo Web Engine

The [Web Engine and playback plan](web-engine-plan.md) records the
earlier web app trials. Continue library work in native Player.
Keep GPU composition and hardware video decoding separate.

Keep [WPE WebKit](https://wpewebkit.org/) in one removable runtime shared
by web apps. Start it only when a viewer opens an app. The TV keeps its
menus, volume, input switching and Exit key. Opening the same app again
must start a fresh visit. A missing engine or a failed sandbox must leave
Hub usable. The existing local packages keep their own small format.

To open an [installed web app](../web/README.md), select its card in
**Lumo Hub**. Arrows and OK go to the selected page. The TV keyboard can take
text from the remote. Each package declares whether it needs network
access. Both earlier trial apps needed a network. A visit uses temporary
browser storage. Each app can retain one login for its configured server.
Back at the top level, Exit or another input ends a visit. The
[viewer 3 test](changes/web-graphics.md#silent-checks-on-the-reference-tv)
verified GPU transitions, both configured apps and a fresh Litefin
keyboard on the set. Test account persistence and completed edits on
this installed build separately.

1. Keep remote input responsive. The initial software renderer can
   spend seconds composing a frame. A [direct rendering trial](changes/web.md#real-tv-rendering-and-media-checks)
   reduced the delay inside the viewer on the TV. Measure visible focus and completed
   edits in the apps separately from the local screen check. The
   [release candidate](changes/web.md#release-files-on-the-tv) delivered
   the next frame in a median 56 ms on the Litefin sign-in form.
   Check the complete path through Hub and the panel. Back from a
   movie or photo now returns to its row in the candidate. Keep a
   second Back available for a stalled app and Exit under TV control.
2. [Server presets](changes/web.md#checking-private-server-settings)
   reached Jellyfin and Immich over HTTPS on the TV. Immich required
   a server-side rule for browser requests. The temporary viewer
   [reopened a test library](changes/web.md#faster-sign-in-and-a-complete-return-visit)
   on the set after Quick Connect. A twelve-film row, details and the
   [Immich timeline](changes/web.md#immich-lite-on-the-tv) worked with
   generated media. Both clients cleared an invalid session. The photo
   app kept a valid session through a temporary outage. Check larger
   libraries, server-side sign-out and Jellyfin connection loss.
   Keep each session specific to the app and server.
   Check the sign-out controls under Settings → Manage apps.
3. Keep the 1920 × 1080 menu canvas independent of the video path. A 4K
   software frame costs four times as much memory. Verify a 4K display
   surface and responsive controls on this board before changing the UI.
4. The [Mali presenter](changes/web-graphics.md) animates shelves and
   photos in the M60 emulator. It scales and converts SDR movie frames
   and draws player controls under the TV's own controls. Measure visible
   response, memory and motion under load. Preserve the static page path.
5. The [offline playback trial](changes/playback-prerequisites.md) uses
   software decoding, a generated library and two virtual sound taps.
   The [measured audio clock](changes/web-graphics.md#scheduling-pictures-from-the-sound-worker)
   now drives the guest player through pause, resume and seeks.
   [Repeated plays, a four-minute clip and interruptions](changes/web-graphics.md#playing-again-after-a-natural-end)
   passed on generated content, including leaving the Litefin player
   and resuming from its title page. A separate [video-only host test](changes/web.md#back-after-seeking-in-litefin)
   sought with Right and resumed from Continue Watching after the entire
   browser context was replaced. Check HTTPS playback, buffering
   and real output timing before enabling sound in ordinary apps.
   The chip's decoder [works on the TV](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard)
   and is to play app movies as well, once Cast plays through it. Qualify online playback,
   subtitles, seeking, sustained synchronization and a clean return to
   the app card in Hub. Verify HDR
   and 4K independently.

### Android compatibility

**Planned.** The goal is to install and run existing Android TV APKs
directly from Hub. WebKit can run a publisher's web edition. APKs require
the [Android runtime and framework](https://developer.android.com/guide/platform)
as a separate optional component.

1. Check the package signature, TV entry point, minimum Android version
   and 32-bit ARM support. Start with an open-source client such as
   [Jellyfin for Android TV](https://github.com/jellyfin/jellyfin-androidtv).
   Record the exact build. A matching CPU alone proves little.
2. On the unchanged M60-D1 kernel, verify process isolation, Binder IPC,
   package and activity management, graphics, D-pad input and audio.
   Measure installed bytes, peak memory and startup time with HDMI active.
3. Confirm a useful session, hardware video decoding, subtitles, resume,
   an immediate exit to TV and complete removal. Test
   [Streamyfin](https://github.com/streamyfin/streamyfin) independently.
   Report blockers for each app. Play services, certification and
   protected playback require separate evidence.

List only verified builds in the store. Android support must be removable
without affecting Hub, web apps or normal TV operation.

### Native Lumo apps

**Later, after trying existing apps.** For the services the owner uses,
record the time to open and reach content, sign-in from the remote,
legibility, memory use, playback or photo quality, and how well Back
and Exit work. Compare each result with an everyday task such as
resuming a Jellyfin episode or browsing a photo album in Immich.

The [first library tests](changes/web.md#browsing-on-isolated-servers)
suggest two tasks to compare. For photos, show an album from a default
Immich server and return from a photo to its position in the album.
[Lumo Player](../player/README.md#a-photo-server) now does this in the lab
without a browser. Check it on the TV with the native gallery.
For Jellyfin, open a title and return to the same library row. Compare
playback only after the shared media path can play the test clip.

Where the existing client falls short, try a small, independently
removable native Lumo app using the service's documented API. Reuse
the TV's look, remote controls and media path. Give it its own private
settings, removal and typed controls from its first working version.
Choose the first service from real use after the web app trials.

### Earlier work

The older [Lumo Home](../home/README.md) work below documents a different
experiment on the original system. Its services and browser are unnecessary
on the base.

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
passes since December 22, so the manager can be combined with an
installer. The [audio meter](changes/home.md#reading-the-audio-meter)
passed separate readback checks with a synthetic phone and in the
stock guest.

| Stage | Reason | Evidence to keep |
| --- | --- | --- |
| Observe | A stale app ID can survive a change to HDMI. | Match unique selections and discard ambiguous results. The earlier temporary physical observer passed and was removed. |
| Exercise Home | Every primary screen must work with Lumo Remote alone. | Reach and exit every tile with the existing handset keys. Never activate an unpresented selection. |
| Replace a whole program in the guest | The control API and UI cross several processes. | Verify the original program is absent during the trial. Confirm the new API, health responses, input readback, Settings, storage, display and disk restoration independently. |
| Preserve the full phone contract | A working Home key is a small part of the handset. | [Settings, keys, power, apps and pairing](phone-api.md) work like the original in the guest and pass the [client checks](remote.md#lumo-home-control-contract), all in [one manager](../home/service/README.md). Phones that were paired before Lumo stay paired. Next, a phone on a real network. |
| Validate app rollback | A broken app cannot undo its own changes. | The [independent supervisor](install.md#usb-delivery-in-the-running-guest) restored the original manager and a synthetic preference after a request or a timeout. The [public receiver](changes/home.md#rollback-in-the-running-guest) decided an undo in the guest. A [fresh SSH login](changes/home.md#rollback-in-the-running-guest) then requested an undo, a blocked login ended in expiry, and the original manager's saved data matched both times. The guest also accepted [approval only from a new login](../home/package/README.md#approval-from-a-new-login). |
| Keep root access | An owner who is locked out cannot undo anything. | The key-only [backup login](../home/fallback/README.md) worked in the guest while the owner's own login was blocked, and [one added line](../home/fallback/README.md#start-with-the-tv) starts it with the TV. [One command](../home/package/README.md#starting-the-backup-login-with-the-tv) added and removed it in the running guest, also after a power cut. |
| Start with the TV | Lumo must survive a restart and never keep the TV from working. | The [starter](../home/starter/README.md#in-the-running-guest) ran Lumo's manager with the TV, also at the start after a power cut. After two power cuts in a row, a crash and a hang the original ran again by itself. Next, let one installer add the program, the starter and the backup login, and keep an approved trial across a restart. After a [factory reset](#what-the-tv-asks-of-the-manager) the original must run. |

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

The [original inventory](apps/index.md) is historical. The
[responsibility audit](apps/responsibilities.md) maps every surveyed
role and its supporting programs to the bare system. Use the
[release issues](issues.md) for acceptance and unresolved failures.

* Base owns power, panel, picture, sound, source selection and key
  routing. Test actual picture and readback together, including
  recovery after a bad signal or a failed visit.
* Phone Control owns remote access. Verify discovery, replacing
  a lost phone, app identity and missing settings on the current
  [phone interface](phone-api.md#phone-control-on-the-bare-system).
  Keep the full virtual setup distinct from physical enrollment.
* Hub and Web Engine are independent extras. Confirm visible arrival
  before reporting a launch. Keep locks on every entry and restore
  focus after exit, loss of service or an offline error.
* Networking, time and administrative access must survive application
  failure. Keep the existing login when adding the key-only fallback.
  The original-system installer needs independent physical evidence
  of a trial, acceptance and removal.

### Home Assistant

**Works in an isolated Home Assistant Core lab.** Lumo TV's own Phone
Control handles both Lumo Remote and Home Assistant. The connection is
local and uses the existing phone API. The built-in integration runs
in Home Assistant. Nothing else has to be installed on the TV.

[Hub's setup page](../hub/README.md#home-assistant) shows the TV's network
name and points to the same pairing controls. Existing pairings remain
available with Hub turned off.

| In Home Assistant | What Lumo must keep | In the lab |
| --- | --- | --- |
| The TV appears by itself | Lumo TV's network name and [compatible discovery service](../phone/src/responder.rs) | Home Assistant Core discovered Lumo TV by name, filled in the address and completed a new PIN pairing. |
| Pairing | The PIN on the screen and a separate permission for each client | Works |
| On and off, remote keys | The power state and the same key numbers | The right keys arrive |
| Volume and mute | The audio settings and their readback | Works, also with a volume number |
| Inputs and apps | The input list, the current input, app launch and the current app | Core selected HDMI and Lumo Hub, opened the store with remote keys and saw the source disappear and return. Individual Hub packages have no Home Assistant launch entries. |

1. **Keep the server check.** [The isolated test](changes/hub.md) runs Core
   with the real phone and Hub services and simulated TV hardware.
   [A separate M60 guest](changes/hub.md#core-across-the-m60-firewall)
   accepted discovery, first pairing, source and remote commands through
   the firewall. Discovery on a home network and timing on the physical
   set remain unverified.
2. **Check direct app selection.** Selecting Lumo Hub already needs no
   add-on. The paired [app interface](phone-api.md#phone-control-on-the-bare-system)
   opened a local package and confirmed its foreground identity in an
   isolated Android client test. Check actual Hub, Web and Player starts
   on the TV and how the built-in integration discovers their IDs before
   advertising direct selection in Home Assistant.
3. **Then consider the other direction.** A camera picture, a notification or a
   page with chosen devices on the TV. It would be an extra that the owner turns
   on. The scope of this part is still open.

### Managing Cast and streaming apps

**The built-in Chromecast has to come back.** A finished Lumo TV lets
a phone cast to the TV itself, as it does today and without a device at an HDMI socket.
It may come late, but the project is not finished without it. It has to be Google's own
receiver from the TV, because [phones accept no other](board.md#managed-not-rewritten).
The [bare system](board.md#from-the-ground-up) has no receiver. Lumo
runs it as an optional input.

On the TV the original receiver and the [software
player](changes/cast.md#software-playback-on-the-tv) played a ten-second
H.264 and AAC clip from a PC sender. Video skipped while quiet audio
continued. A separate [sound correction](changes/cast.md#sound-level-correction)
preserved the source level by default. The owner confirmed clear sound
on replay.

The [CPU renderer](changes/cast.md#video-timing-on-the-tv) delivered
93 fresh exchanges for the 300 pictures in the 720p30 control. The
[first GPU renderer](changes/cast.md#cast-graphics-on-the-tv) reached
151. [Reading controls on a worker](changes/cast.md#reading-controls-outside-the-presentation-thread)
raised that to 195. After [keeping sound flowing under load](changes/cast.md#keeping-audio-flowing-under-decoder-load),
the same control delivered 193. The 720p60 clip finished with 278 fresh
exchanges over about 14.2 seconds. The [next comparison](changes/cast-presentation.md#releasing-a-picture-after-the-renderer-reads-it)
removes copies between the decoder and renderer. Count the last
picture, timing relative to sound and gaps between exchanges. Measure
[menu speed](changes/graphics-review.md#cpu-baseline-on-the-m60-d1)
separately.

The [base](../base/src/media.rs) handles audio and the clock.
The [guest comparison](changes/cast.md#software-video-in-the-guest)
covers sender volume, pause, seek and return to HDMI. The set restarted
unexpectedly during the earlier [hardware decoder trial](changes/cast.md#on-the-tv).
That build remains withdrawn. The [cause is understood](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard)
and the decoder itself now takes 4K at 60 pictures per second on the TV.

On an earlier build the owner's phone opened YouTube without playback.
The cause of the signed-out message is unknown. A normal phone launch
with the software player remains to be verified.

1. **Finish the connection to the receiver.** Check the controls, the first
   picture and sound together, and what happens when the sender leaves.
   The [program that controls it](apps/cast-control.md) is one that Lumo writes anew.
2. **Try it on the base in the emulator.** A phone there has to find the TV, start
   something, pause it and end it. The TV has to come back to its input afterwards.
3. **Make it an extra like the others.** An owner can [bring it, renew it and take it
   away](alone.md#chromecast), and the base works without it. Turning it off is part of the
   terms: without them it does not run.
4. **Play protected video on a TV.** The [first public licensed test](changes/cast.md#first-licensed-test-film)
   reached 39.350 s on the reference TV with video only. The
   [muted AAC test](changes/cast.md#first-licensed-test-with-an-aac-track)
   reached 25.133 s with advancing sound counters and five pictures
   omitted. Verify the panel, audible sound, synchronization, licence
   renewal and full playback. Lumo never reads or copies a key.

**Netflix and Disney+ are required for release.** The
[four service paths](issues.md#release-blockers-and-hardware-limits)
need separate subscriber tests, over Cast first and then with
legitimate publisher applications installed as removable extras.
The Disney+ receiver introduction appeared. Netflix initialization
remains incomplete. Neither result verifies subscriber playback.

**Free services come first.** On December 30, 2026 the owner named the web apps as what is
still missing from the stock software, and chose services like Tubi and Pluto TV to start
with. Lumo opens a service's own page for TVs in the [Web Engine](#lumo-web-engine) and says
honestly what it is. If a service refuses Lumo, it stays absent. Protected films need the TV's
licensed path, which the Web Engine does not use yet.

**The original's browser comes back as an extra for streaming apps,** as the owner proposed on
the same day. Most services, among them Disney+, Prime Video, Hulu, HBO Max and Tubi, were web
pages in that one browser. It was built for this TV with its licensed path. Google
[requires a license agreement](https://developers.google.com/widevine/drm/overview) for any
program that uses Widevine, and the Web Engine has none, so the Web Engine stays without
protected films. The browser stays unchanged and closed in, only opens the services' pages, and
is never in a download of Lumo. So far a film without protection has played in a page of Lumo's
own in a closed guest, through Lumo's own [media library](../streaming/media/src/lib.rs). Nothing
of it has run on the TV yet, and each service decides whether it accepts a changed TV. Netflix
and YouTube were programs of their own.

A service without protected films needs none of this. The list can send it to the Web Engine, see
[its pages of streaming services](../web/README.md#pages-of-streaming-services).

In Hub such an app is like a web app: a card, a lock, a start from a phone, and Home always
leaves it. Back stays inside the app. [`streaming.rs`](../line/src/streaming.rs) describes the
list of apps and how the base starts one. The app and Google's receiver draw into the same frames
of one screen layer. So the receiver rests while a streaming app is open, and nobody can cast to
the TV until it is closed.

**Prime Video and Netflix come first,** as the owner asked on December 30, 2026. Prime Video is
the first real service on the TV, because there is an account to test it with. Its page is one of
the browser's, but the original also ran Amazon's own player beside it, and it isn't known yet
which of the two plays the films today. Netflix needs its own unchanged program and Lumo's
versions of what that program asked of the stock software, which is the larger job. Without an
account only its sign-in page can be checked. Both probably need the TV's own PlayReady identity,
and Netflix also its Netflix identity. The owner allowed both back on the TV for these two apps, still
encrypted and only for the original's copy protection.

**YouTube and YouTube TV come back as TV apps too,** as the owner asked on December 30, 2026. In
the original one program, Cobalt, ran both, and it comes back unchanged for both. YouTube TV shows
live television and probably needs the licensed path. Cobalt and Netflix's program share most of what they ask of the stock libraries for
the decoder, the sound and the network: 42 functions, of 53 and 61. So Lumo writes its own version
of those once for both, YouTube first. Amazon's player asks for other things.
They are in [`streaming/programs`](../streaming/programs/src/lib.rs). On December 31, 2026 the
unchanged Cobalt showed a page of Lumo's own with it in a closed guest, drawn by the TV's graphics
library, took the keys of the remote and ended when asked. The [launcher of
the streaming apps](../streaming/src/program.rs) starts it from its image on the TV, shut in as a
user of its own, and the Hub has both apps if the TV has the image.

Its [films](../streaming/programs/src/film.rs) play on that page as well, as far as they are not
protected: H.264 and VP9 with AAC sound in 1080p, shown by Base in their place on the page or on the
whole screen. Pause, a jump and the change to another film worked with the keys of the remote. After
each of them the time on the page and the picture agreed, and no picture was left out. Cobalt asks for
no HDR, no HEVC and no Opus. Its films in 4K are not tried.

**Protected films** wait for a try on the TV. Cobalt has its own Widevine part. Its questions go to the
process that Cast and the browser already use for the sealed part of the chip, and Base has each
picture [opened there](../streaming/programs/src/orders.rs). Once per TV that part needs a certificate
from Google, which Lumo's library [fetches for it](../streaming/programs/src/certificate.rs). No guest
can open a protected picture. In one on December 31, 2026 an encrypted film stayed black, the clear
ones after it played, and the unchanged Cobalt got as far as the first question for the chip. Only
H.264 and HEVC can be protected. A protected film in VP9 stops, because the chip would need changes
inside of its encrypted packets.

Netflix's program asks the TV's PlayReady instead, which Lumo runs in
[a process of its own](../playready/src/sealed.rs). Base has each of its pictures
[opened there](../base/src/media/sealed.rs) with the key that the order names, one picture after the
other. On December 31, 2026 the whole way ran in a guest, with stand-ins for Netflix's program and for the
maker's library: every order got there with its place, sizes, start number and key, and the film was right. What the real library
answers to an order of Lumo's only the TV can show.

On December 31, 2026 YouTube's own pages opened in it on the TV, as a guest and without films, which
that build did not have yet. So YouTube accepts a program that calls itself Cobalt 9.

**Netflix has its launcher.** Its [unchanged program](../streaming/src/netflix.rs) runs in the same way,
as a user of its own. It reads the TV's encrypted identity itself, and its signed program goes to
the chip through a [process of its own](../streaming/src/nfseal.rs). In a closed guest on December
31, 2026 it opened its window and had that program loaded, with stand-ins for the identity and the
chip. Then it ended, because only a real identity takes it further. So its sign-in page can only be
tried on the TV, and it has not run there yet.

Its films, as far as they are not protected, use the same library as Cobalt's. A stand-in of ours,
linked and calling the decoder as that program does, played H.264 in 720p in a closed guest on
December 31, 2026, with AAC and with Dolby Digital Plus: in a part of the screen, then after a jump
on all of it, and to the end of both tracks. No picture was left out. The clicks of its menus stay
silent, because Base plays one sound at a time. Netflix's program itself has not played a film with
Lumo.

**Only copy protection is a reason for it,** see [the rule](board.md#managed-not-rewritten).
Tubi falls under it, because 15 of 18 films from its front page needed a license. Its live TV and
open films also played in the Web Engine's version on a computer, but opening the page would take
the TV about 40 s or more by estimate. On the computer its page needed 5.2 s of processor time in
the first 8 s, and 4.6 s with the engine's script compiler on, which is off on the TV. So the
compiler would save about a tenth. Pluto TV ended with an error there, and it isn't known
yet whether its films are protected.

**Twenty-eight more services** are in [the list](../streaming/apps) for the original's browser since
December 31, 2026, from Acorn TV to Sundance Now. On the TV each showed its real first page or its
sign-in there, eight of them in a second round with a minute for each, and AMC+ in a third. Nobody
signed in, so whether their films play is not known. NFL opened there too and stays with Lumo's own
engine. Three others with mostly protected films are not in the list: DirecTV and FOX One ask
for a device number, which stays empty, and NBC News stops at its logo.

**FreeTV, Fawesome and PBS Kids** moved there from the Web Engine's part of the list on the same day.
In the Web Engine on a computer the films of the first two and the live channel of PBS Kids turned out
to be protected. In the original's browser on the TV, a protected episode of FreeTV played in 720p with
25 pictures per second and none left out, and its sound arrived too. Fawesome played 80 seconds in 1080p
with 30, without protection. Whether that was the film or an advertisement is not known. PBS Kids ended
the browser with the first sound of its page.

**Sound that the original's browser decodes itself** was the reason. The browser loses parts of what
it decodes and can crash, so [Lumo's media library](../cast/src/media/audio.rs) no longer lets it. AAC in
one channel or at unusual rates goes to the TV's decoder like that of films, and the library decodes
MP3 with [Player's decoder](../cast/src/media/mp3.rs). A page hears that Vorbis and Opus cannot play.
Checked in a closed guest, and not on the TV yet.

**Handing over a single film** is the owner's idea for services with open and protected films.
The service's page runs in the Web Engine, and only a protected film opens in the original's
browser. The original already started its apps with an address, so this can work if a service's
page there opens directly at a film. Not known yet: whether it does, how long the change takes
in both directions, and whether the Web Engine notices a protected film before it fails. Sign-ins
would be separate. Measure this with the first service that runs in both.

**A fresh installation must keep these parts,** as the owner decided. An installation deletes
nothing by itself, but `clean now` does, and [its list](../start/src/clean.rs) doesn't name
them yet. The browser, its libraries and what it uses as its identity stay in their places, and
so does Google's receiver. Lumo never reads, copies or passes on a certificate or key. The
reference TV was cleaned before, so its owner's own saved copy goes back there once. Until the
list has changed, don't run `clean now` on another TV.

Lumo does not write its own version of any service. Each one is an extra, and the person using
the TV decides about it on the Manage apps page with Lumo Remote.

| Action | Result |
| --- | --- |
| Turn off | It stops, does not start with the TV and its tile is hidden. Its files and sign-in stay. |
| Turn on | It works as before. |
| Remove | Its files are deleted to free space. A checked copy allows it to be restored. |
| Update | The maker's newest version for this TV is installed and the result is shown. Automatic updates can be on or off for each one. |

1. **Learn each one first.** Record what starts it, where its files and
   sign-in are, what it shares with others and where its updates come from.
   Cast starts from a script on the system partition, which gives its switch a
   place.
2. **Protect the others.** Players share browser and protected-playback files.
   Removing one must not break another. Say so before the choice is made.
3. **Use only the maker's updates.** Check the signature or digest that the
   stock installer checks. A failed update leaves the old version working.
4. **Test each action in the guest,** across a restart and with a power cut.
5. **Check protected video on a TV,** because the emulator cannot play it. Play
   something in each app before Lumo is installed and again afterwards.

### Keep apps open

**Planned. Nothing is built.** Going back to an app should take a moment, not a
whole new start. The memory for that is there, but apps end early today:

- **Free memory.** With an HDMI input on the screen, 640 to 770 MB of the 1.25 GB
  that Linux has were free in several samples from the TV. All of its programs
  together used about 280 MB: the browser 96, VIZIO's manager 61 and Cast 57.
- **The browser** shows SmartCast Home and most streaming apps. By reading, it has
  one main page, which the next app replaces. In the emulator it also crashes when
  some apps close, and then has to start again. The TV has logged the same crash.
- **YouTube's player** closes itself as soon as another app takes the picture from
  it, by reading. It can also [sleep](https://cobalt.googlesource.com/cobalt/+/19.lts.2/src/cobalt/doc/lifecycle.md):
  it gives up picture and sound, waits without processor time, and later goes on where
  it left off. That is in the TV's version too, but the stock software does not use it.
- **Netflix** can already wait in the background, as seen on the TV.
- **The TV's kernel has two things that phones use for this.** It can freeze a group
  of programs, so that they take no processor time. It can also close the least
  important one when memory runs short. The stock startup files set up neither. It
  cannot compress memory as a phone does. Nothing of this has been tried yet.

These points are about the original software. **On Lumo's own system** 610 of
1,223 MB were free on December 27, with the Cast receiver running. A web app held
150 to 200 MB after a short visit, and 360 MB once with large photos. The programs
share some of that memory, so the real need is lower. Coming back to an app took
5.7 seconds until the first picture in Litefin and 3.7 in Immich Lite (one try each),
because leaving an app ends its whole browser.

| Question | Plan |
| --- | --- |
| What stays open? | The apps used last, as many as fit, also while an HDMI input is on the screen |
| What does an app do in the background? | Nothing. It is paused, takes no processor time, and leaves the picture decoder and the sound to the app in front. |
| When does it end? | When somebody closes it, and when memory runs short. Then the one that was used longest ago goes first, as on a phone. |
| Where can it be closed? | On a page that lists the open apps and the memory of each one. It works with Lumo Remote. |
| Can this be turned off? | Yes. An app then ends as it does today. |

1. **Measure first.** Most streaming apps open in the emulator without signing in,
   so this needs no TV. Take a web app, YouTube's player and an installed program.
   Record how much memory each one needs, how long it takes to open, and what it
   does when the [app manager](apps/amapp.md) tells it that it is no longer in front.
2. **Begin with Lumo's own apps.** Lumo Home already stays in memory.
   [Lumo Player](#lumo-player) has to pause and go on from its first version.
3. **Then YouTube.** Let its player sleep when another app comes to the front, and
   wake it up when somebody opens YouTube again. The stock app manager would still
   tell it that somebody else has the picture now, and then it closes.
   [Lumo's own app manager](#finish-line) could leave a sleeping player out. Find out
   whether that works without a change to the maker's program. Until then YouTube
   has to start again.
4. **Then web apps.** They need a second page or a second copy of the stock
   browser. The browser itself stays as it is.
5. **Keep a reserve.** The TV has no swap space. Find out what the largest app
   needs with 4K video, and close an older one before that memory is gone. Try
   whether the kernel can do that alone once it knows the order of the apps.
6. **Check protected video on a TV,** because the emulator cannot play it. An app
   that comes back must be able to go on with its film.

### Locked apps

**In development.** [The PIN](../base/README.md#locked-inputs) protects
sockets, Chromecast and Hub. Once a PIN exists, **Settings → Manage apps → App Locks** offers
separate switches for Player, local apps and Web apps. Base checks the
destination on the first page, protects Web sign-in management and requires the PIN
before removing a Hub app. These additions have host coverage. TV checks
and a clearer explanation in Lumo Remote are pending.

The original
software can only lock TV channels by age rating, and has no such menu on this
TV. Lumo locks apps instead, as phones and tablets do. It is
[an extra](board.md#the-base-and-the-extras): nothing is locked until the owner
chooses a PIN.

| Question | Plan |
| --- | --- |
| What can be locked? | Each app in Manage apps, casting, and inputs such as the one with a game console |
| What happens then? | A page asks for the PIN instead of opening the app. Lumo Remote enters it. |
| How long does it stay open? | Until the app is closed or the TV turns off |
| What else needs the PIN? | Changing a lock or the PIN, removing apps and turning off this extra |
| What if the PIN is forgotten? | The owner's root login can remove it. A lock never touches that login. |

**What streaming apps need.** Each app decides itself which film suits whom.
Its profiles, age limits and own PIN are part of the app or the account.
VIZIO's helper for apps has no question about them, and VIZIO's home screen only
shows an age rating. So the TV locks the whole app, the app limits what is
inside, and Lumo has to keep everything that the app has saved.

1. **Find every way in.** Lumo Home, phones, Home Assistant and the app buttons
   of the infrared remote ask the manager, which can refuse. A cast from a phone
   does not ask it, and neither does the TV when it brings back its last program.
   The TV reports each new app, so Lumo may still cover it. Try all of them in
   the guest.
2. **Tell a remote why.** The phone interface already has a word for "this needs
   the PIN". Lumo Remote needs a message for it.
3. **Give Lumo a PIN of its own.** The TV has one for its factory reset, but the
   original software keeps it in readable form and does not count wrong guesses.
   Lumo's cannot be read back. Each wrong guess makes the next one wait longer,
   also after a restart.
4. **Try each app's own limits.** A child's profile must be the same after a lock,
   a restart and an update.
5. **Say what it cannot do.** It keeps children out of an app. It does not stop
   anyone who plugs in another device or has the root login.

### What the TV asks of the manager

Phones are not the only ones that talk to the manager. Lumo's cannot take over on a
real TV before these work too:

| Who | What is missing |
| --- | --- |
| Streaming apps | They use a helper from VIZIO that can ask the manager for 82 things. Lumo has no answer for 37 of them, such as the sign-in token, what an app has saved, and consent and advertising. It also keeps a connection open, over which the manager reports changes and keys. Lumo has no such connection yet. The TV's own web server offers this helper to the apps and has to go on doing so. |
| Back and Exit in an app | The manager decides what these keys do if the app does not want them. The original one opens SmartCast Home. Lumo gives them back to the TV so far, and has to open Lumo Home. |
| The TV's own programs | The menus, the Bluetooth remote, VIZIO's helper for installed programs and the picture recognition sign in with a word that the manager leaves for them after each start. Lumo answers what the [network announcement](apps/mdns-app.md) needs. It does not know 25 other things that they ask for, and names each one in the TV's log. AirPlay and HomeKit, where they are installed, use the manager too. |
| The list of app addresses | Most streaming apps are web pages. The original manager downloads VIZIO's list of their addresses. With the current one Lumo finds 342 of the 353 apps in VIZIO's directory, with the one in the firmware 55. |
| The owner | The terms for apps are accepted on VIZIO's home screen, which Lumo replaces. Lumo Home needs a page for them. It never answers for the owner. |
| The first setup after a factory reset | VIZIO's setup pages ask the manager how far they are. A reset keeps Lumo's programs, because it does not touch the system partition. |

1. **Record what each program and app asks** in the guest, as for the phone.
2. **Answer it in Lumo's manager,** and only on the TV's own address. The sign-in for
   the TV's own programs [is there](../home/service/README.md#who-may-ask-what). Give
   the recognition nothing that the owner has not agreed to.
3. **Renew the list** only as far as the owner wants it, and keep the last good
   one if a download fails.
4. **Let a factory reset bring back the TV's own software.** The reset empties
   `/data`. If Lumo only starts while a file from its installer is there, the TV
   sets itself up as when it was new, and the owner turns Lumo on again.

### Lumo Player

The [reference release](handoff.md) now includes
[Library Access](lumo-player.md#library-access-for-phones). Each paired
controller needs permission on the TV before it can browse, search,
request artwork or choose something to play. The app and Player passed
the joint guest check. The permission question and controller list still
need a look on the real panel.

**In development.** [Lumo Player](lumo-player.md) opens from
its card on the first Hub page. The paired Android 17 remote also opened
it from [Shortcuts → Add shortcut → Installed apps](changes/player-install.md#opening-player-from-installed-apps).
Start with [source selection](lumo-player.md#choosing-a-source).
Search stays in the selected server. [USB Drive](lumo-player.md#usb-drive)
has its own folder browser, including [music beside subfolders](changes/player-install.md#usb-albums-with-subfolders).
Eight filesystems opened a photo in the guest. On the TV a FAT32
volume appeared and Back released it. Check physical media playback
with a separate drive. If Find Servers receives no
local answer and Litefin is installed, the TV can offer
[Use Litefin Address](changes/player-install.md#the-configured-choice-on-the-tv)
for review. Player signs in separately. The virtual remote and
an isolated Jellyfin server exercised sign-in, search, captions, pause, return to the same
row and resume on a test clock. A separate [direct MP4 check](lumo-player.md#direct-mp4-in-development)
on Jellyfin preserved packet times, saved position and Matroska fallback. The [package checks](../player/README.md#owner-updates)
cover separate addition, replacement and removal. A [real TV
visit](lumo-player.md#native-jellyfin-on-the-m60-d1) confirmed
Direct Play to the last half-second marker on both halves and a
return to the same result. [Music and audiobooks](lumo-player.md#music-in-development)
and [posters and covers](lumo-player.md#posters-in-development)
are installed on the reference TV. The [film and song check](changes/film-sound.md#switching-between-a-film-and-a-song-in-player)
passed on both virtual outputs. Check listening and album transitions
on the TV. [Navidrome](lumo-player.md#a-music-server-in-development) has
lab evidence. [Immich](lumo-player.md#a-photo-server-in-development)
opened real photos and [one short video](changes/player-install.md#one-home-video-through-the-last-picture)
on the reference TV with both accounts saved. Improve handling of
files that fail the size, container or timing checks. Use one TV playback path for films, music
and audiobooks from the owner's own server. Coordinate with the
[shared decoder work](../base/src/media.rs) and the
[Web Engine plan](web-engine-plan.md). Keep service sign-in and browsing
with the selected client. A standalone player can use the same playback
controls as the web apps.

For the M60, start with the [display and browser prerequisites](changes/web-platforms.md).
Use the internal video route only under one owner's control. Verify
independent graphics updates, sound timing, app geometry and the return
to HDMI before expanding the catalog. Keep the existing software Cast
receiver independent of the Web Engine.

| Service | Used by | For | Sign-in |
| --- | ---: | --- | --- |
| Jellyfin | 61% | Films, series, music, audiobooks | [A code](https://jellyfin.org/docs/general/server/quick-connect/) on the TV, confirmed on a phone or computer |
| Plex | 30% | Films, series, music | [Through plex.tv](https://developer.plex.tv/pms/). Its rules for other players still need a check. |
| Audiobookshelf | 21% | Audiobooks, podcasts | [Name and password](https://api.audiobookshelf.org/). The server keeps the position. |
| Navidrome | 16% | Music | Name and password with [the Subsonic protocol](https://www.navidrome.org/docs/developers/subsonic-api/), which other music servers share |
| Emby | 4% | Films, series, music | [Name and password](https://dev.emby.media/doc/restapi/User-Authentication.html) |
| Immich | | Photos, videos | [E-mail address and password](https://api.immich.app/), and the server makes a key for the TV |

The shares come from a [2025 survey](https://selfh.st/survey/2025-results/) of
4,081 people who run their own servers. They could name more than one.

1. **Prove playback first.** On the TV, test stereo samples and H.264
   independently, then together on one clock. Check play, pause, seek,
   stop, audio tracks, subtitles and return to the original input.
   Keep the media path independent of any particular app.
2. **Finish one service.** Start with Jellyfin. The earlier
   [lab app](../apps/jellyfin/main.js) already lists films, resumes them and
   offers a quality choice in the emulator.
3. **Add the others one at a time.** The player and its controls stay the same.
   A connector only signs in, lists titles and returns an address to play.
4. **Play on the TV alone.** A server's own conversion may help where it is
   already set up, but no feature counts as finished because of it. Neither a
   computer nor a server has to prepare a file first. Still open for H.264:
   * **Stored sideways.** Built for films up to 1920×1088, not yet seen on the
     TV. Base copies the decoder's pictures and
     [the GPU turns them](../player/README.md#films-filmed-upright). On the TV
     check how smooth it is, the colors, and a seek and a pause.
   * **Upright, up to 1280 rows.** The decoder gives no picture above 1088
     rows. Cast [draws 720×1280](changes/cast-portrait.md) at 30 pictures per
     second with the processor. Player could do the same and does not yet.
   * **Larger, up to 4K.** The decoder gives no picture, and Player says so. In
     4K the processor would be far too slow as well. What to do about the sizes
     in between is [open](issues.md#release-blockers-and-hardware-limits).
5. **Keep the sign-in on the TV,** where only Lumo can read it. The owner can
   add several servers, sign out and remove each one.

### Protecting the old kernel

**The firewall, the stricter settings and fewer rights are on the TV since December 28.
The rest is planned.** The TV's kernel is part of the
[locked start](board.md#never-change), so Lumo cannot update it. It reports
itself as Linux 3.10.0, the first release of its series. That series received
[108 updates](https://cdn.kernel.org/pub/linux/kernel/v3.x/) with about 6,700
fixes until 2017. VIZIO may have added some of them without changing the number.

**No service can add those fixes.** Linux can replace kernel code while it
runs only [since version 4.0](https://kernelnewbies.org/Linux_4.0), and still
not on 32-bit ARM like this TV. This kernel does allow small hooks, but a
wrong one crashes the whole TV. Keep that for one serious, well understood
fault, if ever, and only in the emulator until then.

**A service can keep attacks away from the old code.** The first three steps
use features that this kernel already contains:

| Step | What it does |
| --- | --- |
| Firewall | **On the TV since December 28.** Only the home network reaches the few ports that the phone, Cast and SSH need. The TV has no tool for the kernel's own firewall, so [`lumo-net`](../base/README.md#who-can-reach-the-tv) gives it the rules itself, for IPv4 and IPv6. |
| Stricter settings | **On the TV since December 28.** [`shield.rs`](../base/src/shield.rs) hides the kernel's internal addresses and its log from programs without rights, protects shared folders against planted links and ignores redirects from the network. These settings end with a restart, so the base makes them at each start. Drivers stay allowed, because Wi-Fi loads its own when somebody turns it on. |
| Fewer rights | Give each Lumo program its own user and only the access it needs. **On the TV since December 28.** `lumo-phone`, `lumo-hub` and [`lumo-net`](../net/src/rights.rs) are not root. The TV's Cast supervisor and renderer launcher still run as root. The [receiver and its helpers](../cast/src/helper.rs) run separately with fewer rights. The [namespace parent](changes/cast.md#settings-and-the-parent-of-the-receiver) drops its rights once the receiver starts. `lumo-start` has to stay root for the owner's login, and only root reaches it. `lumo-base` has to stay root for the chips. It takes from each program [only the orders that it needs](../base/README.md#who-can-reach-the-tv). In a saved list 38 of 72 stock programs run as root. |
| Newer programs | Replace what touches the internet first: the encryption library from 2016 and the Wi-Fi software. The browsers of the streaming apps [stay as they are](board.md#managed-not-rewritten). |
| Stability | Restart a program that hangs, and limit the memory that one program can take. **Begun.** [`lumo-net` and `lumo-phone`](../base/README.md#how-the-tv-stays-on) have both, in the emulator and on the TV. Hub supervision and limits are under test in the development tree. The Cast player has a memory limit. |

1. **Measure first.** Record which ports, drivers and settings the stock
   software uses in every state, or a rule will break Cast, updates or SSH.
2. **Build it as a separate service** after the
   [starter with a way back](board.md#replace-these-last). If it fails, the TV
   continues without it.
3. **Add one rule at a time in the emulator,** which runs the same kernel. The
   owner's SSH login must stay open under every rule.

This lowers the risk. It does not make the kernel current. Keep the TV behind
the home router and never open its ports to the internet.

### Managing root access

**The login and its page work in the emulator, the login also on the TV.** Lumo TV keeps the owner's root access. The owner
can also manage [Lumo's own login](../base/README.md#two-logins) on the TV itself, turn it on and
off as needed and see who may use it. It accepts only keys, never a password.

| Question | Answer |
| --- | --- |
| Where is it? | In the menu: System, About This TV, Root Access. The remote is enough to use it. |
| What does off mean? | The login stops, opens no port and stays off after a restart. The saved keys are kept. |
| How does it come back? | With the same switch, without a network or a computer. |
| Who may log in? | The page names each computer with a saved key and can remove it. |
| What if Lumo has a fault? | The login starts on its own. It does not need the picture, the menu or the phone control. |

1. **Have it before the stock startup goes.** An owner's present login can depend
   on a script of the system partition. Lumo's own login must have worked from
   another computer before that script is replaced.
2. **Say what remains.** Before it turns off the last way in, the page says so.
3. **Decide what a fault may do.** If Lumo fails to start several times while
   the login is off, it could open the login by itself, still only for the
   saved keys. The owner chooses this before it is built.
4. **Test it in the guest.** Done: on and off across a restart, an update and standby, a login
   without `lumo-base`, a lost network, a full disk and a damaged key file.

### Restore from a USB drive

**Built, and tried on one TV.** A TV with nothing but Lumo has [restore mode](alone.md#restore-mode).
The owner holds a Volume button while the TV starts, and a small program that needs neither the
network nor the rest of Lumo takes a signed release from a USB drive. On December 26, 2026 it
brought the release back on the owner's M60-D1, with the drive in from the start.

It cannot help a TV whose system partition cannot be read.

### First installation for another owner

A [source build](release.md) now stages one reversible first installation,
its separate installer, dependency notices and release record for review.
Two clean builds agreed on one computer. Both delivery modes require
an existing administrator login. The [ARM tests](install.md#evidence-and-remaining-checks)
cover fresh logins, approval and return in a guest. Independent builds
on another computer, production trust and an actual first trial remain
open. Do not publish a package before all release requirements are met.

### Updating Lumo TV from GitHub

**Planned.** The part on the TV is built: the [menu takes a signed package from a
USB drive](alone.md#an-update-from-the-menu), with a trial and a way back. Publishing releases and
fetching them are not. An owner who has installed Lumo TV should
be able to move to a newer version published in the
[project's GitHub releases](https://github.com/Dragonswithin/lumo-tv/releases).
An update is another app change. It uses the same package, trial,
[approval from a new login](install.md#keeping-root-access) and
[rollback](install.md#rollback-plan) as the first installation.

1. **Publish a release.** Attach the signed package, its version and
   its notes to a GitHub release. Lumo trusts the release signature.
   A download from GitHub is not proof that a package is genuine.
2. **Keep USB and SSH as other ways in.** SSH has updated the reference TV,
   a USB drive so far only the emulator. Neither may be the only way to
   stay current, because that would need a computer.
3. **Let the TV fetch it.** This is the way that counts. The owner starts
   the check. It downloads
   to a staging area, verifies the signature and stops on any mismatch.
   Confirm secure connections, a wrong clock, a lost connection and a
   full disk in the guest before relying on it.
4. **Keep the way back.** Preserve the automatic protections during a trial.
   On the reference TV the [fixed fallback](handoff.md) stays available. Refuse an
   older or repeated package unless the owner asks for that version.

Lumo does not check for or install updates on its own unless the owner
turns that on. It leaves stock firmware updates and their settings alone.
This work depends on a permanent release key, the installer and keeping
Lumo across a restart.

### AI control for every Lumo app

[Phone Control](assistants.md) serves MCP on its existing encrypted
connection. [Hub](../hub/src/mcp.rs), [Web Engine](../web/src/mcp.rs),
[Desktop](desktop.md#for-assistants) and [Player](../player/src/mcp.rs) have local tools. The emulator and
Lumo CLI have their own servers. A PC using the remote API has a
different pairing from an assistant using the TV's MCP service.
The version-aware connection between them remains open. The design
follows the shared commands used by the UI, CLI and MCP in the
ArtCraft applications such as [PhotoCraft](https://github.com/storytold/photocraft).
The server of Phone Control covers points 2, 4 and 5 below and worked in the
emulator. No assistant has used it on a TV yet.

1. **Name every action once.** Give each command an ID, a description and
   typed parameters. The screen, scripts and the MCP server use that one
   list, so an assistant can do what a person can and nothing hidden.
2. **Use a separate pairing.** The TV displays the number for the
   new assistant, lists it and lets the owner remove it. Keep that
   identity separate from a remote control.
3. **Connect it from a computer.** [`lumo-cli mcp`](https://github.com/Dragonswithin/lumo-cli#use-lumo-cli-from-an-ai-agent)
   runs there over standard input and output, which every MCP client can use.
   Today it has tools of its own for status, inputs, keys, apps, volume and
   settings. With Lumo TV it should find the TV, check that it is the right one
   and pass on the TV's own tools, so that they always fit its version.
4. **Say enough to do it right.** Each setting comes with its values, what it
   does and why it has no effect at the moment. A change reports what the TV
   confirmed and the value from before, not only what was sent.
5. **Begin with reading.** A new assistant can only look. The owner allows it on
   the TV to change things and can take that back. With that right an assistant
   can do everything that a person can do with the remote control.
6. **Work without a TV too.** Let the same server use the development
   emulator, so an assistant can try something and see the screen safely.

The TV works the same without an assistant, and the owner can turn this off.
Text shown on the TV is content, never an instruction to the assistant.

Lumo Player and the other apps on the TV come next, then the Android client.

### Settings that choose themselves

**Begun, and important.** Lumo [chooses the picture mode](../base/README.md#automatic-picture-modes) for
films with 24 pictures per second, for games with more than 60, for game consoles and computers by their name,
and for the sizes of computers. The menu says what it was chosen for, and has
[tips for the device](../base/README.md#tips-for-the-device). The owner
decided on December 28, 2026, that this is on from the start. A mode that somebody has chosen stays. The
rest of this page is planned. Work with a few users showed
that most people do not know how to set up a display, what its settings do or which
of them fit what they watch. So Lumo TV should find out what is connected and what is
playing, and choose the best settings by itself. That is the default. Everything can
still be changed.

| What Lumo notices | What it could choose |
| --- | --- |
| A computer | Every color of each pixel, the whole picture without cut-off edges, little delay |
| A game console | The shortest delay, and HDR if the console sends it |
| A film with 24 pictures per second | Natural colors and no added motion |
| Television, streams and old devices | The usual picture, and less noise where the signal is weak |
| HDR | Light and colors that are made for it |
| A bright or a dark room | More or less light |
| A sound bar | Sound from the bar, and none from the TV's speakers |

1. **Find out what the TV can know.** A device tells its size, its rate and HDR, often
   its name and kind, and sometimes whether it shows a film or a game. Write down what
   of that each socket passes on. HDMI-5 has a chip of its own and may tell less. The name comes
   over CEC, and Lumo uses it for consoles and computers. Whether a device says "film" or "game" is in a packet that only
   the picture processor reads at HDMI-1 to HDMI-4. Lumo has no way to it yet.
2. **Follow the content, not only the socket.** One streaming player shows menus, films
   and sports. A change must not turn the screen black or jump in the middle of a
   scene. If Lumo is not sure, it takes the usual picture.
3. **Say what was chosen, and why.** A short line on the screen and in the menu is
   enough, such as "Film: natural colors, no added motion".
4. **Let the person win.** What somebody changes stays for that input and that kind of
   picture. "Automatic" brings Lumo's choice back. No setting is hidden or locked
   because of it.
5. **Help with the other device, too.** Begun with the [first tips](../base/README.md#tips-for-the-device). Often the TV is not the problem: the device is
   in a socket that can do less, sends a small picture or has HDR turned off. Say in one
   sentence what would look better, and where to change it.
6. **Write for people who do not know displays.** Each setting says what will look
   different. The first page has the few that matter, and the others are one step away.
7. **Try it with such people.** They get the TV without an explanation. Watch what they
   still have to change, and where they give up.

### Bluetooth

The optional service supports input devices and a separate **Control
Without Wi-Fi** switch for paired phones. Both start off. First pairing
over Bluetooth, headphones and speakers are later steps.
The [reference TV](handoff.md) received every report from the test mouse.
The [touchpad](phone-api.md#touchpad) worked over both links with one
request at a time. Keep that limit. The longest gap between displayed
positions was under 100 ms on each link.

| What could connect | What it is good for |
| --- | --- |
| Headphones and speakers | Listening without disturbing others |
| Keyboard, mouse and gamepad | Typing and playing in apps that accept them |
| Lumo Remote on a phone | Control without a network, and pairing the first phone |
| A remote control | People who have no phone at hand |

The [virtual radio](bluetooth.md) models a phone, keyboard, mouse and
gamepad. Compatibility with physical accessories still needs checking.
The USB receiver exposes a keyboard and pointer through Linux input
devices. Both routes share keys, pointer and wheel in Lumo. Only a
foreground app that accepts controller events gets them.

1. **Guest first.** Check pairing, bonds across restart, sleep and loss of
   contact, several links, malformed reports, processor time and coexistence
   with Player and Cast. Ship the optional service switched off in a normal
   update. When off it must exit and leave the interface free.
2. **First radio check complete.** The controller answered seven reads
   and the passive listening check is complete. For live checks use
   Ethernet, monitor Wi-Fi and stop on any loss of Wi-Fi or radio service.
   Keep nearby names and addresses out of the records.
3. **One computer for testing.** After rehearsal, check for zero nearby
   devices, one with the test computer advertising, zero again when it
   stops and one when it restarts. Stop if any count differs. Remove the
   test bond and check the computer's pairings after every role. Only
   the owner pairs personal devices and enters codes. Leave Bluetooth off.
   Never reset the USB device, load Bluetooth kernel modules, run
   stock programs including `btdl_sigma` or write to radio memory.

### Desktop mode

An optional desktop could open from Lumo Hub like an app. It would start
uninstalled and disabled. The TV itself would run a window manager, file
manager, text editor, unprivileged terminal and picture viewer. Lumo Web
Engine (WPE WebKit) would be the browser.
It should suit light work. Heavy pages will be slow. Video stays in Lumo Player.

The TV has four Cortex-A9 cores at 800 MHz, about 1.2 GB of memory and no swap.
With Cast running, one measurement left 610 MB free. The data partition holds
2 GB. Programs and files could live on a USB drive, with the desktop system
in one compressed file on the TV. The Mali-400 supports OpenGL ES 2.0 but
reading pictures back from it is slow. The kernel is Linux 3.10.

The guest uses labwc on Wayland with LXQt components from Alpine Linux
for ARMv7. Use 720p for responsive dragging and offer 1080p for reading.
The kernel recognizes the Logi Bolt receiver as a keyboard and mouse.
Plan for Bluetooth input and for a touchpad and keyboard in Lumo Remote.

Keep Home in a preallocated, journaled ext4 image. Aim for 512 MiB and
reserve at least 256 MiB for the TV. Check the image when opening the
desktop. Measure launch time, memory with three browser tabs, sound delay
through Base and the cost of putting a frame on the TV layer.

Use a separate account without root and with its own network rules. Keep TV
settings, keys, Player sign-ins and other programs private. Home and
Quick Start standby should suspend the session. Ask about unsaved changes
before an update or Eco Mode shuts it down. Lumo Remote must always be
able to leave it. The desktop remains an emulator study.

### Languages

**Later. Begun, and paused on December 27, 2026, until Lumo TV runs smoothly.**
The source can show the menu in English, Spanish and French. Every text and its
translations are in `line/words/menu.txt`, and a text without one stays in
English. Phones, assistants and the logs always get English. Still missing are
the tests of Lumo Hub, a run in the emulator, a look on the TV, and people who
speak these languages to read the texts.

### Themes and skins

**Planned as one of the last steps. Nothing is built.** People should be able
to make skins that give Lumo TV any look they like, and to share them. The
work starts once the menu, the settings and their words are finished.

| Part | What a skin can change |
| --- | --- |
| Menu | Its size, its shape, its place on the screen and the order of its pages |
| Words | The language, and the wording of every text |
| Settings and options | Which ones are shown and which are hidden |
| Look | Artwork, icons, colors, fonts and motion |

1. **Make Lumo's own look the first skin.** Then everything that Lumo can draw
   is open to every other skin, too.
2. **Keep programs out of it.** A skin is a folder of text files and pictures.
   It cannot run anything, use the network or reach the TV's chips, so trying
   somebody else's skin is safe.
3. **Never lose control of the TV.** Check a skin before it is used, and go
   back to Lumo's own look if a part is missing, damaged or too large. One
   fixed way back works with the remote and with the buttons on the TV, even
   if the skin shows nothing at all.
4. **Hide a setting without changing it.** It keeps its value, and a phone can
   still read and change it. Lumo Remote works the same with every skin.
5. **Make sharing easy.** Describe the format, offer a skin to start from and
   show the result on a computer without a TV. A skin that this project offers
   has only artwork and words that its author may share, and
   [nothing of VIZIO's](../AGENTS.md#our-own-work).

Skins are extras. Without any, the TV has Lumo's own look.

### Calibrating the screen

**Planned as an app on Lumo TV and a part of Lumo Remote. The method worked on one
TV, and neither app is built.** The TV shows test pictures, a phone's camera measures
them, and Lumo corrects the grays and the sharpness. The person compares before and after
and decides. [How it works, what it found and what is open](calibration.md).

### Help for an older screen

**Planned for much later. Nothing is built.** An LED screen changes over the
years. It gets dimmer, its white drifts, and some places become brighter,
darker or browner than the rest. Lumo TV should make up for a part of that.
The work starts once the picture itself is finished, HDR included.

| What age does | What Lumo can try | What remains |
| --- | --- | --- |
| The lamps get dimmer | Count how long and how brightly they were on, and turn them up slowly | Lamps that are at their limit already |
| Dark and bright pictures look flatter | Adapt the brightness steps, and dim the lamps behind dark areas | The contrast of the panel itself |
| White gets warmer or cooler | Correct red, green and blue, for dark and for bright shades | Light that the lamps no longer give |
| Spots, strips or corners stand out | A fine mask over the whole picture that darkens the brighter places | The darkest place sets the limit, so an even screen is a little dimmer |
| Light leaks through in dark scenes | Dim the lamps behind that place | A mask cannot be darker than black |

1. **Find the spots without special tools.** The TV shows plain gray and white
   pictures, and the person evens out one place after the other with the
   remote. A phone's camera can [make a map of them](calibration.md#the-test) in
   less than a minute. A color meter can help and is never required.
2. **Show the difference.** One key switches between with and without the
   correction. Its strength can be chosen, because a perfectly even screen can
   cost more brightness than somebody wants.
3. **Do not wear the TV out.** The lamps stay within the limits that they have
   today. Lumo draws the mask itself and writes nothing into the memory of the
   picture chips, so without Lumo the screen is as before.
4. **Keep the values on their TV.** Every screen ages in its own way. A mask
   and its measurements never go into a download, and a reset removes them.
5. **Test it on real hardware first.** A mask must not delay games, and it has
   to fit in 4K, at 120 Hz and in HDR. The emulator has no aging screen, so it
   can only show that the mask is drawn in the right place.

This is an extra. A spot can also be a fault, such as a dead lamp or pressure
on the panel. Lumo can hide it, but not repair it.

### Running the processor faster

**Planned for later. Nothing is built or tried.** The work starts once Lumo TV
runs well at the speed that the TV has today.

The processor runs at 800 MHz. The signed first stage of the start sets that,
and the original software never changed it. The kernel names 1,400 MHz as well,
but that is the last line of a general table for this family of chips. It says
nothing about this TV.

1. **Find out what it would help.** It can speed up what the processor does
   itself, such as web pages and the start of an app. The video decoder, the
   graphics chip and the memory have speeds of their own.
2. **Find the limits first.** Nobody knows yet whether the chip accepts more,
   what voltage it gets and how hot it becomes in the closed case. Find a way
   to read its temperature before the first trial.
3. **Leave the start alone.** The first stage is signed and stays as it is. It
   sets 800 MHz at every start, so a restart should bring the normal speed back.
4. **Go in small steps on one TV.** Each step is the owner's decision. Compare
   pictures, heat and errors with the normal speed over hours.
5. **Keep it optional.** It is off until somebody turns it on, and Lumo TV has
   to work well without it.

## Hardware that Lumo does not use yet

[The TV's hardware](hardware.md) lists every part of the TV and what Lumo makes
of it. The owner wants all of it put to use. Take the next step from its list
[what helps most](hardware.md#what-helps-most-in-this-order), and correct the page
when something was tried on a TV.

## Limits to check again

On December 27, 2026, the rule against the chip's video decoder turned out to be
wrong. It rested on one failure that nobody had confirmed. An audit of all notes
found the limits below that also rest on a single try, a guess or no reason.
None of them is proven wrong until its check is done. A new limit has to say what
was tried, how often, and what would lift it.

| Limit today | What it holds back | Why it is in doubt | State |
| --- | --- | --- | --- |
| Cast offers phones only H.264, with AAC, MP3 or PCM sound | 4K, HDR and VP9 movies, Dolby sound | Comes from the software decoder. The chip plays HEVC in 4K | HEVC 4K60 HDR10 was filmed. See the [format evidence](hardware.md#the-video-decoder) for VP9 and VP8. VP9 10-bit is unsupported. Multichannel audio needs listening tests. |
| Protected Cast video | Streaming services over Cast | A public test licence and a subscriber licence have different requirements | The [silent public film](changes/cast.md#first-licensed-test-film) reached 969 pictures shown and zero omitted at stop. [Subscriber tests](issues.md) remain open. |
| No video or sound in web apps | Films in Litefin and Immich | One try with software decoding | Being built |
| No Dolby Vision | Devices send HDR10 instead | No try is recorded | HDMI and 4K24 Cast were filmed. Internal playback above 30 gives a split or frozen picture. Initial brightness and post-seek flashes remain open. |
| No HDR on HDMI-5 | HDR from a PC | The converter accepts it when told by hand | Unverified. Wide color metadata alone does not demonstrate HDR. Check actual input signaling and compare a known test picture with HDR off and on. |
| HDMI devices are never promised surround sound | Dolby and DTS from players and consoles | One try that looked in the wrong place | **A precaution, not a limit of the TV.** Its original promised both Dolby formats on every socket. In a silent test on the TV with harmless pieces at HDMI-5, Lumo had shut all outputs 11 to 17 ms after the change, 12 of 12 times. The sockets now [promise what somebody has chosen](../base/README.md#surround-sound), and the TV asks whether it can be heard. That works in the emulator. Next: put it on the TV, then a film with somebody listening |
| HDMI begins with a card for 300 MHz and 8 bits, HDMI-2 to 5 stop at 375 MHz | 4K at 60 in HDR until somebody turns on Full UHD Color | No measurement | **Three answers, all by reading.** The 8 bits are **not needed**: a cable only feels the clock, and the TV's original promised 10 and 12 bits with the same 300 MHz on every socket. The 300 MHz are a precaution for old cables, not a limit of the TV. What a new TV starts with is the owner's decision. The 375 MHz are what the original gave HDMI-2 to 5, and enough for 4K at 60 in HDR, only not with all colors. The owner chose on December 27, 2026: every socket starts with Full UHD Color, and Lumo turns it off by itself if a device sends and no picture comes. A choice made by hand always wins. Built, in its last checks in the emulator |
| Dolby Digital Plus conversion on optical | Surround sound on older receivers | Experimental only | The current build selects stereo. A slow guest converted 272 pieces with suitable metadata. Losing it during playback could silence the output. Keep conversion disabled pending midstream tests and listening on hardware. |
| Cast pages have 30 pictures per second | Smooth controls and pages | The receiver's own default | **Not real.** They move at 59.5 to 59.9 on the TV |
| The menu moves through the GPU only with an HDMI signal | A smooth menu without a source, over Hub and Cast | Timing in the emulator | After the menu's new timing |
| Lumo Remote turns Game Low Latency on for Computer and saved modes | Less judder, blur and noise | Seen only with the original software | Being checked |
| Lumo Remote casts pages at 720p, 30 pictures and 3 Mbit/s | Sharp and smooth pages | No reason written | Being checked |
| Web pages use neither the GPU nor compiled JavaScript | Faster pages | One library that did not load, and no measurement | **Two answers.** Compiled JavaScript: **real**. WebKit has none for 32-bit processors. The GPU: the reason was **wrong**. The library lacks a marker in its header, and with it a copy loaded on a PC. What is really missing is a [window for WebKit](web-engine-plan.md#why-a-gpu-port-is-separate-work), and the page's process would need access to the GPU, which is a question of safety. Scrolling and fading already use the GPU through a process of their own. Found on the way: WebKit's own cache is off, so posters are loaded again each time. Next: turn that cache on and compare |
| The clock of Cast cannot be tuned | Other playback speeds, finer sync | The chip's clock has a speed setting | **The chip's clock can, but that does not help**, by reading. Its steps of 0.1 percent are too coarse to stay together with another speaker, and they do not reach the sound that Lumo plays. Other speeds are refused by Lumo's own player, not by the chip. They need sound that is stretched before it goes to the chip, and new times for the pictures. The TV's original offered neither. Next: build that in the player, then 1.5 times in the emulator |
| Apps cannot stay open | A quick way back to an app | Never tried | **Not a limit of the TV**, by reading. There is room for the last app, see [Keep apps open](#keep-apps-open). Lumo ends the whole browser each time somebody leaves an app, because it was built that way. WebKit can be told that a page is hidden, and Linux can stop its programs. Whether an app goes on cleanly after such a stop has not been tried. Next: stop and continue a web app on the TV, without picture and sound |
| The radio lacks protected management packets | Wi-Fi networks that require them | Its own driver and firmware name them | **Wrong as written.** By reading, the radio's firmware and its driver both have them. `lumo-net` now sets them up for a network that requires them, with either of the two proofs that WPA2 has for this. Networks that only offer them are joined as before. In a virtual machine with a real access point (`hostapd` 2.12) the program before this refused such a network, and this one joined it with both proofs, followed three changes of the keys and accepted a signed goodbye to everybody. If the TV's driver does not name the needed kind of key, the network stays one that cannot be used. WPA3 alone stays out of reach, the driver does not know its way to agree on a key. Next: a test network that requires the protection, on the TV. The emulator's radio cannot answer this |
| One program cannot use a page of another as a picture for the graphics chip | Controls over a movie without a slow copy | One of two ways was tried | **No longer in the way.** The first way is closed, the driver refuses it each time (68 tries). The second worked in the emulator (108 of 108 pictures) and has not been tried on a TV. Cast needs neither since December 27, because the chip shows the movie below the page. Come back to it only for a movie that the chip cannot play, or if Lumo has to blend pages of two programs itself |
| The delay between sound and picture | Exact lip sync | Measured only in the emulator | Needs sound on the TV, so the owner decides when |

**Well supported, no need to test again:** reading finished pictures back from the
graphics chip is slow, software decoding is too slow above 720p30, the TV has no
DTS decoder, and mapping the decoder's buffers through the cache risks a restart.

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
