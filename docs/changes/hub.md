# Lumo Hub on the replacement base

**December 26, 2026 · M60-D1 · Emulator and host tests only**

This record covers the standalone Hub build. The subsequent
[Web Engine release](web.md) includes Watch and the two online trials.

The [optional app](../../hub/README.md) adds a full-screen input named
**Lumo Hub**. [Watch](../roadmap.md#lumo-hub) is the selected layout.
The current build uses the retained input and editable favorites.
Sample titles, progress and future sources belong to the design study.

## Release for a TV already running Lumo

The [private update](../alone.md#preparing-an-update-with-lumo-hub)
starts from the saved Lumo-only release. The candidate uses the source of
`4a7f081` plus Hub and its packaging changes. Separate work on the Cast
receiver and changes to the permissions of paired assistants were left
out of this build. A source patch and the starting commit accompany the
private archive on the development computer. The release identifiers
and owner-specific files stay there.

| Program | SHA-256 prefix of the candidate | Purpose |
| --- | --- | --- |
| `lumo-base` | `12659d24516d7353` | Display Watch, handle the keys and supervise the extra |
| `lumo-phone` | `0bedf94dd2a89a71` | Offer the new source and confirm selection after the first frame |
| `lumo-start` | `4bc54c87570f58b6` | Recognize the Hub library during the data inventory |
| `lumo-hub` | `996caad5bf742d2a` | Supply the pages, favorites, store and local app sessions |

Two ARMv7 builds using the locked Rust 1.99.1 toolchain agreed. Applying
the saved changes to a fresh copy reproduced all 5,754,880 bytes of
the update and the same receipt. The release adds the Hub executable
and three offers. The only other changed entries are the first three
programs above and the version file. The login programs, network
program, keys, radio files and permissions were unchanged. The normal
base build still had 19 archive entries including directories, with no
Hub program or catalog.

The [package test](../../hub/tests/release.sh) uses simulated owner files
and a local command recorder. It checked directory and file permissions,
repeated builds, an update of a previous Hub package and the exact bytes
sent. Different owner files, mismatched starting versions, a pending update
and a modified archive were all refused before transfer.

The isolated source passed 916 base tests with one documentation example
ignored, 31 Hub tests, 747 Lumo Remote checks and the 32-frame ARMv7
comparison. The separate process permissions, client integration and
Home Assistant Core 2026.12.3 checks also passed.

### Update rehearsal on an isolated M60-D1

Could the prepared folder update the existing system in one restart,
retain pairing, add one input and give the HDMI picture back unchanged?
We used a disposable SX7A guest at `19c71d2` on an isolated network,
with the saved release, test data and a new lab login key. The locked
ranges matched the reference. A virtual phone paired through the
on-screen PIN and found the five HDMI inputs before the update.

The normal `update FOLDER` command sent the reviewed archive and
restarted the guest once. Two complete runs took 69.6 and 69.4 seconds
on the host from command start to completion. The new version was
active with no update waiting. One release remained. A new login
worked, the same phone still controlled the TV and the input list
added only Lumo Hub. The guest's executable mappings confirmed that
the base, network, phone service and Hub were running.

| Test source without audio | Action | Observed result |
| --- | --- | --- |
| HDMI-1 at 1080p60 | Compare before and after updating. Select Hub on the phone, press OK, then enter through Inputs and leave an app with Exit. | The test chart matched byte for byte after each return. |
| HDMI-5 at 1080p120 | Open with Home, inspect Details, go back and choose Return. | Both pages showed HDMI-5 at 120 Hz. The chart matched. |
| HDMI-1 at 4K60 | Open with Home and leave with Exit. | Watch showed HDMI-1 at 4K 60. The chart matched. |

The captured App Store offered Lantern Bay, Quick Count and Scoreboard.
We installed Scoreboard, opened it and scored one point for each team.
Home also opened Watch with the Home Assistant guide one shortcut away.
The read-only inventory found zero unclaimed entries. Only `library.json`
was present in Hub's private data with Scoreboard installed. We discarded
the guest and verified the reference was unchanged.

## Watch over HDMI

**What changed.** Watch replaces the initial Favorites grid. Can it keep
the first OK on the retained input, even with an empty shelf or no signal,
and still reach the store, the setup guide and every visible socket?
Any retune on Return, unexpected device command, changed library on entry
or failure to release the picture would fail the comparison.

The control and candidate used separate disposable copies of the same
SX7A reference at `19c71d2` and the same three local offers. The only
product change was the first page, its remote navigation and its rendering.
The base and Hub use a private page name for it and were built together.
Use a matching pair in the lab. The phone source stays `lumohub`.

| Guest observation | Earlier Favorites grid | First Watch build |
| --- | ---: | ---: |
| Base bytes and SHA-256 prefix | 1,757,632 · `698f820d9b58a09c` | 1,770,224 · `d38f31316e61f9e7` |
| Hub bytes and SHA-256 prefix | 551,464 · `0e3723f6fa59300d` | 551,960 · `82f7dbf24acd129e` |
| OK to displayed page, one host sample | 362 ms | 452 ms |
| Base resident memory before opening | 11,452 KiB | 11,496 KiB |
| Base resident memory with the first page visible | 26,652 KiB | 28,560 KiB |
| Hub resident memory with the first page visible | 336 KiB | 332 KiB |
| Hub CPU ticks and voluntary switches during four host seconds at rest | 0 and 0 | 0 and 0 |

These are Linux guest process readings. The host timing includes the
emulator, serial command and 90 ms polling interval. The samples differ by
one poll. They cannot predict physical latency. The base draws the artwork.
Its extra resident memory in this sample was about 1.9 MiB with Hub visible.

1. Feed a simulated 1080p60 chart without audio into HDMI-1. Press Input,
   Up and OK. Watch opens with Return focused. Open Details, back out to
   Details, then select the App Store. Install Scoreboard and give each
   side a point. Exit restored the original HDMI readback and chart.
2. Open the Home Assistant guide. Across the two runs the store, score
   and guide captures matched. Open Hub again by its own input and press
   OK. Watch returned the same chart in the first capture after 600 ms.
   The grid had briefly shown the input label. Its picture matched after
   the label expired.
3. Turn off Hub with the independent System switch. Both guests withdrew
   the source, stopped the process and restored the captured picture.
   Turn it on again and remove Scoreboard through its confirmation. There
   was no library or staging file left. HDMI-5 had no picture. Watch showed
   that status, and Back returned to HDMI-5. Selecting HDMI-1 again restored
   the starting chart. Each guest card was discarded and the reference
   image verified after each run.

The [virtual remote checks](../../hub/tests/television.rs) also exercise
zero to four saved pins, hidden sockets, late frames and malformed Watch
replies. A signal change kept focus and changed fewer than 80,000 pixels
on the 2,073,600-pixel canvas. The resulting picture matched a fresh draw.
The base keeps owner labels out of the request to Hub.

### Sharing the landscape drawing

The next change split only the landscape's visible rows among the
[existing drawing workers](../../base/src/crew.rs). They write directly to
the [canvas](../../base/src/canvas.rs). Small changes such as a focus ring
stay on the calling thread. No artwork file, additional framebuffer or
idle timer was added.

Three runs per build of the [headless review](../../hub/examples/review.rs)
used the base's release optimization level of 3. The medians below cover
the draw call alone, excluding the display driver, socket and input
transport. All 28 full-resolution frames matched across both versions
and both architectures in each run.

| Median rendering time | One thread | Shared landscape |
| --- | ---: | ---: |
| First Watch frame on the host | 12.63 ms | 8.79 ms |
| First Watch frame under ARMv7 user emulation | 58.32 ms | 48.32 ms |
| Return from a sheet to Watch under ARMv7 user emulation | 43.58 ms | 34.18 ms |
| Move between two favorites under ARMv7 user emulation | 3.96 ms | 3.92 ms |

We repeated the HDMI-1 guest sequence with the same 551,968-byte Hub
(`1307a9acd693d108`) on two fresh cards. The base went from 1,769,072 bytes
(`3441d577fd0e2032`) to 1,770,752 bytes (`5eb1ea9095c59203`). The captures
matched. With Watch open the base reported 13 threads in both runs and
28,708 and 28,576 KiB resident respectively. Hub used one thread and
332 KiB each time. The external stop and removal checks passed again.
Each run ended with a clean library and an unchanged reference image.

### Text over the illustration

The next comparison changed the light behind the input label and added
shade behind two-line favorites. A long input name now fits to the left
of the bright ridge. The [contrast test](../../base/src/view/hub/watch/art.rs)
measures the lightest background pixel in each text area before drawing
the letters. We checked the same areas in both illustrations against the
menu target of 4.5 to 1.

| Text area | Earlier artwork | Updated artwork |
| --- | ---: | ---: |
| Input label beside the clock | 3.04 to 1 | 4.94 to 1 |
| Name on a two-line HDMI favorite | 2.65 to 1 | 5.89 to 1 |

Two fresh SX7A guests used the same 551,960-byte Hub (`0e872fc7fd4df80a`).
The base went from 1,770,768 bytes (`9241863ffcdf07e0`) to 1,770,736
bytes (`8c9af39a08d57006`). After the HDMI-1 sequence above, we set a
24-character input name, pinned it fourth, focused the card and restored
defaults. Watch showed both lines and the socket number. The captures of
the store, game, setup guide and restored HDMI chart matched across builds.
Clearing the name, removing the app and resetting favorites left the
original input selected and no saved library. Turning off Hub stopped its
process. Both cards were discarded and the reference checksum matched.

## Sixty pictures per second

The owner's goal is a picture for every refresh of the panel, one every
16.7 ms, in Hub and in the menu. On December 27 nothing in Hub moved. Each
key gave a single new picture, and Watch was worked out again on every
visit: about 50 ms for the landscape and 24 ms for each of three cards.

The processor cannot draw a page that often. Only writing a whole screen
takes 26 ms. So a page is written once, into the frame beside the one on the
screen, from the edge that comes in first. Then the [layer begins at another
row](../../base/src/slide.rs) with each refresh, which writes no pixel at
all. The landscape, the cards and the buttons are [finished
pictures](../../base/src/view/hub/picture.rs). On a page, only the [bar of
the focus](../../base/src/view/hub/watch/bar.rs) and a few words are drawn
again.

### On the M60-D1

HDMI-5 supplied 1080p. The same keys were sent to both releases, and the
base's own counters were read between them. Each time counts from the key.

| Action | `3d063de822b2`, a single picture | `0f4e97db91b3`, complete |
| --- | ---: | ---: |
| Open Watch | after 243 to 288 ms | after 299 to 366 ms |
| Open a page | after 47 to 74 ms | after 270 to 286 ms |
| Back to Watch | after 201 to 233 ms | after 292 to 325 ms |
| Close | after 48 to 71 ms | after 257 to 276 ms |
| Move the focus on Watch | after 7 to 45 ms | after 264 to 283 ms, begins after 6 to 25 ms |

All 20 page changes and all 17 moves of the focus on Watch had 15 of 15
steps with one refresh, and none was late. A film of the screen shows two
openings and a closing without a disturbance. The edge of the page is within
10 rows of its calculated place.

Three things were not at the goal in that release:

* 19 of 20 moves in a list had 13 steps with one refresh and a pause of one
  refresh between the bar and the words.
* The other one, from the last row to the title, had seven steps with two
  refreshes and two late pictures. The cause is not known. The same step is
  cheap on the processor of the TV without the screen.
* Opening the menu over Hub gave 7 pictures instead of 11. The page shone
  through the panel a little, so the base drew it again below the panel for
  every picture.

### The menu over Hub

The next release puts a [flat ground](../../base/src/view/menu.rs) in the
color of the glass between the page and the menu. The copies of finished
pictures keep their flat parts, which cost nearly nothing. Exit takes the
menu and Hub away together. The words beside a list begin when the bar
stands still.

Both versions ran on the processor of the TV in the same minutes, with the
frames in ordinary memory instead of the screen. The table has the average
time to draw and write one picture of a movement.

| Movement | `2bc8219717f0` | `574658ff6b45` |
| --- | ---: | ---: |
| Menu over Watch | 18.6 ms | 11.5 ms |
| A page deeper in that menu | 27.5 ms | 11.6 ms |
| Menu over a list | 17.9 ms | 11.7 ms |
| Choice of the input over Watch | 15.0 ms | 13.3 ms |
| Choice of the input over a list | 17.5 ms | 10.5 ms |
| The menu without Hub, as a control | 11.9 ms | 12.2 ms |

In the guest, 60 of 66 pictures at rest are the same in every pixel as
before. The other six have the menu over Hub and differ only below its
panel. All 26 pictures in the middle of a slide consist of exactly the old
and the new page. The update, the way back and a Chromecast video passed.

**On the TV's own screen**, December 27, 2026, 23:46 UTC, release
`158d69edbd7f` with this change in it: 57 movements with 728 pictures, HDMI-5
behind them. 724 of 726 steps took one refresh. Two took two, one when Back
closed a page of the menu over Watch and one when it closed that menu.

| Movement | Steps of one refresh | Drawing per picture |
| --- | ---: | ---: |
| Hub: opening, pages, focus, an app, closing | 343 of 343 | 1.4 ms |
| Favorites, over both ends of the list | 162 of 162 | 2.1 ms |
| Choice of the input over Watch | 72 of 72 | 3.2 ms |
| The menu over Watch and its pages | 107 of 109 | 4.6 ms |
| The menu and the choice of the input over Apps | 40 of 40 | 4.0 ms |

The step from the last row to the title no longer pauses.

That trial included its predecessor under `rollback`. Current updates
use [one fixed fallback](../alone.md#one-update-for-the-ready-changes).

## Earlier guest baseline with the Favorites grid

**Question.** Can an extra own a full-screen selection, install and run
small TV apps, and give the HDMI picture back even when stopped by the
base? A reported selection without an acknowledged frame, a changed
HDMI input or a surviving process after an external stop would fail
the comparison.

* The control and candidate used the same ARMv7 release of the base,
  cross-compiled with the locked Rust 1.99.1 toolchain. The comparison
  used the headless SX7A emulator at `19c71d2` and separate disposable
  copies of its reference card. Each began with a cleared system, Cast,
  cache and data area. The protected ranges were checked before boot.
* Both guests used the same development starter, observation program
  and local command client. The guest had no network or phone service.
  Tests of those services used a separate isolated environment below.
* The single difference was the optional Hub program and its reviewed
  [test catalog](../../hub/catalog). The catalog is supplied independently.
  No app was installed at first boot. Each run ended by stopping the
  guest, deleting that card and verifying the reference image again.
* The control offered only HDMI-1 through HDMI-5. Home opened the input
  cards. Selection of HDMI-2 and an independent return to HDMI-1 both
  worked. No Hub program, app data or catalog was needed.

### Candidate and undo

1. Supply a virtual 1920 × 1080 progressive chart at 60 Hz over HDMI-1.
   The base reported 1080p 60 with no sound. Start at the chart, press
   Input, Up and OK, and wait for the displayed Favorites page. The
   selected source was `lumohub` and the retained socket was HDMI-1.
   Open Signal info. Back returned to its previous position.
2. Open the store, install Scoreboard, start it and add a point to each
   side. Exit restored the original HDMI readback and the same captured
   picture. Open Home Assistant and inspect its setup steps.
3. While Hub is active, turn it off through the base's independent System
   switch. The source disappeared, the process ended and the picture
   matched the original. Turn it on again. Scoreboard was still installed.
   Remove it through its separate confirmation.
4. Install and play Quick Count and Lantern Bay separately. The quiz
   reached 5 out of 5. The story reached the third ending. Remove each,
   edit a favorite and use Restore defaults. The app data directory
   contained no library or staging file. The HDMI chart was unchanged.
5. Select HDMI-5 independently while Hub is open. Reopen Hub with Home,
   use Signal info and return. The retained source was HDMI-5. Turn Hub
   off from outside the app. Home again opened the ordinary HDMI cards
   and no Hub process remained.

The captured pictures in this check are 768 pixels wide. Equality refers
to those captures. The full-resolution comparison below covers the UI
renderer. This chart cannot establish audio continuity, HDCP behavior
or the performance of a real input.

Stopping the extra preserves the owner's installed apps and settings.
An uninstall must account for the optional executable, the independent
catalog, the private settings and the runtime directory. The base's
ordinary package includes none of them. No second system or on-TV
backup was added. This test covers a running app and its independent
stop, with no claim about device recovery.

## Cost of drawing the same screens

The first comparison used a 1,753,384-byte base
(`a0e7b8a9db31834e`) and a 551,424-byte Hub (`a30f1a486a16bbbe`).
These and the identifiers below are SHA-256 prefixes of the built files.

A second change affected only which parts of the TV canvas are repainted.
The control marked the entire screen when a changed score gave the
app a different page address. The candidate compares the visible
Settings rows, headings, symbol, description and help. The same 25
[scripted frames](../../hub/examples/review.rs) produced identical
1920 × 1080 pixels before and after. The following counts come from
the canvas's per-row changed ranges. They measure pixels marked for
update, independently of elapsed time.

| Operation | Control | After the change |
| --- | ---: | ---: |
| First full-screen Favorites frame | 2,073,600 | 2,073,600 |
| Move from the first to the second favorite | 549,264 | 549,264 |
| Move from Lantern Bay to Quick Count | 1,651,968 | 654,488 |
| Add a point to Blue | 2,073,600 | 315,312 |
| Move from Blue to Gold | 1,651,968 | 108,192 |
| Draw the same settled screen again | 0 | 0 |

The [separate redraw test](../../hub/tests/television.rs) compares each
successive frame with a fresh full draw. It includes two-digit counters,
correction, reset, the scrolling editor, the back arrow and the setup
guide. A different pixel or further drawing at rest fails the test.

## Guest run after the redraw change

The redraw change added 3,064 bytes to the base executable. The final
1,756,448-byte base (`30e45e8c7a81c74a`) and the same Hub program passed
the control and candidate sequence again. Both guest runs ended awake
without a reported error. The locked toolchain produced the same bytes
on independent builds. The standard system archive had 19 entries
including directories, with no Hub program, library or local offers.

The values below come from the **Hub process alone** in the second
candidate. Resident memory and peak resident memory are Linux guest
readings in KiB. The media plane, existing TV renderer, other base
processes and host emulator are outside these figures. The readings
are cumulative for each running process. Hub was restarted between
Scoreboard and Quick Count.

| Sample | Resident KiB | Peak KiB | Host time from OK to first ready read |
| --- | ---: | ---: | ---: |
| Favorites | 336 | 340 | 363 ms |
| Scoreboard after two points | 340 | 356 | 181 ms |
| Quick Count at the results | 344 | 356 | 181 ms |
| Lantern Bay at the third ending | 348 | 360 | 181 ms |

Each timing is a single observation of opening the page or app, taken
before exercising it. It includes the host, guest, serial command path,
and polling at 90 ms intervals. These are not physical response times.
With Favorites at rest for four host seconds, Hub had one thread. CPU
ticks stayed at 4 and voluntary context switches at 17. This does not
measure whole-TV idle power or establish sustained playback performance.

## A full App Store

The [capacity test](../../hub/tests/support/capacity.rs) generates
12 synthetic offers. Each has a 22-character ID, 32 reachable screens,
four choices per screen and exactly 16,384 bytes of compact app data.
These test files are absent from the playable catalog and TV packages.

In the [host test](../../hub/tests/television.rs), the virtual remote
installed all 12. On restart with 12 entirely different offers, the
store listed all 24 rows and asked to make room before installing
another app. The twelfth installed app still opened and counted a point.
After 12 removals the private directory was empty and Exit returned to
HDMI-1.

### ARM guest at capacity

The question for the guest was whether the last app would still open
after stopping Hub independently, with no lost installs or blocked
return to HDMI. Two fresh guests used the redraw builds above and
the same HDMI-1 chart. The only change to the guest was the supplied
catalog. The control installed Scoreboard from the three playable
offers. The second guest installed the 12 test packages, one at a
time, through App Store. The catalog stayed attached throughout.

| Hub process in the guest | Resident KiB | Peak KiB | Saved library bytes |
| --- | ---: | ---: | ---: |
| Control, first Favorites page | 336 | 340 | 0 |
| Control, Scoreboard after one point | 344 | 356 | 954 |
| Test catalog, first Favorites page | 512 | 568 | 0 |
| After the first install | 536 | 668 | 16,448 |
| After six installs | 672 | 860 | 98,488 |
| After twelve installs | 880 | 1,232 | 196,936 |
| New process, twelfth app open | 688 | 876 | Not sampled |
| After removing all 12 | 560 | 1,180 | 0 |

All twelve installs reached Open in 181–182 ms by the same host
sampling method as above. The interval is too coarse to rank them.
After a stop from System the input went away and the HDMI capture
matched. Turning Hub back on restored all 12 choices in Apps. The
last opened in one 182 ms sample. After one choice, the panel showed
page 2 of 32 with a score of 1. At rest Hub had one thread, with no
additional CPU ticks or voluntary context switches in four host seconds.

The full library comprised 196,608 bytes of app data and 328 bytes of
metadata. The catalog, temporary replacement during writes and filesystem
allocation are separate. Twelve installed packages shared one Hub process.
Only the selected package had a running session.

The remote removed every installed app through a separate confirmation.
Both guests finished with no library or staging file, matching HDMI
captures and no Hub process after the external stop. The reference
image verified unchanged after each guest. This comparison tests the
local app format. It provides no physical timings or video player budget.

## Finding Lumo TV in Home Assistant

The setup guide now identifies the TV by its own network name. It
requires Lumo's Phone Control for pairing. The **Find this TV** step
replaces an instruction to look for a particular integration by name.
The viewer chooses the TV from discovered devices. The existing phone
API, discovery service, remote commands and PIN exchange are unchanged.

The display name stays on the base side of the private Hub connection.
The [remote test](../../hub/tests/television.rs) covers the default
name, a custom name, an unsupported script and a reset. If the TV's
font cannot show the configured name, the guide keeps the generic
subtitle **Control this TV**.

Of the 25 native frames, only the two showing Home Assistant changed.
For those frames and the other 23, the ARMv7 renderer and the host
produced identical pixels. Both entry paths in the interactive review
passed navigation and text checks at seven widths from 320 to 1,920
pixels.

Two fresh SX7A guests compared just the guide change. They used the
same lab starter, no catalog or phone service, and the same 1080p60
HDMI-1 chart. Both pairs were built directly for ARMv7 with Rust
1.99.1 for this comparison, separately from the package runs above.

| Guide | Base build | Hub build | After renaming the TV |
| --- | --- | --- | --- |
| Before | `a0b7057e6237c25c` | `e04a604a0543a7cc` | The guide stayed the same. |
| Find this TV | `4148929a468d75ff` | `96ea37c9db3c45e8` | The subtitle changed from Lumo TV to Front Room. |

Opening the guide from Favorites and TV tools worked in both guests.
Resetting the name restored the initial guide capture. Exit and the
independent System switch both restored the original HDMI capture.
The switch also stopped Hub. Both disposable cards were discarded and
the reference verified after each trial. These guests correctly showed
Phone Control as missing. The pairing check used separate services.

In the [isolated Core test](../../hub/tests/core.py), the setup form
itself supplied the discovered name and address. Core found **Lumo TV**
and kept that name after pairing. The PIN appeared over the guide and
then cleared. An initial test pressed OK as soon as the service cleared
the PIN. The TV ignored it while the panel was leaving. The test now
waits for the visible guide before continuing to **Select a source**.

## Other checks

| Exercise | What passed |
| --- | --- |
| `make test-hub` | 31 tests across the virtual TV, package reader, installed state, process and stdio MCP. Covers Watch, live signal changes, the pairing guide, late replies, stale frames, loss of a process, timeouts, CEC, pairing, standby, shortcuts, hidden inputs, store operations and the full catalog. |
| `make check-hub-release` | The simulated owner package passed the TV archive reader and the update command sent only the expected bytes to the matching simulated TV. |
| `make check-hub-arm` | All 32 host frames matched the ARMv7 builds pixel for pixel, with no additional draws at rest. They include loss of signal, an accented input name, a fourth favorite and its focus ring. An installed Scoreboard used a 954-byte library including its 890-byte app payload. |
| `make check-hub-rights` | In an isolated namespace, the service dropped to its own unprivileged user with no additional groups or permitted capabilities. The phone user could not traverse its private folders. Scoreboard reopened after detaching the catalog and restarting Hub. Its removal and shutdown left both folders empty. |
| `make build-hub-catalog` | The three compact offers were 2,289, 1,378 and 890 bytes. Repeated exports agreed. A separate export of the [authoring example](../../hub/catalog.md#a-small-example) contained only Round counter, at 324 bytes. A malformed source and a different pre-existing output were both declined. |
| `make check-base-remote` | All 747 tests with Lumo Remote v1.7.0 passed. The phone selected Hub directly with Home assigned to HDMI-5. The saved assignment still worked. Assigning Home to Hub also worked. The selected and return inputs were checked separately. |
| `make check-hub-assistant` | The pinned vizaio 0.7.1 client paired on loopback, selected Hub, used remote keys and returned to HDMI. Turning off Hub withdrew the source. The same pairing worked after turning Hub back on. |
| `make check-hub-core` | Home Assistant Core 2026.12.3 discovered a simulated set by mDNS and paired with a new screen PIN. Its media player and remote selected HDMI-5, opened Hub, entered App Store, went back and exited. The source list followed the independent switch without another pairing. |

The initial export inherited a private directory mode from the build
shell. A separate Hub user could not read that copy. The corrected
export gives the catalog directory mode 0755 and its files 0644. The
installed library stays private at 0600 inside a 0700 directory. The
rights check reproduces the boundary with the actual process.

For the [app test](../../phone/tests/LumoPhoneContractTest.kt), the
paired Android client selected Hub, installed Scoreboard, played a
point, turned the app off and on, removed it and exited to HDMI-5.
An independent reader checked the simulated TV's displayed page and
focus after each remote press. The score action changed the screen
revision. The guest and renderer checks cover the actual score.

Core used a new configuration and a dummy multicast interface inside a
private network namespace. The TV's phone service and Hub were real host
builds with simulated hardware. No household controller or credentials
were involved. The integration makes Home Assistant a remote for the TV.
Displaying household devices on the TV would be a separate feature.

With Watch and the locked time-zone database, `make test-base` reported
918 passing tests and one ignored documentation example. Earlier checks
included 127 passing tests in `make test-home` and 15 Rust and 7 Python
tests in `make test-manager`. The phone rights check, saved-data
reproduction and review, and all 115 host tool tests passed in that run.

## Limits

These results cover Lumo's [local app format](../../hub/catalog.md).
They establish no compatibility with Android packages, web apps, video
services, Cast or a composite input. A local offer is validated for its
format and size. This does not authenticate its publisher.

The Watch-only rehearsal used the saved Lumo release in the guest.
The reference TV later received Hub together with
[Web Engine](web.md), a different release. Keep hardware results
separate from this rehearsal. Follow the current
[board limits and TV testing rule](../board.md#when-a-change-is-allowed).

## Core across the M60 firewall

On December 28, Home Assistant Core 2026.12.3 with vizaio 0.7.1 ran
in a new profile on the other end of the closed M60 guest's virtual
Ethernet cable. This exercises packets arriving on the TV's network
interface. The earlier local Core check shared one host network and
took the loopback path. The guest ran the ARM programs from
`a6404f418535` with a disposable login key. Network settings
reported both filter tables active before and after.

The built-in VIZIO integration discovered the name and address by
multicast. It paired on its first attempt using the number drawn on
the guest panel. Its media player selected HDMI-5 and then Lumo Hub.
Base reported Watch over HDMI-5. Remote commands selected the store,
opened it, went back to Watch and exited to HDMI-5. Core selected
the starting HDMI-1 again and an independent screen read confirmed it.

A fresh login found the same version kept with no pending update.
The reference card matched its original digest. All configuration,
credentials, panel captures and the card copy were discarded. This
run covered neither power nor sound controls. Physical discovery and
control on a home network remain open.

## Recognizing an installed package and its update

The first format describes local screens and choices. It grants no
permissions. In the original store a new catalog could offer a higher
version with the same ID, with no way to tell who made it. Hub now
checks the complete [package](../../hub/catalog.md) against the
definitions built into this Hub. The heading identifies the installed
copy. The Update row identifies the offer separately before approval.
Only a complete match earns the Lumo TV name. This does not establish
the sender of a catalog or validate an outside publisher.

On the host a change to what a button did removed the attribution,
even with the same ID, title and version. A renamed offer showed its
new name, size, version, unverified status and lack of permissions.
The installed copy retained its own label until Update. The first
render cut off the version. With the size moved to the action, the
widest version in the test fit in 572 of 584 pixels at 1920 × 1080.
The catalog and app tools reported the publisher and permissions too.

In the closed M60 guest, `17e3075d138e` started with the same catalog
as `6aa07bd81664`. The paired phone saw Player before installation of
a local app. That guest lacked the helper to read the next page.
To complete the check, the packaged ARM Hub ran on its own with the
packaged catalog and a temporary library. After each action, the
host Base inventory reader and Phone Control serializer read that
library. The list reported complete each time.

| Action | Lantern Bay | Lumo Player |
| --- | --- | --- |
| Before Install | Absent | Enabled |
| Install | Enabled | Enabled |
| Turn off | Disabled | Enabled |
| Turn on | Enabled | Enabled |
| Remove | Absent | Enabled |

A later [Player check](player-install.md#a-conversion-that-ends-cleanly-but-too-soon)
in `61c0752c425d` included the screen reader and the same Hub.
With one paired virtual phone, the lab opened the store from Watch,
selected Lantern Bay and made all four changes through the TV menus.
The five HTTPS reads of `/app/list` matched every row above, each with
`COMPLETE` true. Exit restored HDMI. The real phone already opened
Player. Following all four store changes on that phone remains open.
