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
The Hub at that point still shared the TV's network interfaces.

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

## Installing Base and Player separately

Base `609c95c799f5` recognizes Player's versioned messages,
launch and resume locks, service and movie timing. The file
timing hint applies only to Player. The first installation
kept the existing Web Engine and Cast. The TV returned to
HDMI-5 with no Player installed or signed in. Undo restores
`59cdf33af641`.

In the isolated ARM guest the virtual phone opened Apps before
and after adding Player. After sign-in, the guest selected a
subtitle and started a silent film. Pause at 2.057 seconds
matched Jellyfin's saved position exactly. The first reading
after re-entry and Resume was 2.152 seconds. The film finished,
Back returned to the search result and sign-out worked. Player's
peak virtual size was 6,256 KiB. Removing the app left Apps
available. Both inverses kept the same phone, administrative
access and HDMI-5. The guest used a simulated display clock.

On the M60-D1, `73f6fbab390f` added the ARM program from
`ed6a549a74b1`, its certificate notice and the checksum list
for optional programs. The installed copies matched the package.
One process started as the Player user, with a 64 MiB address
limit and 6,036 KiB peak virtual size at the first reading.
There was no initial sign-in. The TV kept its administrative
access, Cast identity, Web Engine, HDMI-5 and sound settings.
The [inverse](../alone.md#removing-lumo-player) restores
`609c95c799f5` and needs confirmation to remove Player and any
saved sign-in. Physical removal has not been tested.

## Checking a selection before OK

The local owner's `lumo-base focus` read now identifies Watch,
Apps, Player and movie playback. It waits for the current
selection to reach the display. `opens` names the Apps or
Player link or a standard Player action. Library rows use
numbers. Account names, server addresses, titles, code values
and typed text stay off this interface. The keyboard hides
the selection. No remote permission changed.

In the ARM guest the paired remote opened Watch, moved to Apps,
chose Player and opened Server Address. While the keyboard was
visible the reply hid the action and row, including after text
entry. Exit returned to HDMI. A selected page tells us where
the next key will go. A panel recording is still needed to
tell what picture a person sees.

The M60-D1 kept `c10389d46862` over `73f6fbab390f`. Player,
its certificate notice and the optional program inventory matched
the previous package. The real remote reached Apps, the Player
address field and Quick Connect on a temporary local server.
The first recording did not resolve the code, so the visit was
canceled and the TV returned to HDMI-5 with no saved account.
The previous package keeps Player installed.

With recording exposure set for the panel, a later visit reached
[the generated Jellyfin film](../lumo-player.md#native-jellyfin-on-the-m60-d1)
and returned to the same result. The server, login and library
were temporary. No assistant permissions changed.

## The final paused position

On `c10389d46862` [the first pause report](../lumo-player.md#resume-with-the-test-server)
was 7,210 ms and Back saved 7,342 ms. The remote can pause a film
between two clock messages. Player acknowledged the key at the
previous position. A later clock updated its internal position,
but the new time could be missing from the controls and the server
until Stop.

Player now remembers the position it sent at Pause. When the decoder
reports a different held position, Player sends that to the controls
and the server. An intervening moving clock can give the same time
as the final hold. Repeated holds at the same position send no extra
progress. A delayed hold after Play cannot send a paused update.

A controller test reproduced the missing correction at 7,342 ms
before the change. All 15 controller tests passed afterwards.
The two ARM builds agreed. The only changed files in
`bea61c6d1fd9` were Player, the additions inventory and the version.
The ARM guest and Jellyfin 12.4 reported 2,005 ms on pause and
the server saved that same position after Back. The updater
restored all 12 programs and libraries to the previous release.
The guest kept its phone pairing, administrative login and HDMI-5.

The reference TV kept `bea61c6d1fd9` over `c10389d46862`. With
the same [sample server](../lumo-player.md#resume-with-the-test-server),
a silent AAC track and a 24 fps H.264 film, Player sent 7,223 ms,
then corrected it once to 7,334 ms. There were no duplicates
while paused. Back saved 7,334 ms. The difference was zero.
Both client and sample server confirmed sign-out.

The guard again went from zero to one on the first visit with a
movie after restart. It stayed at one on HDMI-5 with no matching
kernel error. The cause is open. Login, receiver identity, Web
Engine, HDMI-5 at 1080p120 SDR, low latency and sound settings
survived. The ordinary rollback retains the earlier Player.
This test did not check the panel, sound or a permanent library.

## Isolating the Hub program

On `bea61c6d1fd9`, Hub and Phone Control both saw the same three
non-loopback devices as the TV. A [single-program update](../../tools/base.sh)
with `PART=hub` built `bf72842a701d` twice from `53e6e0467783`.
Only Hub and the version changed. The catalog, Player, Web Engine
and the receiver stayed in place. The inverse matched the previous
package byte for byte. A headless ARM guest verified all twelve
programs and libraries, a new login, phone pairing and HDMI-5 in
both directions.

The guest and TV each showed just `lo` and the empty `sit0` tunnel
inside Hub. The tunnel counters were zero. There was no local IPv4
address, IPv6 binding or route out of that network. The TV and Phone
Control still saw the same three non-loopback devices. Hub ran under
its own user with no effective capabilities, a peak address space of
764 KiB and both address space limits at 64 MiB. The kernel did not
report the no-new-privileges flag.

In both tests the paired controller opened Watch and Apps, found the
Player entry and returned to HDMI-5. On the TV the existing Phone
Control could select the entry but could not report the current app.
A new login worked. Cast retained its advertised identity, Web Engine
stayed enabled and the TV returned to 1080p120 SDR with low latency on.
Sound settings stayed unchanged. This checks the reported selection
and process state. There was no camera check of the page.

## App shortcuts from a paired remote

A controller can read an app on some versions of Base that cannot
launch it. In the first guest trial on `bf72842a701d`, a new Phone Control
identified HDMI-5 but the Player shortcut returned `FAILURE`.
The guest restored all 12 files, the login and the existing pairing.
That phone-only build stayed off the TV. A regression test reproduced
an unsupported app request. [Phone Control](../../phone/src/launch.rs)
now checks for launch support before sending it.

Base `75804d37d82d` adds the command separately. Base prepares an
enabled, unlocked Apps row and waits for it to be presented. It
reports no foreground app while waiting for confirmation. A key
press, a cover or an expired request cancels the launch. A paired
remote still needs its own permission to send the confirmation.
The media code, Cast launcher and Web Engine receipt were unchanged.

In the ARM guest a local test client prepared the Player row and
confirmed it once. Player opened at Server Address. Back returned
to the Player row in Apps, then Exit returned to HDMI-5.
The guest matched all 12 programs and libraries in both directions.
The admin login worked and pairing survived both updates.

The M60-D1 kept the new Base with its existing Phone Control. The
usual Home → Apps → Player sequence reached an empty Server Address.
Back selected Player in Apps. Exit returned to HDMI-5 in 6.32 s
from the first key, including waits between keys. No sign-in,
playback or change to sound. This checks ordinary navigation after
the change. The external rollback restores `bf72842a701d`.

### Phone Control on the TV

Phone Control `32b464723f99` was built twice from `abfd481864cf`.
The program and the release number were the only changes to
`75804d37d82d`. The guest verified the shortcut over paired HTTPS,
including the private keyboard and the return to the selected
Player link. All twelve programs and libraries matched in both
directions. The original guest pairing and login still worked.

On the M60-D1 the existing PC remote pairing opened Player from
HDMI-5. The first request returned success in 397 ms. A duplicate
took 10 ms and left Server Address selected. These are round trips
to Phone Control, including its display confirmation. There was no
camera measurement of the first visible frame.

| Step | Current app | Namespace |
| --- | --- | --- |
| Start and after Exit | `hdmi5` | 8 |
| First and repeat launch | `lumoplayer` | 3 |
| Server Address keyboard | null | No app identified |
| Back from Player to Apps | `lumohub` | 3 |

No text was entered. Back restored the Player link. The original
HDMI signal, low latency and audio settings returned. The CLI's
read-only MCP server also reported the correct HDMI ID. These
checks used the remote API. No assistant was paired. A signed-in
Web app, an Android handset and the Home Assistant integration
each need a separate check.

### Captions from a paired remote

On the same TV and Phone Control, the [test server](../lumo-player.md#resume-with-the-test-server)
offered one English text track with the silent 24 fps H.264 film.
The caption setting was absent before Play. Player paused at
1,941 ms. With that position held, the switch reported On. Off
took 101 ms to acknowledge, then On took 102 ms. The two replies
matched independent reads. The CC key hid the switch. Back restored
it with the same value, and the paused position stayed at 1,941 ms.
On leaving the film the setting disappeared. The test server received
sign-out, no Player login remained and HDMI-5 and audio returned.

This measures the paired setting and the test server's clock. Cue
placement and the exact moment the text appears still need a panel
check. The guard was zero through account entry and track selection.
It reached one between Play and the first settled pause and stayed
there during the caption changes and return to HDMI. No matching
memory warning or crash was logged. The triggering operation is
still unknown.

## Confirming the active phone prompt

Release `2f4561eaaa97` pairs the new Base with the Phone Control
from `32b464723f99`. When a controller enters a code, Base checks
that the same request is still on a lit screen and clears it in
one operation. Phone Control saves the new pairing only after
confirmation. Two independent builds produced the same Base.
The media code, Cast and the Web Engine payload stayed the same.

Focused checks rejected a different request, a second use, expiry
and a dismissed prompt. With the legacy command an unnumbered
prompt still worked. The local focus report omitted the code.

In the isolated ARM guest, the existing controller dismissed a
second controller's request with Back. Its own app report went
from no app during the prompt back to HDMI-5. A third controller
then requested a fresh prompt and paired with the code shown on
the virtual panel. Both paired controllers reported HDMI-5. The
external undo restored all twelve programs and libraries. The
original guest login, pairing and input survived both updates.

On the M60-D1 the normal updater kept the new release and left
nothing queued. The paired PC remote, a fresh admin login, the
Cast identity, Web Engine and optional Player all checked out.
HDMI-5 returned at 1080p120 SDR with low latency on and the same
audio settings. No new handset was paired on the reference set.
The exact undo package restores `32b464723f99`.

## Signing in from the sofa

The original Player tried a single limited broadcast and waited
one second. A disposable network without a default route reproduced
a failure before Jellyfin even saw it. The new
[local search](../../player/README.md#finding-a-server) asks on the
connected subnet and retries if necessary. A matching HTTPS reply
is eligible without weakening the certificate check on selection.

With the revised setup pages, the isolated server check corrected
a mixed-case Jellyfin Web address, canceled an unapproved code,
found Jellyfin 12.4 in 612 ms, signed in and signed out. The TV's
local network may have different discovery settings or filtering.

The Base layout keeps the two steps visible. A viewer can move down
once to type instead. A second search puts the first answer in focus.
The confirmation code is also drawn in two groups of three in the
large number font. Back on the waiting page cancels the code.
While Player checks for approval, the code page still responds to Back
or Down and OK on Change Server. A delayed answer to the old question
cannot overwrite the cancellation. If approval wins the race, Base asks
for the current page without signing the viewer out. Host checks cover
both a queued request and one that has already left Base. This repair
is later than the installed `6c2cc6636c3c`.

A focused host check verified that status reads hide the code
and address. Five sample screens were checked at 1920 × 1080 in
the host renderer. Physical setup and readability are still open.

### When Jellyfin advertises a different host

The first search would discard an answer with a hostname or an
address inside a container. The [server list](../../player/README.md#finding-a-server)
now offers the numeric sender for review. It keeps the advertised
port, scheme and base path. Direct answers come first and replace
duplicate drafts. A draft leaves the retry in place.

In the isolated lab, Jellyfin 12.4 advertised an unreachable name.
Player offered the local sender in 2.105 s. Submitting that address
reached Quick Connect, then approval opened the library. Sign-out
cleared the session. A loopback check sent a container reply first,
then a matching address on the retry. Only the matching answer got
a one-step action. Neither check used the owner's server.

## Opening Player from Installed apps

On December 29, 2026 UTC the reference TV moved from `2f4561eaaa97`
to `141d1880ebd3` in [one update](../alone.md#one-update-for-the-ready-changes).
The final archive contained the checked changes to Player, Base and
Phone Control. The fixed fallback remains `2f4561eaaa97`.

A paired read on HDMI-5 listed all four installed programs, including
three Web apps. Lumo Player was enabled and unlocked. Every message
was null. On the Android 17 phone, **Shortcuts → Add shortcut →
Installed apps** showed Player with both Open and Pin. A tap on Open
was followed by the TV's presented-app report for `3/lumoplayer`
within 840 ms. The interval includes the phone tool's delay. The check
left the pins alone and returned to 1080p120 SDR on HDMI-5, with the
same latency and sound settings. It did not use the owner's account
to test discovery or playback.

On stock SmartCast, the list requests tested on this model did not
return an inventory. The remote can use app inputs and native apps
observed running on SmartCast. Unconfirmed suggestions have a separate
heading. The stock paths were checked against simulated replies on the
host. The reference TV stayed on Lumo.

## Resume on return to a title

On the M60-D1, Back after the first play of a title left the focus
on [Play from Beginning](../lumo-player.md#resume-with-the-test-server).
The row had kept its ID while its meaning changed. In `769becf40d99`,
the title now prefers Resume when it appears in place of Play.
Down still reaches Play from Beginning. A track choice keeps focus on
the corresponding settings row.

A virtual phone in the closed ARM guest started a silent Jellyfin
movie and paused at 1,885 ms. Back selected Resume. With one OK the
next advancing position was 2,024 ms. Returning to the search left the
same result highlighted. The temporary account signed out and the
guest returned to HDMI. This package includes the previously checked
rear Input dismissal of a pairing code.

The earlier Player guest started the address review with no HTTP
request. Canceling left no saved sign-in. Submitting the suggested
address reached Quick Connect. After approval, two films appeared
behind 64 skipped albums in two requests. Sign-out cleared the session.

One forward package is ready from `141d1880ebd3`. Only Base, Player,
the additions checksum and the release number differ. Both Web
compatibility checks accepted the unchanged receiver and media sources.
The TV has not received this update.

## A larger sequence after playback begins

A film can outgrow the decoder after opening successfully. In the
[ten-second Jellyfin test](../../player/README.md#when-the-picture-changes-during-a-film)
Player withheld the oversized sequence, asked once for conversion and
restored the upright shape on the 4.000 s picture. The display clock
in that test came from a local peer.

The same silent film ran with the real ARM programs in the closed
guest on `258c1e982f72`. A virtual phone opened Player from Apps.
A disposable Jellyfin 12.4 account approved Quick Connect. The
clock was moving at 5,751 ms, beyond the change. Pause held at
5,907 ms. Back returned to Resume, Jellyfin saved 5,907 ms and
Back again returned to the same search row. Sign-out and return to
HDMI-5 passed. The guest cannot establish smooth motion or verify
the physical panel.

A forward update from `141d1880ebd3` now includes the preceding Player
work, the [Cast timing change](cast-portrait.md#measuring-a-new-picture-with-and-without-controls)
and this Player build. Base, Cast and Player match the checked
components. The additions checksum and release version are the only
other differences. The TV still runs `141d1880ebd3`.

## Interrupted films, albums and audiobooks

The earlier film stream closed on a broken conversion. In
`make check-player-interruption`, cutting the first response at
150,000 bytes now prompted one new delivery at the last confirmed
display time. The first replacement picture was at 3.500 s.
Pictures through 11.500 s followed at intervals of 41 or
42 ms. Pause and Stop saved 12 s. This was the Player executable
with a display clock and a disposable Jellyfin 12.4 server.

The previous ARM package `258c1e982f72` could play films. For
albums and books, Base must also accept playback from a list.
The new build combines those pages with posters, music, books,
picture subtitles and the film repair. Base also includes changes
to picture selection, HDMI device activity behind Hub, waking
with a timer or mute, and saving a wrong PIN attempt. Six initial
checks caught the old default for untouched inputs. Including the
reviewed Automatic Mode default fixed all six. The checks also
covered preserving an explicit mode, including Standard.

In a closed ARM guest `1fb045c7428a` opened an album, skipped an
unreadable second song and played the third. The virtual remote
paused it at 591 ms. Back restored Play. The experiment incorrectly
expected the third song. Play was the selected row before the
album started. A separate test now checks the next OK on that row.
In the same visit, cutting the film transfer let playback continue
through 7,965 ms. Jellyfin saved 7,965 ms. The viewer signed out and
HDMI returned. The test reported the row mismatch at the end.

A book added Resume above Play from Beginning after a stop, but
OK still started the book over. The Base fix gives the new Resume
row priority when returning from Play. A choice of an individual
chapter stays on it. In a new guest `4736a8cc1c27`, chapter two
began 310 s into a generated book. Pause at 2,613 ms in that chapter
saved 312,613 ms for the book. Back selected Resume. One OK resumed
chapter two and the first playing status read 2,828 ms. The viewer
signed out and the original HDMI input returned.

One forward package from `141d1880ebd3` contains the updated Base,
Player and the [Cast draw measurements](cast-portrait.md#measuring-a-new-picture-with-and-without-controls).
Only the version and additions checksum also changed. The Web
Engine stayed the same. The fixed fallback remains `2f4561eaaa97`.
No physical TV, picture or sound result for these changes.

## A conversion that ends cleanly but too soon

When the first response closed cleanly at five seconds, Player
treated a longer title as a failed film. A read error could already
request a fresh stream. Now a short conversion or remux can use
that same single retry after Base displays the last picture. Both
the picture end and the display time must fall more than two seconds
short of the known runtime. A direct file, a stalled decoder and
a clean close without a known runtime do not use this retry.

The [isolated check](../../player/README.md) scanned a 20 s film,
then gave Jellyfin only the first five seconds to convert. With
the full source restored at the drain, the new stream started
at 4.999666 s, with a first picture at 5 s. Successive pictures
through 11.5 s were 41 or 42 ms apart.

In the ARM guest, `61c0752c425d` changes only Player and the two
release records from `17e3075d138e`. The first playing status was
240 ms. The lab restored the complete input for a new conversion.
Pause reported 8,038 ms and Jellyfin saved 8,038 ms after Back.
Sign out returned to HDMI. The paired phone then checked [changes
to installed apps](hub.md#recognizing-an-installed-package-and-its-update).
This measures the display clock in the emulator. Picture and sound
during the transition remain unobserved on the TV.

## Confirming a discovered address

A server behind a container can advertise a name the TV cannot use.
Choose **Check address** to see the local address. On `6c2cc6636c3c`
the keyboard opens on **Done**. Check the address and press OK or edit
it first. Earlier keyboards opened on a letter and OK added that letter.

The keyboard covers the Hub. Waiting for the Hub to be uncovered left
OK blocked even when the address was visible. Base now checks that the
current editor has reached the screen. A held key, an OK sent with the
opening command or a frame from an earlier visit cannot confirm it.

On December 29, 2026, this changed Base alone over `61c0752c425d`.
In a closed ARM guest without a default route, Jellyfin 12.4 advertised
an unusable host. Find Servers returned one focused result in 2.591 s.
OK opened the editor. The virtual panel showed text in the address
field and the highlight on Done. The next OK reached Quick Connect
with no movement or typing. Approval opened the library. Sign out
cleared the test login and returned to HDMI. The control read did
not return the address. The owner's network and server remain untested.

### Exact retry on the M60-D1

On December 29, `d64ff51d8f74` saw a sample server listing one 18 s
1080p25 AVC film with 12 references. The server had only two prepared
720p25 Matroska responses. No audio or high-reference video reached
the decoder. Both requests asked for conversion, with video copy,
direct play and direct stream disabled.

The first response closed normally after 5 s. The TV reported
125/125 pictures shown, and saved 5,000 ms. It requested the second
stream at exactly 5,000 ms. That response finished at 18 s with
325/325 shown. The first moving clocks were 61 and 5,061 ms. The
two ends of cover were 5.870 s apart, consistent with a gap while
reopening. Play returned and Back reached the result. This checks
the [earlier position fix](#saving-the-last-media-time) with the
sample server. A live transcoder and visible transition remain open.

## Returning after a change of input

In later source, changing inputs during a film leaves the title in
Base memory for up to four hours. The next visit still goes through
the app lock and sign-in. A signed-in visit opens that film's page
once. Jellyfin supplies the position and the viewer chooses Resume.
Back leads home. Switching the TV off clears the title.

The first version could bring a film back after the viewer pressed
Stop and immediately changed inputs. The last reply had no time to
arrive. Stop and Back now clear the choice as soon as they request
a stop. A failed opening, a finished film, music and books leave
no return choice.

On December 29, 2026, `make check-player-hub PLAYER_HUB=return`
ran Base, Hub and Player with an isolated Jellyfin 12.4 server.
At 4.5 seconds on a test display clock the check paused a film and
selected HDMI. The visit and stream closed. The new visit opened the
same title with Resume selected. Playback waited for OK. A new
stream then began at exactly 4.5 seconds.

### Chapters and HDMI on the TV

On December 29, `b8738c5a531c` opened Player through the installed
app list. A temporary server spoke the Jellyfin API for a single
generated 720p24 MP4 without sound. Leaving for HDMI-5 at a pause
saved 5,362 ms. Returning to Player put the focus on Resume and
waited for OK. A second pause at 7,299 ms and Back saved exactly
that position. Back on the title reached Continue Watching.

A second visit checked the start request itself. Chapter two began
with a request for 5,000 ms. After pausing at 6,408 ms, selecting
chapter three from the playback menu held at 11,000 ms without
a new request. HDMI saved 11,000 ms. Resume requested that same
title at exactly 11,000 ms. The first progress reports were 5,061
and 11,061 ms. They report the display clock after it starts moving.
The film ended on its page with Play selected. Back led home.
A temporary viewer signed out after each visit.

The last position at the server was 18,233 ms for an 18,000 ms file.
The display clock keeps advancing while the last pictures leave
the decoder. The test measured focus, requests and progress.
Motion on the panel and the behavior of a household server remain open.

### Saving the last media time

Player now keeps the last display clock for diagnosing a stream
that stops short. For progress reports and retries it also applies
the end time of the delivered media. That includes a longer sound
track. If the clock is still before this point, the actual position
wins. While waiting for a seek to show its first picture, a new end
marker cannot shorten the previous bookmark.

The controller tests first reproduced the 233 ms overrun and a
retry that skipped the same interval. After the change both orders
of the clock and end marker save 18,000 ms. An early but clean end
at 5,000 ms saves and requests 5,000 ms on retry. A cancelled jump
still saves the old 19,000 ms.

On December 29, the Player-only update from `6f961f1` produced two
matching builds. The three new tests passed in a headless ARM guest.
The TV kept `d64ff51d8f74`. We played the last seven seconds of the
same MP4 from chapter three. The starting request was 11,000 ms
and the first progress report was 11,061 ms, as before. The final
report changed from 18,233 to exactly 18,000 ms. The server marked
the film finished. The display counts stayed the same, 180 decoded,
167 shown and no reported omissions. These include decoding before
the requested time. The test expected Play after completion. It
returned to the selected chapter instead, the expected behavior
when starting from that list. A stream that ends early still needs
a hardware retry check.

## Dolby Vision through Jellyfin

A profile 5 film has no independently usable HDR picture. A container
change keeps the same color encoding. In the December 29 lab, the
native client at `ac4c4de` first tried a 4K24 MP4, then asked Jellyfin
to copy the picture into Matroska. The second request returned a
server error before the first picture. The client reported that the
server was unreachable. At 60 fps the client already requested new
pixels because of the [internal limit](movie-completion.md#dolby-vision-timing-inside-the-movie).

In later source, prefer another compatible edition. If there is none,
ask Jellyfin to convert profile 5 from the start, including at film
rates. Use this path for a plain DOVI listing without a profile or
indication of a compatible base layer. The title shows that the
server will convert the picture. This avoids requesting internal
Dolby Vision for these titles while the
[first-use guard interrupts](movie-completion.md#both-halves-at-24-and-30-fps)
remain unresolved. Cast, Web and HDMI are unchanged.

On a computer, feed the two clear, silent profile 5 clips through
a fresh Jellyfin 12.4 library, the native client's catalog and its
normal stream reader. Both became 1920 × 1080 AVC with BT.709 color.
Compare the sorted presentation times with the source. Decode each
frame and compare RGB reduced to 96 × 54 with two software renders
of the original. One used libplacebo with Dolby Vision metadata and
BT.709 output. The other treated the uncorrected samples as BT.709.

| Source | Pictures decoded and distinct times | Largest time change | Mean absolute RGB error against Dolby Vision / uncorrected, out of 255 |
| --- | --- | --- | --- |
| 4K24 | 194 of 194 | 333 µs | 19.28 / 41.67 |
| 4K60 | 482 of 482 | 333 µs | 19.01 / 43.90 |

Every frame came closer to the Dolby Vision render, including the last.
The conversions still differ in brightness and color. The check uses
decoded samples, with no measure of playback speed or the panel.
Check actual colors, timing and server capacity before recommending
this path. It needs permission to transcode and gives up 4K and HDR.

## A film whose dots are not square

On December 30, 2026 the TV refused an episode four times with
"incoming 1922 x 804, H264". Its pictures are 1920x804 with dots of
804:803. Player says the shape for the screen with square dots,
1922x804, and Base had compared that with the 1920 columns of the
decoder. Jellyfin's copies had the same dots, so they could not help.

Base now reads the size from the headers in front of each picture:

| What | Goes by |
| --- | --- |
| Whether the picture fits into the decoder | the coded size, with the borders of its last blocks |
| How many pictures per second it manages | the visible part of that |
| The rectangle on the screen | the shape with square dots, fitted into 1920x1080 |

This works in both directions and for all four codes. HEVC of 4096x2160
that looks like 3840x2160 is refused, and so is H.264 of 2224x1088,
whatever its dots are. Cast and web apps send the same message, so they
get the same rule. Player's and the Web Engine's own checks before a
film already used the coded size. The [tests](../../base/src/media/movie/tests.rs)
use headers that x264 and x265 made.

In one closed guest, Player opened a made-up film of 1920x804 with the
same dots from a USB drive. It stood in rows 138 to 941 of the screen
with black above and below. Pause, a jump and the end worked, and 619
of 621 pictures after the jump were shown. The TV has not played the
episode with this build yet.

If the TV refuses the server's copy as well, Player now says that it
cannot show the picture and that another try will not help. Before, it
said "Try playing it again."

## A video the server could not prepare

The profile 5 experiment also exposed a misleading connection message.
Player treated an HTTP 5xx response like a lost connection. In later
source it remembers that the server replied, without displaying any
response text. This leaves the existing rules for retries unchanged.

With the [stand-in server](../../player/tests/stand_in.rs), a 500 on
the Matroska stream now reports that Jellyfin could not prepare the
video. The next request succeeded on the same sign-in. A 503 during
Quick Connect kept the code on screen until the server recovered.
The earlier expiry and refusal cases still ended the code. The
[network checks](../../player/src/failure.rs) kept timeout and socket
errors distinct. These are host results.

## A missing Dolby Vision label

On December 29 we placed all 194 original 4K24 profile 5 packets
in an ordinary HEVC MP4. They kept identical hashes. Jellyfin 12.4
reported SDR at 24 fps and offered the file directly. The first
version of a packet check asked for a new AVC encode. It received
194 distinct timestamps within 333 µs of the source. In the
[same RGB comparison](#dolby-vision-through-jellyfin), the mean
absolute error against the Dolby Vision render was 59.70, against
the uncorrected rendering 0.33. All 194 frames were closer to the
wrong colors. The labeled source had the opposite result.

Player now recognizes the required color description in the
track configuration and during its existing copy of individual
HEVC units. It uses [the same test as Base](../../line/src/cast/video/hevc.rs).
A description carried inside a slice or too short to read does
not identify the profile. An enhancement to a usable HDR base
layer can pass. At opening, after a seek or if a later picture
requires the missing color processing, stop before releasing that
picture. Avoid asking for a generic conversion of that source.

The corrected lab client declined the mislabeled file, advised
using an HDR10 or SDR edition, then delivered a different direct
AVC file. All 48 pictures of the second file decoded. This checks
packets available to Player. If the server sends a conversion
before Player sees the original, the original color information
may already be lost. No panel test or change to HDMI or Cast.

## Reopening a compatible version

On December 29 we added a second version to the mislabeled film
above. Both files had 194 samples and a runtime of 80,833,330
Jellyfin ticks. The bigger MP4 kept the original compressed
packets. For the 640 × 360 AVC copy we applied the Dolby Vision
color description when rendering SDR. The files had no sound or
subtitles. We gave the last pictures the same 24 fps clock.

When the first packets reveal the problem at opening, Player asks
once for another file of that title. The [selection](../../player/src/jellyfin/catalog.rs)
requires a playable picture, the same positive runtime and the
same listed sound and subtitle choices. A unit check rejected
a 125 ms difference, an unknown duration, a different language,
number or default track, an oversized picture and another Dolby
Vision picture. The fallback stops if the new file fails.

**Jellyfin 12.4 on the host.** The first attempt saved 4.5 s on
the smaller version. The main listing still said zero after two
seconds. Continue Watching had the right time but chose the larger
picture again. Player now uses the selected version for progress
and prefers the resumable copy when opening Continue Watching.
It checks the association in both listings before changing the
watched flag on another version. The last choice lives in memory
for the signed-in account. A removed or unsupported copy no longer
wins over a playable file.

Both visits then showed 4.5 s and 640 × 360. Playback from the
start matched all 194 decoded frames of the SDR file. Resume
requested 4.5 s, read from the 4 s keyframe and matched the last
98 decoded frames. Marking watched and unwatched cleared the
saved time on both visits. These are server and decoder checks.
The panel, a soundtrack and the contents of different cuts with
identical durations remain unverified. With only one file or a
late change of profile the [earlier refusal](#a-missing-dolby-vision-label)
still applies.

## Saving a position from another client

**Sound and text on December 29.** We added two stereo AAC tracks
and embedded Spanish subtitles to both copies of the previous film.
Each file and track had a different test frequency. The Spanish
selection on the compatible file was 880 Hz. The host measured
879.99 Hz from the beginning and 880.10 Hz after Resume. The first
AAC packets began at 0 and 4.480 s, with 379 and 169 packets in the
two deliveries. The second packet sequence therefore included the
4.5 s target. Both subtitle reads returned the compatible file's
words at 1 and 4.5 s. This checks the bytes and timestamps on a
computer. Speaker timing and visible caption placement remain open.

**A fresh Player.** The [new lab check](../../player/README.md#resuming-a-different-version)
uses generated files. A second client stopped 4.5 s into a
320 × 180 copy. The main Jellyfin search result held zero for the
640 × 360 copy. Player had no earlier choice in memory, so that
was the copy it offered at zero. Opening Continue Watching first
should be unnecessary.

Player now checks the other version when a title has no saved
time, is unwatched and has a second file of the same duration.
For several such alternatives it uses the first 24 video entries
of Continue Watching to select one. The optional lookup has a
shared two-second budget. It requires both copies to list each
other and the resumed picture to be playable. A different cut,
an unavailable server response or an unsupported version can
leave the main choice in place. A single file takes no extra read.

With two versions and in a separate run with three, opening
Search after a fresh sign-in gave 4.5 s, the 4 s keyframe of the
smaller copy and its subtitle. Mark Watched removed it from
Continue Watching. These checks used an isolated Jellyfin 12.4.
The [prepared TV update](../handoff.md) predates this work.

## The last picture in an MP4

**December 29, native Player on a computer.** At `6f30aea` the end
message for a 240-picture film came at 10 s. The final picture
began at 9.958333 s and had a two-second duration. The reader
already walked all the samples, but the sender estimated the end
from the previous gap whenever the file had no fixed rate.

Player now uses [the indexed timeline](../../player/README.md#reading-mp4).
The new file test measured 11.958333 s, both from Play and after
a jump to 11 s. With B pictures the last packet in file order had
a different start time. Its own duration brought the end to
11.916666 s on both paths. Play sent 240 pictures. The jump sent 48 starting with the
preceding key picture. Both
ordinary 24 fps tests still matched H.264 and HEVC reference
images with an end at exactly ten seconds.

For two more AVC films we left the sample timing in the MP4 and
removed it from the coded sequence. These were six seconds long
at 1280 × 720, with reordered pictures and one key per second.
The table counts decoded images matching the reference from
each preceding key picture.

| File | Play | Jump to 4.3 s | Back to 1.2 s |
| --- | ---: | ---: | ---: |
| 24 fps | 144 | 48 | 120 |
| 25 fps | 150 | 50 | 125 |

Each timestamp matched the frame number divided by the rate to
the microsecond sent to Base. Each rate declaration matched the
file and each end was 6,000,000 microseconds. This covers the
sender. The first and last visible pictures, especially on a seek
into a long hold, still need a panel check. Cast and Matroska use
their existing end messages. To undo this change restore the
earlier Player MP4 and feed sources together.

## Seeking inside the last image

After the [end time correction](#the-last-picture-in-an-mp4), Play
could last through the still. A seek to 11 seconds sent 48 AVC
packets, all timed before the target. Base uses those to prepare
the decoder and has nothing to show. For a seek inside that last
interval Player now gives the picture with the greatest presentation
time the requested start time. It does this once, after checking the
original picture. It leaves the file, sound and video end unchanged.

**December 29, host check from `6c8d2a6`.** With and without reordered
AVC the last packet for display matched the original at 11 seconds
and one microsecond before the end. No picture started at the end.
At 9.950 s the picture due at 9.958333 s kept its timestamp. This
also uses the [Base correction for reordered input](movie-completion.md#a-seek-into-reordered-pictures).

A fresh Player feed began at 11 s, jumped to zero and then to
10.05 s, with a separate MP4 for each codec and picture order.
With and without B pictures, AVC and HEVC all decoded the original
last image on each jump into the hold. For HEVC with B pictures,
the Base filter excluded three pictures needing references before
the key and
FFmpeg decoded 48 from the 51 received. On the return to zero
all four files matched all 240 images. These were silent films.
The panel still needs a paused seek and a Resume check. Revert
this Player change to undo the adjustment to the last timestamp.

## Returning to the last server search

After a failed connection on `512c75c`, trying another result required
a fresh search. A published Jellyfin Web URL could also send the
public information request below the client path. The
[setup page](../../player/src/pages/account.rs) now offers **Last Search**
when this visit has results. The page reads the list already in memory.
**Find Servers** replaces it. Canceling a code, signing in or leaving
discards it. The address editor keeps the last safe draft until then.

Both typed and [discovered](../../player/src/jellyfin/discovery.rs)
links drop the client suffix and its browser route. Preserve the
proxy prefix, port, protocol and checks on the actual sender. Only a
viewer choice starts a connection.

Eight focused checks included a two-server list with a failed first
choice, direct and reviewed web links, and rejection of invalid drafts.
In the isolated network, `make check-player-discovery PLAYER_DISCOVERY=web`
found Jellyfin 12.4 in 643 ms with a published web link. The test
submitted a closed port, returned to the original result, confirmed
the code, opened the library and signed out. The failed edit persisted
only as the draft. Discovery on the owner's TV still needs observation.
Revert this Player change to return to the former setup choices.

## Original VP9 in Player

At `7e7649f`, Jellyfin converted both supported eight-bit VP9 films
and a ten-bit control to H.264. All three arrived as streams and
required a server request to seek. After sharing the [reference
checks](movie-completion.md#checking-a-vp9-block-before-delivery)
with Base, Player can now keep [compatible pictures](../../player/README.md#vp9-in-matroska-and-webm)
without asking the server to encode them again.

The isolated `make check-player-vp9` used Jellyfin 12.4.0 and four
416×240 films lasting four seconds each at 24 fps. Packet hashes
and relative presentation times were compared for original pictures.
For a converted picture stream, FFmpeg decoded the result.

| Source | Received | At 2.375 s |
| --- | --- | --- |
| Silent 8-bit MKV | 96 original VP9 packets | All 48 from the preceding key matched |
| Silent 8-bit WebM | 96 original VP9 packets | All 48 from the preceding key matched |
| 8-bit WebM with Opus | 96 original VP9 packets, 189 replacement sound frames | Server seek needed |
| 10-bit MKV | 96 decoded H.264 pictures | Server seek needed |

In a separate CPU check, the ARM file reader and the reference checks
used by Base accepted 1080p60, upright 1080×1920 at 30, 1440p60 and
2160p24 and 30. All 1,632 packets and times matched the files. A seek
to 3.75 seconds started with the key at 2 seconds in all five. Another
1,224 packets matched. A two-pass 640×360 encode also matched all
240 packets and the last 180 on a seek. Its 20 hidden pictures, 15
after the jump, reached the reference checks.

On `d64ff51d8f74` a generated 1080p24 WebM used one direct
PlaybackInfo request on the sample server. The TV paused at 2,516 ms
and stayed paused at 12,516 ms after a ten-second jump. The server
recorded a stop at 17,999 ms, but Player offered Resume. Base had
[rejected the end after the jump](movie-completion.md#vp9-pictures-before-the-seek-target).
Colour, sound and the cost of checking these blocks remain open.
Keep the existing
hardware limits. Revert this Player change to request converted video
for all VP9 again. The shared reader can stay.

## Finishing a film after a jump

The Hub check on `9709096` stopped a paused film to test Resume.
That left open whether the film could finish after a jump, and
whether a second play would start over.

On December 29, `make check-player-hub PLAYER_HUB=finish` opened
Player from Home through Hub with an isolated Jellyfin 12.4.0 server.
The silent ten-second 320×180 H.264 film ran at 24 fps. Pause at
1.5 seconds and Right requested 9 seconds. A late completion for the
earlier stream left the new one running. The position stayed at 9
seconds until Play. Decoding the data sent to Base with FFmpeg
matched all 48 final pictures, from the key at 8 seconds through
9.958 seconds. The test clock reached the stream end at 9,999,666 µs
before reporting completion. The title showed watched with no Resume.
Replay used a new stream at zero. Jellyfin reported watched and a
saved position of zero.

This exercises the real apps, sockets and server with a test display
clock. The decoder and last visible picture on the TV still need a
panel check. Reverting removes only this check.

## A server with Quick Connect turned off

On `ba7fa31` a discovered server could answer but decline to issue a
code. The page still said to check the address. The same advice
appeared when a code expired or was refused. Opening Jellyfin setup
from Settings with another library present could leave Edit Address
selected and the explanation out of view. Last Search had the hint
for choosing an individual server.

Player now identifies a [disabled Quick Connect](../../player/README.md#finding-a-server)
and keeps the server for Try Again. For an expired or refused code
it offers Get a New Code. Base shows the explanation first on both
setup routes. The Last Search hint describes reopening the results.
The login protocol, permission to sign in and lifetime of a draft
stay the same.

In the isolated discovery lab, Jellyfin 12.4.0 answered in 614 ms
on a network without a default route. After discovery, turn off
Quick Connect on that test server. Select the result and check
the explanation, the address and Last Search. No login was saved.
After enabling Quick Connect again, Try Again returned a code.
Approval opened the library and sign-out cleared the login.

Player tests also covered the two code failures. Remote key tests
on the computer followed Settings through a failed edit, OK on the
retry and the help text on both routes. Check actual discovery,
readability and response to OK on the owner's network separately.
Revert the Player and Base changes to return to the generic advice.

## Replacing a server address

The phone's keyboard starts with an empty field. The TV's keyboard
may already contain a suggested address or the last connection
attempt. Pasting with both open appends the new text. On `57c6d12`
the viewer had to remove the old address one character at a time.

Base now offers **Clear** one step left of **Done** for a prefilled
server address in Player. Clear empties the editor and moves to the
letters. Back from the empty field leaves the original draft in
place. A backspace still corrects one character. An empty entry,
a search, a PIN or a password keeps its usual keys. The extra key
uses two columns of the space bar. This keeps Done in the same place.
The phone sends the same keys as before.

A computer test drew the editor over Player. OK accepted a suggested
address only after it was shown. Back and a digit corrected the port.
After Clear, four batches of at most sixteen characters submitted
exactly the new URL on one OK. Clearing and backing out submitted
nothing. Reopening showed the original address. The English, Spanish
and French labels fit at 1920×1080. A [later drawing change](menu-rows.md#a-keyboard-over-an-app-page)
keeps the page text from showing through the keys. Check the actual phone and panel
on a later update. Reverting the Base change restores the old layout.

## Sound after the final picture

With ten seconds of AVC and fourteen of AAC, the earlier MP4 reader
refused the interleave after the pictures ended. Matroska reported
9.999666 s to Base after reading sound through 14.015999 s.
That discrepancy could restart a stream or leave out the next episode.

The [reader](../../player/src/feed.rs) now waits for the later track.
On a seek, the MP4 index identifies the last picture. For Matroska we
keep the newest earlier picture until another overtakes it or the
file ends. Both preserve the order of the decoder's references. A
confirmed end lets Base release the picture before the clock starts
pacing the remaining sound. Lookahead stops at 512 messages or after
crossing one extra maximum picture of compressed data. Beyond that,
a second of sound can keep a picture visible over a gap but cannot
prove the decoder can drain. A much longer tail still needs a TV test.

The two `audio_tail` tests in [files.rs](../../player/tests/files.rs)
reached a clean finish over the Player socket with a test clock.
Seeks to 11.5 and 13 s returned one visible picture with the original
last frame's hash, including B frames in the source. Cutting the file
in half after opening still produced an error. Revert the feed and
MP4 reader together to restore the earlier behavior.

## Separate interruptions in a long film

After the first lost remux or conversion the earlier Player stopped
at any later loss. The [controller](../../player/src/controller.rs)
now allows one new attempt after each minute of confirmed playback
since the last retry. The same budget covers a short stream and a
read failure. Direct files keep their own range recovery.

In a two-hour test timeline the second failure at 59.999999 s of
progress ended the film. At 60 s it requested a new conversion at
30 min 30 s and the next immediate failure stopped. The test includes
a pause, a seek and old display messages. This was a controller check.
Revert the controller change to return to one attempt for a whole film.

## Resume and Mark on a film with two versions

A title page could hide the listed place and keep the chosen version
even if the viewer left without pressing Play. Now the display clock
confirms the choice. A copy's own progress wins. An unwatched copy
without progress can use the listing for a matching runtime. The
[10.11 session manager](https://github.com/jellyfin/jellyfin/blob/v10.11.6/Emby.Server.Implementations/Session/SessionManager.cs#L947-L1002)
uses the item for stop reports. The
[watched action](https://github.com/jellyfin/jellyfin/blob/v10.11.6/Jellyfin.Api/Controllers/PlaystateController.cs#L70-L88)
also needs the right item. The version comes from the public server
response and is checked again on opening a saved account.

The host used two item IDs and traced the destination of each write.
A saved 45 minutes survived a matching version with no progress.
A one-tick difference, a watched copy or the copy's own place
prevented that transfer. An interrupted recheck sent no write.
The HTTP tests model 10.11. The isolated Jellyfin 12.4 server
resumed the smaller copy at 4.5 seconds with its own subtitles,
processed Begin and End, and removed it from Continue Watching
after Mark. Revert the Player change to restore the previous
session-only selection. No stored account format changed.

## Back while a code is pending

While the TV waited for a Jellyfin Quick Connect reply, Back could
close Player. Base now sends Cancel even while the poll is pending.
The poll reply cannot stand in for the cancellation reply. If the
server already approved the sign-in, Base reads the current account
page again and preserves that sign-in.

The isolated ARM guest started `08c2aaaacdfc`. Find Servers located
the test server in 2.568 s. Two presses of OK reviewed its address
and opened Quick Connect. With the server holding a poll, Back kept
the code and Cancel visible until the reply arrived. The server list
then had focus. Three seconds later there was no further poll, no
authentication request and no saved account. Exit returned to HDMI.

On December 29 the TV kept the matched Base, Player and installer
update from `6c2cc6636c3c`. A paired read in 56 ms returned enabled
and unlocked Player and three Web apps. The test used no owner
login. Verify the owner's server separately. Use the [fixed fallback](../handoff.md)
if the installed software fails.

## Finding a server behind a proxy

On `d659bb402b6c` the actual TV reported only **Search Again**
and **Server Address** after Find Servers. In a second visit,
a temporary responder answered just this TV's first subnet
question with one example library. The first read with a result
came about 1.32 s after the press including transport. Down
reached Search Again. No selection of a server in either visit.
Exit restored HDMI-5. There is no HTTP server behind that example.

A server accessible over HTTPS can have discovery disabled or
publish only TCP through a proxy. A TV listening longer will
still miss it. When Litefin has an HTTPS server configured in
its installation, let the viewer review it in Player. Keep the
actual discovery results first. With none, start on **Use Litefin
Address**. Keep Search Again and manual entry. No automatic
connection. The server address is a suggestion, never a sign-in.

Base owns this row. It considers it only after a completed search
with the expected address field. On OK it checks the locks and
installation again, under the Web installer's shared lock. It
reads installation metadata, never login data. Only a new OK on
the visible editor can submit the suggestion to Player. A missing,
busy or disabled installation, a PIN lock or an invalid preset
leaves the original setup available. No change to the running
Web Engine, app package format or Player protocol.

Six focused checks covered the server order, entering a different
address, skipping the lookup behind locks, package changes,
an invented row from the application, and rapid remote input.
In `make check-player-hub PLAYER_HUB=litefin`, the isolated lab
offered no local discovery replies. Base opened Player through
Hub, showed the prefilled address, accepted a new OK and reached
Quick Connect through a temporary HTTPS proxy. After the lab
approved the code, the test found a film and received the poster.
It used an isolated Jellyfin account, a temporary trust store
and no network route to a real server.

Compare against the first TV visit above. Require the local
review action ahead of Search Again and Server Address. Do not
open any address or request a code on the household server. Undo
by removing the Base offer and returning the address validation
helper to Web. The stored accounts need no migration.

### The configured choice on the TV

The TV kept `bf8762814b4a` from `0600ff9` after one closed guest
start and seven ARM checks. Only Base and the version changed.
All eight direct users of the shared library compiled their test
targets. Player opened from HDMI-5 in about 1.13 s. Pressing
Find Servers without the temporary responder brought up **Use
Litefin Address**, then **Search Again** and **Server Address**.
The first read with results was 2.58 s after the press, including
control traffic. The same search had previously offered only the
last two options.

Only focus labels were read. Exit returned to HDMI-5 at 1080p120
with low latency on. No code requested, no Player sign-in and no
memory guard event. The test did not check the address, connection
or sign-in with a household server.

## Choosing the Jellyfin picture before requesting it

Player can now use a server's warning that an AVC picture needs
too many earlier pictures in memory. Check the catalog size and
reference count against [the same table](../../line/src/cast/h264/limits.json)
used for [actual video headers](../../line/src/cast/h264/sequence.rs).
If even the visible size cannot fit, prefer a playable edition,
or ask for conversion from the first request. Some servers
report one reference regardless of the file. A low or missing
number never replaces the checks on the coded picture.

Like Litefin, Player asks for new pixels for `DOVIInvalid` as
well as `DOVI` when no profile or compatible base is listed.
Profile 5 always needs conversion. The existing [packet check](#a-missing-dolby-vision-label)
still applies when the listing omits the color information.

Before this change, three catalog tests failed. One asked for the
invalid original, another accepted too many references and the
third preferred a 1080p picture with 16 references over a playable
720p version. All three passed after the change. Checks on either
side of six measured boundaries included 1920 × 800 and 1920 × 801.
The taller picture can use ten references, the shorter one sixteen.

On a loopback server, give both the original and converted addresses
different contents. Check the first playback request, the bytes
received and the number of requests. Only the catalog entries
changed. No household account, playback or panel check involved.

| Listing | Requested picture | Playback requests |
| --- | --- | ---: |
| HEVC, invalid Dolby Vision without a base | Converted | 1 |
| HEVC, profile 8 with HDR10 base | Original | 1 |
| 1920 × 1080 AVC, ten references | Converted | 1 |
| 1920 × 1080 AVC, eight references | Original | 1 |

### Installed with the previous menu writer

The December 29 package `8f89b7892d3d` from `85f9066` replaced
Player and Base on `41dabb806673`. It also [restored the menu
writer](menu-rows.md#result-with-packed-driver-calls). Cast and
Web stayed identical. All three new catalog cases passed on ARM
in the disconnected guest. The guest kept the trial and matched
all twelve program and library files.

The M60-D1 kept the update. Both changed executables matched the
archive. On HDMI-5 the paired phone interface listed all four
apps and reported Lumo Player enabled and unlocked. No sign-in
or playback on the set for this check. The request results above
come from the isolated client test.

## Signing in away from the TV

Player opens Jellyfin's own Quick Connect page. The six digits
there let a user signed in elsewhere approve the TV. A TV owner
using the local shell can run `lumo-base quick-connect` while
that page is visible. Enter those digits in the signed-in
[Jellyfin client's Quick Connect page](https://jellyfin.org/docs/general/server/quick-connect/).
Keep them out of logs. The secret used to finish the sign-in
stays inside Player.

The command returns a null code on another page, while a menu
covers the page or if Hub or Player is locked. It accepts only
the two expected rows on the current, presented approval page.
The phone and network programs have no permission to request
this order. Screen, focus and general status still omit the code.

For photos, the owner's `lumo-base focus` distinguishes a row
that opens a photo from one that opens another list or title.
In the viewer, Play or Pause means that the selected image is
available. Waiting can mean the previous image is still visible.
The read omits image names, paths and titles. It cannot measure
when the panel showed a picture or whether it looked right.

These reads change no accounts or permissions. Remove the
commands and the local photo indication to undo the change.

## Two signed-in libraries

On `2f897d4258f1` a real Immich account opened a photo in Player.
One request failed around a change to the library. A different photo
opened and the viewer confirmed the picture. Back restored the selected
thumbnail. Jellyfin Quick Connect then succeeded and Continue Watching
appeared. The TV's local Quick Connect readout ended with the code page.

With both accounts saved, two launches needed Retry to show the Immich
folder on the combined home page. Retry succeeded. A photo on the updated
list was ready in 355 ms including the control request. Peak Player
memory rose from 4,860 to 12,364 KiB. Back restored the same row.
No video played in these checks.

Removed Litefin and Immich Lite separately through the Web manager.
The paired inventory reported four, three and finally two apps. Player
stayed enabled with both sign-ins. The remaining Web app and Web Engine
`ccfba74798db` were unchanged. HDMI-5 returned at 1080p120 SDR.

## Source selection with two real servers

The TV kept `6ee0ad6602b4` from `695fe97` after one headless ARM
trial checked the matching Base and Player. Eight selected tests
passed on ARM and all 12 programs and libraries matched. Both
sign-ins stayed in place. The Web worker still matches the
installed engine. The fixed fallback remains `2f4561eaaa97`.

The paired remote opened Player at Choose a source. Both servers
opened on the first attempt. On Jellyfin, Continue Watching took
1,367 ms. Up reached Search. Down returned to the first item.
The first library opened in 725 ms. Back from the collection
and Back again restored Jellyfin on the picker.

On Immich, Recent Photos was selected after 368 ms. Albums opened
in 413 ms. Back restored Albums. Recent Photos opened in 413 ms
and a full-size photo was ready after another 670 ms. Player peak
memory rose from 4,800 to 13,648 KiB. Back restored that photo.
All times include remote control and status reads. These readings
do not establish how the picture looked.

Short Videos opened an index in 710 ms. Five clips in the first
group gave a notice before the Play button appeared. No decoder
started. The location check does not reveal the words on the
screen. Back restored Short Videos and then Immich on the picker.
Exit returned to HDMI-5 at 1080p120 SDR with low latency on.

## One home video through the last picture

On the earlier source picker five Immich titles failed before Play.
Player `1d58081` checks the picture independently when the audio
format is recognized but unsupported. An unusable title stays open
with Back, Try Again and an explanation. A failed title records
the check and the error class, omitting contents and addresses.

Both builds matched `0bc0712791bb`. One ARM trial matched all 12
programs and libraries and passed the four selected checks. The
TV kept the Player update and both sign-ins. Only Player and the
release inventory changed.

In Short Videos, the same first five failed on one MP4 sample
check and four picture sizes. Five earlier clips added a size
refusal and four files the MP4 reader could not recognize. The
counter alone cannot identify a different container. No refused
file started a decoder. Down reached Try Again, and Back restored
the clip. No server settings changed.

A different title offered Play Without Sound. This was the only
clip played. The TV reported 95 pictures written, taken, decoded
and handed to the display. It reported zero left out and a final
handoff 19 ms early. The title came back with the silent action
selected. Back restored the clip, its group, Short Videos, then
Immich on the picker. Peak Player memory was 10,620 KiB. No
continuous log, panel or listening observation during playback.

Exit restored HDMI-5 at 1080p120 SDR with low latency on. The
memory guard went from zero before the visit to one at exit.
A later read still showed one and no matching fault lines. As
on other first visits, the trigger remains unverified. Reverting
the title change does not require changing any server settings.

## Short samples in a variable-rate MP4

One of the home videos stopped during the sample checks. This
alone does not identify which check. The rate test had one known
problem. It treated a short sample followed by a longer one as
a sustained high rate.

Check each run of equal decode intervals against the decoder's
limit. Extra time can repay earlier work. It cannot accumulate
credit for a later burst. Allow up to one picture of work ahead
and retain the whole-track rate limit with one tick of rounding.
Keep all packet times and the separate checks on the actual
coded picture. Revert the run check to restore the old rule.

In the host test, alternating 8 and 26 ms intervals passed with
timestamps 0, 8, 34 and 42 ms. The end was 68 ms. Three consecutive
8 ms samples failed with the same average rate as an alternating
sequence. Sustained 60 fps passed. A step of 1,499 ticks at 90 kHz
across 60 pictures failed. A title can explain a rate refusal
separately from a frame too tall or wide for the AVC decoder.

## Home videos in other containers

The first native photo client tried an MP4 index for every video.
Even a working Matroska file was rejected. The catalog describes
the upload, and Immich can send a different file. Check the
signature of the actual range response on every open. Keep its
prefix available for the selected reader. No new external decoder
or service is required.

A temporary Immich 4.0.1 server supplied the lab video in Matroska
with AAC first. The file reader delivered 75 pictures and 141 sound
frames. Play Without Sound delivered 75 pictures and no sound.
Both supplied 25 pictures from a jump to the last second. A VP9
WebM with Opus offers the picture alone in a synthetic track test.
A track requiring projection failed. A file without a usable
index can still be unable to seek. The reader never substitutes an
audible stream for a picture-only request.

No change to the server or TV decoder limits. Revert the home
video container change to require MP4 again.

## Returning to three previously refused titles

The Player update from `d3b9e51` included the timing change
`df8da26`. Both builds produced `05f2243f755e`. One headless ARM
start matched all 12 program and library files and passed the
five selected checks. The reference TV kept the update with
both accounts intact.

On Immich the tile that stopped during the sample checks now
offered Play in 868 ms. One other title had too many rows for
H.264, which takes up to 1,088 on this set. The third had an
MP4 prefix but failed during the container read. That result
does not establish whether other refused files share its cause.
The comparison used the same positions in Short Videos. A library
can change between visits.

No film started. Back restored the tile, group and selected
source. Exit returned to HDMI-5 at 1080p120 SDR, low latency
on. The memory guard count was zero before and after browsing.
This does not explain the earlier first-use event.

## USB Drive as a source

On `05f2243f755e` both servers were signed in and local files had no
entry point. Choose USB without a network account. Base opens the
volumes on request and releases them on leaving the source. Player
reads folders and files as its own user. No change to the updater.

The guest found a problem in the first build. All four filesystems
mounted. The worker opening a directory through its name under
`/proc/self/fd` got permission denied. The same user could read the
folder directly. Reading through the open directory instead left
permissions unchanged and fixed browsing.

Two builds from `ac4761f` produced `d5470c83c14f`. All twelve binaries
and libraries matched in the headless ARM guest. With no account and
no drive, the remote selected USB and reached Check Again. After
insertion it found four read-only volumes. The generated FAT32 volume
opened a PNG, a JPEG inside a folder and a silent MP4 through the
end. NTFS and a compatible ext4 volume each opened a JPEG. The exFAT
partition contained only an empty folder. Removing the image and choosing a
folder returned to Check Again with no mounts left. Back focused USB.
The image digest was unchanged.

On the reference TV the normal updater kept this build. Lumo Player
opened with Jellyfin selected. Two Right presses reached USB Drive
through Immich. OK brought up the first category in 375 ms. A single
FAT32 volume was mounted read-only with device files, execution and
set-user-ID disabled. The remote reached All Files, Videos, Photos,
Music and Check Again. Back returned to the USB card and released
the volume. The disk recorded zero writes. The test stopped before
opening a folder on that drive. Real media playback from USB and
the appearance of the pictures on the panel remain to be checked.

Both sign-ins survived. Exit restored HDMI-5 at 1080p120 SDR with
low latency on. The memory guard remained at zero. To remove USB
support restore the previous matched Base and Player together.

### Media on an exFAT drive without a partition table

On the same release the headless ARM guest opened a separate
exFAT image with three generated files. Player mounted the whole
disk only on request. Photos opened a JPEG with an accented name.
Videos offered the MKV, entered Play Without Sound and returned
to that choice. Music listed the AAC file. Back released the
drive while it was still connected. The image digest was unchanged.
No audio or panel observation.

## Music files on USB

Release `d5470c83c14f` recognized ADTS songs. In `b92e84a`, the
[Music filter](../lumo-player.md#usb-drive) also recognizes MP3,
FLAC, WAV and M4A with AAC. Keep Base, its sound protocol and the
server formats unchanged. Undo by restoring the previous Player
and its matching inventory.

The [comparison](../../player/src/audio/tests.rs) generated
three-second files on the build computer and opened each from zero
and from 1.4 seconds. MP3 at 44.1 kHz, mono FLAC at 96 kHz, stereo
FLAC at 88.2 kHz and 24-bit PCM WAV at 48 kHz all delivered 144,000
and 76,800 stereo pairs respectively. The best match to FFmpeg's
48 kHz output was at zero offset. The largest relative root mean
square difference was 0.083%. The AAC bytes from M4A matched the
corresponding suffix of FFmpeg's transport stream at each start.
The final AAC frame ended less than 19 ms beyond three seconds.

Before compensation the sample-rate converter delayed MP3 by
26 pairs and the 96 kHz file by 24. Rounding the filter duration
alone attenuated the last isolated input at 88.2 kHz. Start the
filter on a whole output pair and finish the pending samples at
the end. The last isolated sample remained in the output at all
five tested rates, with the expected total number of pairs.

The first ARM run caught an overflow in the test's expected time
on a 32-bit system. Player already counts with 64 bits. Widening
the test multiplication in `c34927c` left the release identical.


The ARM guest ran a FAT32 playlist of four files of digital silence,
four seconds each in MP3, FLAC, M4A and WAV order. The first clock
samples read 1,018 and 3,005 ms. Play returned after 19.17 seconds
of guest time without an error. Back released the drive. The drive
image was unchanged. This check did not measure each individual
track or audible output.

The TV kept `8ef7fd46b6e7` after the normal restart. Both sign-ins
were present, with no mounted Player volume, no storage writes and
no new faults. HDMI-5 returned at 1080p120 SDR with low latency on
and sound muted. Check playback with a separate drive on the TV.

## A movie larger than four GiB on exFAT

The [MP4 offset test](../../player/src/mp4/tests.rs) uses a virtual
file. The earlier [whole exFAT check](#media-on-an-exfat-drive-without-a-partition-table)
used short files near the beginning of the disk. To cover directory
entries, ordinary file handles and indexed playback on 32-bit ARM,
put a WebM index and every video packet beyond four GiB. Keep the
same `8ef7fd46b6e7` build and use a separate generated drive.

The 18-second 1080p24 VP9 film had 432 pictures. Before the guest
test, FFprobe reported the same packet hashes and timestamps with
and without the padding. The index began at byte 4,294,967,497 of
4,302,298,524. A sparse gap avoids storing gigabytes of zeros.

In Videos, the virtual phone opened the film, sent Pause, moved
ten seconds forward and resumed. Of the 144 pictures after the jump,
all decoded, ten preceded the target and 136 were counted as shown.
Zero were marked omitted. The last handoff matched the submitted
6,606 ms with one waiting. Player returned to **Play** with no
notice. Back released the drive. The disk image stayed unchanged.

The [Cast check on the TV](movie-completion.md#the-paused-vp9-jump-on-cast)
had a one-millisecond gap. The guest had an exact match. This
checks large file offsets and the final action in the guest.
Physical USB transfer speed, the panel and the final action in
Player on the TV remain unverified.

## Camera orientation for JPEG photos

The reader in `8ef7fd46b6e7` presented every photo in storage
order. The first differing case in the corner test was a mirror
image. A portrait taken with the camera sideways also needs the
screen dimensions exchanged before the decoder chooses a size.

Read only the main image's [orientation field](https://pdfa.org/wp-content/uploads/2020/07/TIFF6.pdf#page=36)
in EXIF. Ignore an unusable tag. Release the decoded planes before
turning the fitted RGB picture. No camera directory, thumbnail or
location is sent to Base. Immich previews and USB photos go through
the same reader. A file with no orientation tag keeps its old layout.

The [corner checks](../../player/src/jpeg/tests.rs) cover all eight
orientations in both byte orders, a tag just before the first scan,
broken directory offsets and unrelated metadata. On the computer
a 4,032 by 3,024 JPEG with orientation 6 had blue and red above
yellow and green in both the 330 by 440 tile and the 810 by 1,080
photo. Restore the previous JPEG reader to undo the change.

## QuickTime files from a camera

On `8ef7fd46b6e7`, USB left out MOV and Immich refused a QuickTime
header. The same decoder can handle the AVC pictures in ordinary
self-contained MOV files. Check the actual brand again at open.
Keep the checks for rotation, size, media references, edits,
time stamps and packet offsets. The Jellyfin and music paths still
require their original formats.

For a [version 1 sound description](https://developer.apple.com/documentation/quicktime-file-format/sound_sample_description_version_1),
the four extra fields precede the extensions. Read the [QuickTime AAC
description](https://developer.apple.com/documentation/quicktime-file-format/sidecompressionparam_atom)
inside one wave atom in the specified order. Check the format,
decoder settings and terminator before using the same AAC reader
as MP4. A different format or an unfamiliar layout still needs
another copy. A recognized clear track with no suitable decoder
can offer Play Without Sound.

The [host comparison](../../player/src/usb/tests.rs) used the same
640 by 360, 24 fps pictures in MOV and an MP4 remux. Packet bytes,
time stamps, formats and key flags matched on all 120 pictures
and 236 AAC packets, and on 24 pictures and 48 AAC packets on a
seek to 4 seconds. Playing without sound delivered zero audio
packets. A file with no sound and a file with PCM also delivered
the same pictures. Only the silent action worked for the PCM copy.
The 90-degree video needed rotation on both preview and playback.
[Negative checks](../../player/src/mp4/tests.rs) refused the wrong
brand, external data, an unknown version, bad decoder settings,
a broken length, a missing terminator and a protected entry.
Revert the home video reader and the USB extension list to undo.

## Camera media in the ARM guest and on the TV

The two builds from `126831c` matched `c4087d252c5a`. Only Player
and its inventory changed. A single ARM start verified the 12
program and library files and passed four focused tests. Photos
on a generated FAT32 drive opened the [portrait JPEG](#camera-orientation-for-jpeg-photos).
The 1920 by 1080 guest display had blue and red above yellow and
green. All four RGB samples were within one level of the requested
colors and both side bars were black. Peak virtual size grew from
10,504 to 16,036 KiB.

With the [MOV example](#quicktime-files-from-a-camera), Play Without
Sound returned to its action with no notice. Both sampled audio
queue counts were zero. The final display check fell short. It
was still short in the diagnostic read before leaving the title.
Back released the drive. The media image and guest reference were
unchanged. No movie replay.

Before updating the TV, send the same AVC pictures through Cast with
no audio track. The elementary stream hashes matched. All pictures
were 640 by 360 at 24 fps over five seconds. Read counters afterwards.

| Path | Written | Taken | Decoded | Shown | Marked omitted | Last |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| ARM guest, USB MOV in Player | 120 | 118 | 120 | 118 | 0 | 27 ms early |
| TV on `8ef7fd46b6e7`, Cast | 120 | 120 | 120 | 120 | 0 | 13 ms early |

The guest used the [short end rule](movie-completion.md#how-short-can-a-successful-end-be)
after the counter stopped at 118. In a host check of the guest's
decoder model on the same AVC bytes, the end of input gave 119
coded pictures and 117 available to display. Flushing the parser
gave 120 and 118. Draining the decoder then released the last two
in display order, coded pictures 119 and 117 counting from zero.
All 120 were distinct. The guest engine can wait for another call
between those steps. This reproduces the count, leaving open whether
the guest actually stopped there. Check a MOV from a separate USB
drive on the TV. Cast finished with the same guard count of one.

The TV kept `c4087d252c5a`, both accounts and Web Engine. From
the Immich source, Recent Photos opened in 737 ms, the first
photo tile in 318 ms and its full-size viewer in 391 ms. These
times include remote control and focus reads. Back restored
the tile and the Immich card. The process's peak resident size
reached 15,008 KiB. No image was recorded. The photo itself,
its orientation tag and the panel appearance were not inspected.
Exit returned to HDMI-5 at 1080p120 SDR, low latency on, sound muted,
guard zero. No trial left pending.

## Progress on Player cards

On `c4087d252c5a`, a Continue Watching card named the first title
and its shelf could show the time left. Use the position and
duration already in that list for a bar on the first card and
each unfinished movie, episode, video or book cover. Round down
to whole percent, reserving a visible sliver at either end. A
missing duration, a zero position or a position at or past the
end gives no bar. A book split across files can lack a whole-book
duration. Keep the position private to Player. Hub's home page
gets no titles or activity from this change.

The [page reader](../../line/src/page.rs) ignores invalid percentages.
Pages from an earlier version omit the field. Player sends it with
the first two Continue cards and the titles themselves. Showing
progress adds no request to the server. A 92-minute sample film
after 43 minutes showed 46 percent and 49 minutes left. Marking
it watched moved the next title into its place. A book gave 26
percent on both pages. Synthetic screens at 1, 46 and 99 percent
showed longer bars within the same tile with or without cover art.
Redrawing after focus and artwork changes matched the complete
frame. A narrow card drops the last detail to fit. The focused
card keeps its full description below.

## Numbered files and folders

The old USB order put Track 10 before Track 2. Keep folders before
files and compare numbers in names by value. When the value is
equal, the shorter spelling comes first. The [reader](../../player/src/usb/files.rs)
uses the same order for the shelf and the play queue. It never
renames anything. Tests covered leading zeroes, accented capitals,
multiple numbers, a number larger than a 64-bit integer and Back.

On a computer, create 5,000 empty files named Track 5000.mp3
through Track 1.mp3 in descending order. Open Music three times,
read the index and each group through Player's page format, then
check Play and selecting track 169. All 15,000 positions and IDs
matched. Each visit had 90 groups. In a test build at optimization
level 1, scanning and sorting averaged 11.67 ms, the index 0.34 ms
and a group 0.12 ms with a maximum of 1.76 ms. These times exclude
drawing, playback and the TV's USB connection.

## Older USB formats

The [original drive check](#usb-drive-as-a-source) covered FAT32,
exFAT, NTFS and a compatible ext4 volume. For the first two FAT
variants and earlier Linux filesystems use a single generated disk
with four partitions. Give each the same two names. Photo 10.jpg
is black and Photo 2.jpg is a different color on each partition.

On `0b869a9e010c` the headless ARM guest mounted all four read-only,
with device files, execution and set-user-ID disabled. Use the
virtual paired phone to open All Files and the first photo on
each volume. Read one pixel near the center of the full-size
viewer. Black would indicate the wrong order on any volume.

| Volume | Reader | Expected color | Red, green, blue |
| --- | --- | --- | --- |
| FAT12 | vfat | Red | 254, 0, 0 |
| FAT16 | vfat | Green | 0, 255, 0 |
| ext2 | ext4 | Blue | 0, 0, 254 |
| ext3 | ext4 | Yellow | 254, 255, 0 |

Back released all four mounts. The disk image and the reference
were unchanged. The Linux volumes had been cleanly unmounted
and used features understood by this kernel. The reference TV
still needs a separate media drive for file playback checks.

## The progress pages on the reference TV

A first package with the combined account upgrade would also
have changed the starter. Discarded before either start. The
[Base and Player option](../../player/README.md#owner-updates)
in `1eaf959` kept the installed starter and USB updater. The two
builds of `0b869a9e010c` matched. Changes from `c4087d252c5a`
were confined to Base, Player, the inventory and version. All
eight direct page protocol users compiled their test targets.
The five ARM checks, all 12 program and library comparisons and
the [older volume trial](#older-usb-formats) passed in one guest.

The TV kept the release. Both accounts, the Web Engine receipt
and the advertised Cast identity survived. From HDMI-5, open
Lumo Player with the paired remote. Read anonymous focus after
each key. Times include the key and focus read. Compare with
the [previous source check](#source-selection-with-two-real-servers).

| Action | Focus reached | Time | Single-refresh intervals | Longer |
| --- | --- | ---: | ---: | ---: |
| OK on Jellyfin | Continue Watching | 1,651 ms | 15 | 0 |
| OK on Continue Watching | First item | 332 ms | 15 | 0 |
| Back | Continue Watching | 275 ms | 15 | 0 |
| Back | Jellyfin | 323 ms | 15 | 0 |

One visit cannot distinguish the 284 ms difference entering the
server from normal variation. No missed key, failed exchange or
draw over 60 ms. Exit returned to HDMI-5 in 354 ms by focus.
Both the TV and the soundbar stayed silent. No title opened.
Appearance of the new bars on the panel is unconfirmed.

The CPU display counter recorded a call of at least 60 ms on
each transition. [One turn](../../base/src/slide.rs) can submit
several pictures while writing a page. A separate read after
Exit showed that of all 95 immediate posts and six synchronous
slide submissions since startup, none had taken 60 ms. Their
maxima were 31 microseconds and 31.217 ms. Use [step intervals
and individual calls](menu-rows.md#finding-delays-during-page-entry)
to interpret the longer outer call. A skipped canvas update can
also mean there was no changed image to submit.

## USB albums with subfolders

On `0b869a9e010c` a subfolder beside music made the page a mixed
collection. That hid Play and Shuffle. Choose the track layout when
all files are songs. Folders open separately. A folder with other
media keeps the gallery. Actions tell the renderer which symbols to
show for music, videos and photos while waiting for pictures.

On the host, a folder beside 120 songs stayed out of the queue.
The last group still selected song 120 of 120. Focus changes
between an action and a subfolder redrew the same pixels as a
complete repaint. In the guest for `84e9ca364d32` the virtual
remote found a folder, four songs and a cover in the gallery.
Under Music it opened the subfolder and returned to the same row.
Up twice reached Play. The [four-song album](#music-files-on-usb)
of digital silence returned to Play after 19.11 guest seconds.
Back released the FAT32 volume. Its image was unchanged.
Physical file playback and audible output remain open.

## Receiving the Jellyfin shelves together

After the server accepts the library request, Recently Added can
run alongside the other lists. Player allows one extra request
at a time and keeps the same deadline. With no thread available,
it reads the lists in order. A busy server or permission limit
can leave Recently Added empty. An explicit revocation from
that request or the audiobook check ends the session.

The stand-in server withheld Resume and Recently Added until
it received both. The old client timed out. The new client
returned the expected page on both the host and the ARM guest.
Status 403 or 503 from Recently Added kept the account. Status
401 removed the saved sign-in, including after reopening Player.
These checks used a disposable login.

On the reference TV, `84e9ca364d32` reached Continue Watching
in 1,223 ms from the source picker. The [previous visit](#the-progress-pages-on-the-reference-tv)
took 1,651 ms. Each is one measurement, including the remote
round trip. Server load and cached data can vary. Player's peak
virtual size was 15,336 KiB. Back restored Jellyfin in 334 ms
and Exit returned to HDMI-5 in 357 ms. All 45 measured transition
intervals took one refresh each. The longest individual display
call was 24.804 ms. No titles opened.

## Fitting a 4K PNG from USB

The first USB reader stopped at five MiB or 2,073,600 pixels.
A full 3840 × 2160 RGBA image and a second RGB copy take
more than 55 MiB together, before reading the file or preparing
a tile. Player has 64 MiB for everything.

The [reader](../../player/src/png.rs) now restores rows as they
arrive, after they pass the 32 KiB history needed by the
[decompressor](../../player/src/png/inflate.rs). It combines
each rectangle into one output pixel, including thin lines that
sampling one point would miss. The previous row, color sums and
a bounded batch of rows take the place of the two large copies.
Keep the [USB file limit](../lumo-player.md#usb-drive) at ten MiB.
The smaller limits on artwork requested from servers stay in place.

The host opened an 8,366,897-byte RGBA file, 3840 × 2160. Its
top half had red and half-transparent green. Every other column
on the bottom half was transparent. The test compared every output
pixel in both the 782 × 440 tile and 1920 × 1080 viewer. Under
a 64 MiB address limit, the optimized host test peaked at
34,172 KiB virtual and 27,924 KiB resident. The screen still
uses the viewer's resolution.

The ARM guest for `bb682e393827` opened that chart from a
read-only FAT32 image using the virtual phone. Player's peak
virtual size was 26,588 KiB before the full view and 31,740 KiB
afterwards. The four screen samples had red at 255, green at
128, blue at 128 and red plus green at 128 for yellow. Unused
channels were zero. Back released the drive. The drive image
matched its original hash. The guest cannot establish the speed
or picture of a physical drive on the TV.

## SubRip files beside USB movies

USB titles previously returned no subtitle tracks. The
[folder reader](../../player/src/usb/files/captions.rs) now
matches a SubRip filename to the longest matching movie name
in the current folder. An exact spelling takes priority over
a difference in capitalization. A match needs a regular file
on the same volume. The catalog holds names and file information
for this visit. Player opens the text only for a selected track.
The [track chooser](../../player/src/pages/details.rs) and
[timed lines](../../player/src/subtitles.rs) are shared with
Jellyfin.

The generated test had `Day 1.mp4`, `Day 10.mp4`, three
[caption files](../lumo-player.md#subtitles-on-usb) and two
unrelated ones. Before the change the first title had zero
tracks. It now offers SubRip, English and Spanish SDH. The
second title stays empty. The English track had the expected
line at two seconds, with no text at zero or nine seconds.
Closing the drive connection blocked a further read.

The ARM guest for `2c7267c6f9cb` passed the two file checks. The
virtual phone selected the second track and Play Without Sound.
The expected English line appeared in rows 964–1019. At the end
Player returned to the title. Back released the virtual drive
and its contents matched the original. The TV received the same
build. No physical drive was used for movie playback.

## Browsing and playing from a signed-in Jellyfin library

On `2c7267c6f9cb` the reference TV opened the first page in
1.15 s. The paired remote selected the second group in Movies,
Shows and Albums, a tile in that group and, for a show, a season
and an episode. Back restored each selection, including the same
group and library card. No notices appeared. Times include the
remote request and the read confirming focus. The movie and
episode matched their entries in the list.

| Visit | Opening the list | Opening the selected item | Back to the same tile |
| --- | ---: | ---: | ---: |
| Movies | 369 ms | 388 ms | 433 ms |
| Shows | 416 ms | 409 ms for the episode | 459 ms |
| Albums | 5,630 ms | 1,114 ms to the songs | 5,652 ms |

Albums and artists reached Player's 5,000-item limit. The server
total is unavailable through that version of Player. Songs
returned an error after 8.01 s. [Shelves](../../player/src/pages/shelves.rs)
kept one list, so opening the songs displaced the albums. Back
had to fetch up to 20 pages again. Player's resident high water
rose from 10,844 KiB after Movies to 12,060 KiB after Albums,
then 12,828 KiB including the music list reads.

For the playback check the remote opened an unwatched short film
from Movies. The TV was silent throughout. The title page expected
the original file. Delivery method and codec were unconfirmed.
Relative to an uptime read just before Play, the processor reported
1080p24 after 2.22 s and marked it visible after 2.61 s. Back at
40.71 s stopped the sample. At that point Base counted 921 pictures
written, 912 taken, 914 decoded, 901 shown and **zero left out**.
Stopping can leave pictures queued. There was no clock wait.
Player used 9,712 KiB of resident memory during playback.
No live log was collected. These counts cannot establish panel
quality, audible playback or completion of the film.

Player offered Resume on the local title after Back. The server
still listed the film as unwatched with no saved position.
Continue Watching was unchanged in size. Exit restored HDMI-5 at
1080p120 SDR with low latency on. Both accounts remained saved.

## Checking thirty home videos

A visit to Short Videos on `2c7267c6f9cb` checked 30 Immich
title pages across seven groups. The video reader checks the
file served by Immich before Play. Thirteen titles stopped at
the outer MP4 boxes. The test stopped at each title and used
Back to confirm the selected tile. No pictures were played.

The [file reader](../../player/src/mp4/boxes.rs) in
`04bb6f53ec57` accepts an empty media box before the real data,
an identical second index and a trailer after a complete movie.
A second index differing in one byte failed the new test before
the comparison was added. Player checks it in 4 KiB chunks.
A truncated movie box, conflicting indexes and multiple nonempty
media boxes remain refusals. Five checks passed on the host and
in a single ARM guest start. The update replaced only Player.

The TV rechecked just the thirteen previously rejected positions.
Eight reached the H.264 width check, four needed rotation and
one failed the check on the spacing between sound and picture.
None became playable. These results do not establish which kind
of extra data was present. Positions assume stable server ordering.
The second column of results carries forward the other 17 checks.

| Reason on the title page or in the fixed diagnostic | First 30 | After rechecking 13 |
| --- | ---: | ---: |
| Play offered | 4 | 4 |
| Outer container | 13 | 0 |
| H.264 width | 4 | 12 |
| Rotation | 5 | 9 |
| H.264 height | 2 | 2 |
| Frame rate | 1 | 1 |
| Sample table | 1 | 1 |
| Sound and picture interleave | 0 | 1 |

The file headers of the 23 titles with a wrong width, height or
rotation were read in a later visit, without playing them:

| Reason | Coded size | Titles | Pictures per second |
| --- | --- | ---: | ---: |
| Width | 2224×1088 | 8 | 10–15 |
| Width | 3840×2160 | 4 | 59–60 |
| Rotation | 1440×1088 | 4 | 15 |
| Rotation | 1920×1088 | 5 | 30–58 |
| Height | 720×1280 | 1 | 30 |
| Height | 1920×1440 | 1 | 30 |

All eight of 2224×1088 and two of the four in 4K also need a turn.
A generated film of 2224×1088 at 15 per second then went to the
decoder on the TV. Of 46 pictures sent it decoded one and showed none.
The chip's program only sets up H.264 of up to 120 by 68 blocks of 16
dots, so 1920×1088 is its limit and not just the largest size tried.

Median selection to title was 418.5 ms in the first group of
checks and 418 ms in the second. Back always restored the tile.
The second visit reached a resident high water of 10,112 KiB.
Both accounts remained saved. Exit returned to HDMI-5 at
1080p120 SDR with low latency on.
