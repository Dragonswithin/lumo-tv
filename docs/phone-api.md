# Phone control on Lumo TV

## Phone Control on the bare system

December 29, 2026. The current service is [lumo-phone](../phone/src/lib.rs).
It asks Base and Network for live state. Its [request dispatcher](../phone/src/api.rs)
and [Android contract](../phone/tests/LumoPhoneContractTest.kt) describe
the implementation. The emulator comparison below predates this service.

| Request | Current behavior |
| --- | --- |
| Device information and power state | Readable on the local network without pairing. Changes still require permission. |
| Pairing start, pair and cancel | The TV alone displays the PIN. [Phone Control](../phone/src/pages.rs) lists paired devices and lets a viewer remove one. Assistant rights are separate. |
| Settings and keys | A paired remote can use the settings and key interfaces. Only available [live values](../phone/src/settings/values.rs) appear. Invalid or stale changes are refused. |
| Closed Captions | During a supported Lumo Player film, `closed_captions/closed_captions_enabled` follows its text track. CC opens the same track list as Up. Other sources keep their own caption controls. |
| Inputs | [Input Control](../phone/src/inputs.rs) lists the physical sources and available optional inputs. Hub uses `lumohub` and the receiver uses `chromecast`. Opening Hub waits for its first page. |
| Apps | `GET /app/list` reads installed apps. `GET /app/current` identifies the presented app. `PUT /app/launch` opens an installed app by ID on a compatible Base. Neither path accepts an arbitrary URL. |

### Control without Wi-Fi

Pair the phone over the home network first. In **Menu → System → Phones**,
turn on **Control Without Wi-Fi**. It starts off. The input-device switch is
independent. Keep Phone Control and Quick Start enabled to wake the TV by
Bluetooth. After pairing, you can turn off Network. Phone Control then
accepts the paired phone over Bluetooth only, without IP listeners or
network announcements. Switching Network on or off closes the current
connection. Reconnect with the same TV pairing. Eco Mode powers the TV down.

A paired controller reads `GET /lumo/bluetooth` on either connection.
Read it again after reconnecting on the network. There is no PUT.
An assistant or an unpaired client cannot read it.

| Response | Meaning |
| --- | --- |
| `URI_NOT_FOUND` | The Bluetooth extra or this TV feature is absent. |
| `ITEM` contains only `ENABLED: false` | Control is off or the worker is unavailable. Forget the saved endpoint. |
| `ITEM.ENABLED` is true | `ADDRESS` is the TV's static random LE address in uppercase colon-separated octets. `ADDRESS_TYPE` is `random`, `PSM` is 129 and `VERSION` is 1. |

The address belongs to the household. Keep it out of logs and renew it
on a household reset. The TV advertises service
`64b0f7d5-93a2-42e0-90e9-3b7d89898a3a` without a device name or model.
A phone with a saved endpoint can connect directly.

One LE credit-based L2CAP channel carries the existing TLS connection.
Begin with TLS, use the usual pinned TV certificate, Host header and token,
and send requests in order. Respect the negotiated SDU size up to 512 bytes.
Split or join data as needed. A packet boundary has no HTTP meaning.
Use Content-Length to read a complete JSON response. Successful Bluetooth
replies to the power status, key and touchpad endpoints omit Content-Type and
Cache-Control to fit in fewer radio packets. Network responses are unchanged.
Open the channel within eight seconds of connecting. Send the first
authenticated request within five seconds of opening the channel.
After a recognized session ends, the phone has eight seconds to open
another channel on that link. An unrecognized session ends the link. This channel
accepts a single paired controller and provides no pairing operations.
Turning off the switch or removing that phone ends the stream. After a
disconnect, never replay a key whose delivery is uncertain. Casting and
the soundbar's own controls still need the network.

### Volume keys

A paired controller can read `GET /lumo/volume` over the network or
Bluetooth. The same access rules apply as for `GET /lumo/bluetooth`.
There is no PUT. A successful reply has `ITEM.VERSION` equal to `1` and
one of the following values in `ITEM.TARGET`.

| Target | What a volume key controls now |
| --- | --- |
| `TV` | The TV level for its speakers or a variable analog output. |
| `SOUNDBAR` | The active HDMI-CEC soundbar on the return channel, even if it reports no level. |
| `NONE` | No adjustable output, standby, or a visible power warning that consumes the next key. |

Optical and fixed analog outputs have their own levels. With TV speakers
off and no active HDMI soundbar, only Variable analog makes the TV level
effective. Turning off just the screen leaves volume controls available.

This is a live reading. If the bar disconnects while a key is held,
the next read follows the new route. The read never presses a key or
reserves an output. Keep using `/key_command/` and the existing audio
settings for volume and mute. If the read fails, the target is unknown.

### Player library

`GET /lumo/player/library` requires a paired controller. Assistants and
unpaired clients receive HTTP 403. A successful `ITEM` has `VERSION` 1 and
`STATE` equal to `CLOSED`, `ALLOW_ON_TV` or `READY`. Only an open Player adds
`VISIT` (32 lowercase hexadecimal digits) and `NEXT` (a positive sequence
number). Check every five seconds while the library is visible.

On a deliberate tap, send `PUT` with `VERSION` 1, `VISIT`, `SEQ` equal to
`NEXT` and `OP` equal to `ASK`. This asks the TV to display a question.
Change [Library Access](lumo-player.md#library-access-for-phones) on the TV
with the arrow keys and OK. Ordinary controller key presses work over both
transports. The API has no direct command to grant or revoke access.
The reply has `VERSION`, `SEQ` and `STATE`. A lost reply can be read with
`GET /lumo/player/library?VISIT=v&SEQ=n` for up to 30 seconds. A duplicate
does not open another question. Clear local results when the visit changes,
on disconnect or when access ends. Two controllers can have live visits.

Use the same request envelope for these operations. Keep requests within
4,096 bytes. A response with `STATE` equal to `PENDING` releases the
connection. Poll the same visit and sequence after 500 ms and then once
per second for up to 30 seconds. A replacement discards the previous read.
An identical sequence cannot start work twice.

* A definite refusal by the TV returns `STATUS.RESULT` equal to `SUCCESS`
  and `ITEM.STATE` equal to `BUSY`, with VERSION and SEQ. This is a final
  answer for that sequence. A repeat reads the same refusal.
* Once a sequence is reserved, a missing reply from Base gives `PENDING`.
  The change may already have happened. Poll that sequence to find out.
* The error `STATUS.RESULT` equal to `BUSY` means the request was never
  accepted. No sequence was reserved. Polling it gives `STALE`.

| OP | Additional request fields | Result |
| --- | --- | --- |
| LIST | REF, OFFSET, LIMIT | PAGE with LIST, ROWS and NEXT_OFFSET |
| SEARCH | Source REF, QUERY, OFFSET, LIMIT | PAGE with the same fields |
| TITLE | Item REF | TITLE with ROW and ABOUT |
| ART | Item REF | ART with JPEG, only over Wi-Fi |
| PLAY | LIST, REF, MODE equal to START or RESUME | STARTED with the current playback ID, or null for a photo |

Begin with `REF` equal to `ROOT`. A row has REF, KIND, NAME, SUBTITLE,
DURATION_MS, RESUME_MS and FLAGS. Use only the operations listed in FLAGS.
Times and the next offset may be null. Use offsets 0 through 5,000 and
queries of 1 through 128 characters with at least one non-space character.
Ask for up to 20 rows on Wi-Fi or 8 on Bluetooth. Replies fit in 16 KiB
or 4 KiB respectively, with the exception of ART. Always use the returned
offset for the next page.

Offset zero starts a fresh list or search. Later pages use the same
snapshot for up to 60 seconds after the last page read. Player retains
only the newest snapshot for each of two controllers, up to 4 MiB each.
Larger lists and evicted snapshots load again. Drop duplicate references
and follow NEXT_OFFSET even if the order changes. The five-second status
read keeps the visit open. After 30 seconds without activity the TV
releases the cursor and any drive it held.

LIST and REF are opaque 32-digit lowercase hexadecimal strings belonging
to one controller visit. Each visit retains eight lists with up to 200
recent references each. On STALE, read the parent again. An unavailable
or hidden item gives UNAVAILABLE. Closing Player, changing the signed-in
source, locking Player or withdrawing access invalidates pending results.
Keep names, queries and results out of logs.

TITLE, ART and PLAY check the live library. Request one cover at a time
after its row stays visible for 300 ms. JPEG is padded base64, at most
160 by 160 pixels and 24 KiB decoded. The whole ART reply fits in 34 KiB.
ART over Bluetooth gives UNAVAILABLE, including a poll of a Wi-Fi request.

Send PLAY only on a tap. Ask on the phone before replacing a playing or
paused item. An accepted PUT gives the TV ten seconds to complete the
change, even if the phone disconnects. Polls only read the result. The TV
checks membership, prepares the title and page, then saves the old position
and stops the old item once. It starts the selected row only after showing it.
Volume and mute keys leave the change running. Any other key, a blocked
screen, loss of permission or the end of the Player visit cancels a pending
choice. Another PLAY cannot replace a pending one.

`ITEM.STATE` equal to `BUSY` means the TV cannot switch yet, for example
during loading, a seek or a
track change. If opening the new item fails after the switch, the old one
stays stopped and the request returns UNAVAILABLE. STARTED requires the new
item's playback ID, except for photos. After a lost answer poll the original
sequence and check `/lumo/player`. Never submit a second PLAY to recover it.

### Touchpad

A paired controller can use `/lumo/pointer` over Wi-Fi or Bluetooth.
An assistant or an unpaired phone cannot use it. `GET` returns
`ITEM.VERSION` equal to 1 and `ITEM.AVAILABLE` for the current screen.
Check again when the screen changes. `URI_NOT_FOUND` means the TV
does not support this feature.

The touchpad works on the input cards, ordinary menu lists, Lumo Hub and
[Lumo Desktop](#the-touchpad-in-lumo-desktop).
It stays out of PIN and text entry, Bluetooth setup, Lumo Player, other
apps and the HDMI picture itself. In standby or on an unsupported screen,
the TV still returns version 1 with availability set to false. These
reads neither wake the TV nor postpone automatic power off.

Send a `PUT` with `VERSION` 1, a random unsigned 32-bit `VISIT` for
each opening of the pad, a positive `SEQ` starting at 1 and an array
`EVENTS` of up to 32 entries. Use whole numbers and send batches in order.

| `T` | Other fields | Action |
| --- | --- | --- |
| `M` | `DX`, `DY` | Move by this many pixels over about 50 ms. |
| `W` | `DX`, `DY` | Scroll in units of 1/120 of a wheel step. |
| `D`, `U` | `B` | Press or release button 1 (select) or 2 (Back). |
| `X` | None | Cancel and release both buttons. |

The TV acknowledges a repeated sequence without applying it again.
A new visit releases the old one. While holding a button, send at
least one batch every 400 ms. An empty array keeps the hold alive.
One second of silence releases both buttons. The TV keeps only local
counts, movement distance and timing summaries. The phone cannot read them.

#### The touchpad in Lumo Desktop

`AVAILABLE` is also true while [Lumo Desktop](desktop.md) is in front, from its
first picture on and with nothing of the TV over it. `/app/current` then reports
`web.desktop`. With a menu over the desktop, the touchpad works the menu. The
requests are the same. In the desktop the touchpad is a mouse:

* Button 1 is the left and button 2 the right mouse button. Button 2 is not Back
  there. Back stays on its own key.
* `M` and `W` keep their units. Holding a button, `SEQ`, `VISIT` and the limit of
  one second don't change.
* `X` or one second of silence releases the buttons where the pointer is. A drag
  ends there and can't be undone.
* Using the touchpad counts as using the TV, like a mouse, and postpones
  automatic power off.
* Movements and clicks are never logged or shown to an assistant. The TV only
  counts them.

An older TV answers `false` while the desktop is in front.

### Typing in Lumo Desktop

A paired controller types with `/lumo/keyboard`, over Wi-Fi or Bluetooth. An
assistant or an unpaired phone can't use it. `GET` returns `ITEM.VERSION` equal
to 1 and `ITEM.AVAILABLE`, which is true exactly while
[the touchpad works in the desktop](#the-touchpad-in-lumo-desktop).
`URI_NOT_FOUND` means that the TV doesn't have this. Everywhere else on the TV,
keys and text go through `/key_command/` as before.

Send a `PUT` of at most 1,024 bytes with `VERSION` 1, a random unsigned 32-bit
`VISIT` for each opening of the keyboard, a positive `SEQ` starting at 1 and an
array `EVENTS` of 1 to 32 entries. The TV does all of them in order or none.

| `T` | Other fields | Action |
| --- | --- | --- |
| `S` | `TEXT` | Type 1 to 256 Unicode characters, whatever keyboard layout the desktop has. No control characters. |
| `K` | `KEY`, optional `MODS` | Press and release one key. `MODS` is an array of `CTRL`, `ALT`, `SHIFT` and `SUPER`, each at most once. |

`KEY` is one of these names:

- With or without `MODS`: `ESC`, `TAB`, `ENTER`, `BACKSPACE`, `DELETE`, `INSERT`,
  `HOME`, `END`, `PAGE_UP`, `PAGE_DOWN`, `UP`, `DOWN`, `LEFT`, `RIGHT`, `SPACE`,
  `SUPER` and `F1` to `F12`.
- Only with `CTRL`, `ALT` or `SUPER`: `A` to `Z`, `0` to `9`, `MINUS` and `EQUAL`.
  Plain characters are text.

`INVALID_PARAMETER` answers a wrong request. It also answers `CTRL` and `ALT`
together with a function key, `BACKSPACE` or `HOME`, because these end or leave a
desktop. `FAILURE` means that the desktop isn't in front, and `BUSY` that too much
is waiting or that more than 60 requests came in a second.

Until the desktop ends, the TV remembers the last `SEQ` of the last eight visits.
It answers a repeated batch with success and doesn't type it again. A long text
appears at about 480 characters per second, and what somebody does after it
waits for it. If a menu opens meanwhile, the rest is dropped.

Typing counts as using the TV. If the TV is about to turn off by itself, a batch
with only keys just keeps it on, like a key of a keyboard. A batch with text is
typed. What somebody types is never logged, counted or shown to an assistant.

### Pairing a phone

Open **Menu → System → Phones → Add a Phone**. With no remote, press
Input on the back, use Volume to reach Menu, then Input to open
it. Use the same buttons to reach System and the page. Select a page
title to go back. A new TV begins with this page, and **Not Now**
closes it there.

* **Use a Number** opens the network list. If Network is off, turn it
  on first. A TV already on the same network needs no change here.
* **Bluetooth**, only on the first page of a new TV, says that a first
  pairing over Bluetooth is a virtual setup exercise. On a TV, complete
  pairing on the home network before using Bluetooth control.

If Phone Control is off, turn it on at the end of **Phones** first.
Opening these pages never changes a switch. **Phones** also lists every
paired device.

On the home network, choose the TV in Lumo Remote and type the
code that appears on the TV. A request lasts two minutes. Each of
the first two mistakes gives another 30 seconds. Back, Exit,
Screen Off and standby dismiss the prompt. With no remote, press
Input on the back of the TV to dismiss the code. That press leaves
the selected input and menu alone. Ask for another code
after turning the screen on again. Dismissing a prompt lets another
phone try immediately without resetting the wrong-answer limits.

[Phone Control](../phone/src/pairing.rs) asks [Base](../base/src/tv/talk.rs)
to confirm and dismiss the matching prompt in one step before saving
a key. A failed replacement leaves the earlier key intact. Turning off
AI Assistants also blocks a pending assistant before it gets a key.
The phone API is unchanged. An older Base has no request check. In
that combination Phone Control verifies a lit screen with a prompt
and sends its screen mark back on dismissal. This cannot detect every
change between two similar screens. Update both parts together.
The [pairing checks](changes/player-install.md#confirming-the-active-phone-prompt)
cover a dismissed request and a new phone in the isolated guest.

### A temporary error reading paired devices

With the updated Phone Control service, a failed read at startup
leaves the stored list alone. A request with a key receives `BUSY`
while the TV cannot check the list. It gets no private data or
control. A request or opening Phone Control can retry a read once
in five seconds. There is no idle polling. The assistant setting
can recover separately. An unreadable or malformed switch keeps
assistants out.

A successful read restores the stored phones without another PIN.
A damaged record affects only that device when other records are
readable. **Phones** shows **List unavailable**
during a read failure. Wait five seconds and open the page again.

If control is needed while the file is unavailable, a viewer can
turn on **Temporary Pairing** in **Phones** with the rear buttons.
Only phones can pair this way. A PIN is still required. Turning the
switch off dismisses a pending code. The service leaves the list
fixed during a PIN prompt. After a temporary pairing, only temporary
phones work until the TV restarts. The saved list stays untouched
and returns on the next successful start.

### Replacing a lost phone

In **Menu → System → Phones**, select the lost phone and choose
**Remove**. The first choice on that page is **Cancel**. An assistant
has a page of its own before that question. This leaves the TV
name, certificate, network, other devices and settings alone. Another
paired remote can also use the existing device removal action.

Once removal succeeds, the lost phone's old key and any open renewal
for that device stop working. Pair the new phone with a fresh code.
If the TV cannot save the removal, the old phone still has access.
A disconnected phone stays paired until you remove it.

### Caption control

The [caption switch](../base/src/tv/hub/player/movie.rs) offers
Off and On when the playing or paused movie has a usable text track.
On restores the last track selected for this movie, otherwise the
server's usual readable track or the first readable one. It needs
loaded cues. A gap between lines leaves it on. Off clears the words
immediately. A new movie, including a replay, invalidates the old
settings hash. The movie receipt stays between Base and Phone Control.
No CC control is inferred for HDMI, Cast, browser apps or a TV tuner.
On an earlier Player without the optional report, use its track menu.
The [M60-D1 test](changes/player-install.md#captions-from-a-paired-remote)
switched captions off and back on at 1,941 ms without moving the
paused film. Text placement still needs a panel check.

### Identifying the foreground app

The [live identity](../phone/src/inputs.rs) is `ITEM.TYPE = T_APP_V1`.
`ITEM.VALUE` contains `NAME_SPACE`, `APP_ID` and a null `MESSAGE`.
The service confirms the source and the app from one Base reply.

| Namespace | Example IDs | Meaning |
| --- | --- | --- |
| 8 | `hdmi5`, `chromecast` | A source. The latter identifies the receiver input only. |
| 3 | `lumohub`, `lumoplayer`, `app.scores` | A presented Hub page, Player or local package. |
| 4 | `web.photos` | An installed Web app whose first frame has reached the display. |
| 4 | `web.desktop` | [Lumo Desktop](desktop.md), from its first picture until it is paused or closed. |

Only the desktop also has `ITEM.NAME`, **Desktop**, because `/app/list` does
not contain it. A phone can see that it is open but cannot open it.

`devices/current_input` reads **Lumo Hub** from selection through startup,
menus and playback. The selected row of `devices/current_inputs` remains
`lumohub`. Opening a phone shortcut selects Hub too. When the app closes,
its card is focused. Back on the first Hub page stays there. Home or Exit
goes to that page. Choose an HDMI source explicitly to watch it. A sender
that selected Cast can restore Hub when the session ends.

If Hub is unavailable at startup, the input chooser waits for a selection.
The current input string is empty and no row is selected. The setting
still has its normal hash for choosing an available source.

While covered by a menu, PIN or source picker, during private entry,
while opening, in standby or with the screen off, the value is null.
No title, counter, URL, credentials or session address accompanies an ID.
Older builds without this field return `URI_NOT_FOUND`.
A stale or inconsistent source cannot confirm another app.
In the isolated [Android contract](../phone/tests/LumoPhoneContractTest.kt),
the v1.7.0 client selected HDMI-5, Hub and HDMI-1 over paired HTTPS
and read the expected identity each time.

A paired controller can read `GET /app/list` without leaving HDMI
or opening the Hub. Each entry in `ITEMS` carries `NAME`, `TYPE`
(`T_APP_V1`), `ENABLED`, `LOCKED` and the same `VALUE` object used for
a launch. Native Player, local Hub packages and installed Web apps
appear even before their first launch. A disabled app or one behind
a PIN stays visible but cannot be opened by shortcut. Hub and Cast
are inputs. Store offers, diagnostics, logins, pins, keyboard text and
the active library are outside this list.

`ITEMS` has at most 221 entries: Player, twelve Hub packages, eight
Web apps and 200 streaming apps. Until December 31, 2026 the limit was
21 on the TV, in Lumo Remote up to 1.9.0 and in Lumo CLI. A client with
that limit refuses a longer list and can open an app only from a button
that it had saved before.

`COMPLETE` is false when an installation record could not be read
reliably, or when an entry had no valid name or ID and was left out.
Keep partial results separate from an authoritative empty list. Older builds return `URI_NOT_FOUND`. Every request checks the
current local installation. A subsequent launch still requires a
fresh, unlocked card on the first page. The list does not change when
someone reorders the Hub cards in Settings. There is no installation
or write method.

### Installed apps in Lumo CLI

[Lumo CLI](https://github.com/Dragonswithin/lumo-cli/commit/adb1aeb941306aa44756136b3ae6a8985cd14e04)
and its MCP server use the same list. `lumo-cli apps` and
`tv_find_apps` read even when HDMI is selected. On `3b77b8530a63`
the command and a new read-only MCP session agreed on all four names,
enabled states and locks. A search for “player” returned one match,
Lumo Player, enabled and unlocked. HDMI-5 stayed at 1080p120 SDR.
This check did not launch anything.

`lumo-cli launch lumoplayer` and `tv_launch_app` first read
the installation again. A slow Web launch gets at most one request.
After a busy reply, the client only follows the foreground while
Hub stays selected. Names and locks do not persist between searches.
Stock TVs that lack the list use catalog entries and saved shortcuts.
Those entries do not establish which apps are installed.

### Opening an installed app

A successful `GET /app/current` only proves that Base can report
the current app. Some versions lack the command for opening one.
Phone Control checks for that capability before sending an order.
When it is missing, `PUT /app/launch` returns `URI_NOT_FOUND` and
leaves the current selection alone. Use the ordinary Hub controls.

On a compatible Base a paired controller can send `PUT /app/launch`
with an installed program or Web identity as `VALUE`. For example, after
installing Scoreboard in the local store, send

```json
{"VALUE":{"NAME_SPACE":3,"APP_ID":"app.scoreboard","MESSAGE":null}}
```

Use the input menu to select HDMI, Chromecast or Hub. A shortcut
accepts no URL, deep link, installation or account action. It can
start from an available input, the first Hub page, Streaming Apps or Manage apps. Use
the ordinary navigation and PIN prompt for a lock. It closes an open
streaming app first. It leaves every other active app, a private sheet
or a blank screen alone.

[Base](../base/src/tv/hub/shortcut.rs) prepares the exact enabled
row, with a new display ticket after adding local Web and Player
choices. Only a separate confirmation from the same paired connection
can activate that row. A key press, new lock or stale ticket stops
the shortcut. [Phone Control](../phone/src/launch.rs) rechecks the
pairing before confirming once. Other connections can still send keys.
It reports success only for the requested foreground app. An app
already on screen stays at its current position. A slow first frame
can still arrive after the four-second wait. Read `/app/current`
before retrying.

The isolated JVM test with Remote v1.7.0 refused a missing package,
launched it from HDMI-5 after installation and kept its selected button
on a second request. Back returned to the app card and Exit went to
the first page. Hub stayed selected until the phone explicitly chose HDMI-5.
On the [M60-D1](changes/player-install.md#phone-control-on-the-tv)
the paired client opened Player with an empty account in 397 ms.
The keyboard hid the foreground ID. The second launch preserved
the selected row. With the [app list](changes/player-install.md#opening-player-from-installed-apps)
the Android 17 remote also offered a pin before launching Player
and the TV reported Player within 840 ms of a test tap. Check Web
startup and Home Assistant's handling of the list separately.

[Lumo Remote](remote.md#lumo-hub-on-the-base) can choose Hub as an
input and operate its pages. The earlier stock shortcut check only
queries the current app on a SmartCast input. Keep those source IDs
distinct from the Lumo inputs. [Home Assistant Core](changes/hub.md#finding-lumo-tv-in-home-assistant)
found the service, paired and operated Hub in isolation. Check the
physical network, firewall, lost-phone recovery and caption settings
separately. A subtitle track selected within Player is app-specific.

### Following a store installation

The [paired Android test](../phone/tests/InstalledAppsContractTest.kt)
uses the same manifest reader as Base, with a private Hub folder
owned by the lab user. The earlier lab read discarded the inventory
before answering. No test path or choice of owner is added to the
installed service.

On December 29, 2026, Remote `0352b6b` paired over HTTPS with
Phone Control, Base and Hub on an isolated network. Quick Count
was absent before installation. The next read after Turn off still
listed the app and refused its shortcut. Turning it on restored
the name and launch from HDMI. Opening it again kept the selected
button. Removal dropped it from the report. The old shortcut left
HDMI selected in that earlier build. On the separate Hub input,
Remote `c2734f7` passed the same installation and removal checks.
Hub stayed selected after Exit and the unavailable shortcut. The phone
then chose HDMI-5 explicitly. This exercises the client methods on the
JVM. Android redraw time and stock firmware need separate checks.

Run the focused check from a checkout beside Lumo Remote with
`make check-base-remote LUMO_REMOTE_REV=c2734f7 LUMO_PHONE_CASE=installedAppsFollowTheStore`.
The default Remote tag predates these methods.

### Apps on the Shortcuts page

On Android source `8489d1a`, the grid opens **Shortcuts** with the
TV report below the saved buttons. It shares one read with **Add
shortcut** and **Installed apps**. The next check starts ten seconds
after a successful reply. Closing these pages or stopping the activity
ends the checks. The [installed phone version](changes/player-install.md#opening-player-from-installed-apps)
uses the longer route through Add shortcut.

Shortcuts leaves the order and names of saved buttons alone. It
deduplicates by ID, so an input can have the same name as a stock
program. A complete Lumo report can confirm a missing app. A partial
answer cannot. A disabled or locked app explains why it cannot open.
An unpinned app has its own Open and Pin controls. Neither a catalog
suggestion nor a previously seen program is an installed-app report.

On December 29 the Android JVM, lint and release build passed. In a
focused host run with the [store fixture](../phone/tests/InstalledAppsContractTest.kt),
an Android client paired over HTTPS. Both the unpinned list and
the saved button state followed Quick Count through absence, install,
disable, enable and removal. The button stayed separate from the
reported rows. Android layout, lifecycle events on a handset and
physical stock firmware still need observation.

### When part of the app list is missing

On `93e3055` a Web app folder with a missing title was silently
skipped. The report still said complete. A phone could mistake that
for removal. The development reader marks such reports partial.
It keeps the other rows. The scan still opens at most twenty entries
and returns at most eight Web apps. One look ahead checks for another
directory entry. Either limit cutting off the result makes it partial.

Lumo Remote `add9f8c` offers **Retry** on a partial report. It
keeps saved buttons, checks again before opening and distinguishes
a missing entry from a confirmed removal. On stock SmartCast,
available information depends on the input and current app reports.

With `c7f556a` the [paired test](../phone/tests/InstalledAppsContractTest.kt)
read Weather while the disabled Films folder had no title. Restoring
its title made the report complete and included Films as disabled.
Removing that folder left a complete list without Films. The
shortcut could not open it in any of the three states. These checks
used a private folder, Phone Control and a Kotlin client in an
isolated network. Check Retry on Android and the TV after updating.
Revert the inventory changes to restore the previous list behavior.

```sh
make check-base-remote LUMO_REMOTE_REV=c7f556a LUMO_PHONE_CASE=installedAppsKeepAPartialWebList
```

### SmartCast after HDMI

The stock current-input name on this firmware can still be the
previous HDMI port after an app opens. The selected row of the
input list follows the change. A status check based on the old
name can miss a native app for the entire visit.

On sets listing SmartCast as an app input and lacking Lumo Hub,
the Android client reads the list in place of the short name.
The poll interval is unchanged. The list reply is larger. Only a
selected SmartCast row permits a subsequent foreground app read.
On a return to HDMI, an old app report must stay out of the list.

An Android JVM check simulated a stale name in both directions.
Remote identified the app on the first poll, then made just the
input-list read on return. A Hub TV retained its short read.
The later Android source also recognizes a running catalog service
under either supported numeric namespace. **Seen running on this TV**
uses one existing button if its target still matches. The remote
keeps only the numeric ID in memory for the paired TV. The Home
screen, arbitrary browser pages and unknown service numbers stay
out. This is separate from an installation report. Simulated
responses tested both namespaces, the return to HDMI, another
pairing, a changed target and an already pinned service. There was
no physical stock trial. Apps the TV never reports remain unknown.

### Waiting for a Web app

A first Litefin frame on the reference TV took 5.56 s. After
`BUSY` on an installed Web shortcut, the newer Android source
checks `/app/current` every half second for up to four more seconds.
It sends the launch only once. The requested ID must match, the
shortcut must still be available and the TV must still be on Hub.
A different input ends the wait. Native Player uses the usual
launch response. Local Android tests cover the late frame, a
different app and cancellation. This change awaits a phone update.

## Earlier manager comparison

**M60-D1 · SmartCast 11.0.120.1-1 · December 22, 2026 · emulator only**

Lumo Remote, Home Assistant and other remotes ask the TV through one
interface. The stock program behind it is [`manage`](apps/manage.md), and Lumo's is
[one manager](../home/service/README.md) for everything. This page says which
requests it answers, where it differs on purpose and how both were compared.
[Remote control](remote.md#lumo-home-control-contract) describes the part that Lumo
Home handles itself.

This comparison used the earlier Home manager in a guest.

## The requests

| Request | What a phone does with it | What Lumo does |
| --- | --- | --- |
| `/menu_native/` | Lists and changes the TV's settings | Has all 271 entries in 62 menus, in English, Spanish and French. A value always comes fresh from the TV. |
| `/key_command/` | Presses keys and types text | Knows all 150 keys of this TV. A text arrives as a whole or not at all. |
| `/state/device/power_mode` | Asks whether the TV is on | Answers anyone in the home network, as the original does. |
| `/state/device/deviceinfo` | Finds a known TV by its serial number | Answers anyone, but [with less](#where-lumo-differs-on-purpose). |
| `/app/current` | Shows what is open | Names the app, or the input that is on the screen. |
| `/app/launch` | Opens an app or a web page | Looks up the address and hands it to the TV. See [apps](#apps). |
| `/pairing/` | Asks for a permission | Shows a PIN on the TV and gives the phone a key of its own. See [pairing](#pairing). |

Everything except the two `/state/` questions and pairing needs a paired phone.
Anyone else gets the HTTP status 403 and `REQUIRES_PAIRING`.

Lumo keeps no copy of a setting. A change names the value that the phone has
seen, by its number (`HASHVAL`). If the value has changed since, Lumo refuses
the request and the phone has to look again.

**The TV does not always know its own input.** Asked for the current input, it says
"unknown" once it has slept, and it still names the old one when an app has just
opened. The original manager remembers changes and names the right input, but
after a sleep it goes on locking what only an HDMI input has. Lumo looks at the
TV's list of inputs instead, which is right in both cases.

## Pairing

A phone pairs as before: it asks, the TV shows a PIN, and someone types it into the
phone. **Phones from before Lumo stay paired,** because Lumo reads the original's list
at each start.

| Request | What the phone sends | What it gets |
| --- | --- | --- |
| `start` | Its name and a name for itself that never changes | The PIN appears on the TV. The answer has a number for this attempt. |
| `pair` | Both, the PIN and that number | A key for all further requests |
| `cancel` | The same without a PIN | The TV closes its window |

A program with `"DEVICE_KIND": "assistant"` in its first request is [an AI
assistant](assistants.md). Its key opens a path of its own and nothing else.

The window closes after two minutes and after three wrong PINs. Then nobody can try
again for 90 seconds, and longer each time this happens. Lumo saves a fingerprint of the
key, not the key. [More about it](../home/service/README.md#who-may-ask-what).

## Apps

**Most streaming apps are web pages.** A phone sends the number of an app, and
the TV has a list of the addresses. VIZIO wrote that list. Lumo reads it from
the TV for each request and has no addresses of its own.

- **Terms.** Lumo opens an app only after the owner has accepted the TV's terms
  for apps. It never accepts them for the owner.
- **VIZIO's own pages** for free TV send VIZIO what is being watched. Lumo
  refuses them until the owner can decide about that on the TV.
- **Picture recognition.** Lumo asks the TV to pause it before an app opens. The
  original does that too and starts it again on HDMI. Lumo never starts it.
- **Addresses.** A phone can open a page of its own. Lumo only passes on web
  addresses, and none to a program such as Netflix.
- **Casting** from an app on the phone goes through the Cast receiver and is not
  part of this.

## Power

**In the guest a phone could turn the TV on again only in Quick Start.** There the
TV sleeps and goes on answering. In Eco Mode its main board loses power, and the
manager with it. The TV's own power setting decides this, not the manager.

Falling asleep takes a while. Six seconds after the key the TV still said that it
was on. A second key at that time got its answer only after seven seconds. Two
quick presses of a key that switches both ways left the TV on.

In the end it says that it is off up to a second before it can take a key again. It
can drop one that comes in between, and the phone would wait half a minute for its answer.
Lumo keeps the key back until the TV is ready.

After a restart the TV answers questions before it can take a change. Until then Lumo
refuses changes as `BUSY`.

## Where Lumo differs on purpose

| Request | Original | Lumo |
| --- | --- | --- |
| A known phone pairs again | Its old key ends with the request | Its old key works until the new PIN is confirmed |
| Wrong PINs | The fourth closes the window, and the next attempt can start at once | The third does, and then there is a pause |
| `deviceinfo` | Also gives anyone VIZIO's number for the TV and its advertising number | Leaves both out |
| Give a setting its first value (`RESET`) | Damages memory that the TV's programs share. Two changes later no manager works until the TV restarts. | Refuses. Known clients do not send it. |
| A key that the TV does not have, in a text | Leaves it out and reports success | Refuses the whole text |
| An app without a known address | Reports success, and nothing useful opens | `APP_NOT_FOUND` |
| An app before the terms are accepted | Opens VIZIO's home screen and reports success | `APP_NOT_AUTHORIZED` |
| A request that it does not understand | Sometimes opens VIZIO's home screen, sometimes answers with a web page about its own error | `INVALID_PARAMETER` |
| A change that the TV accepts but does not carry out | Gives the number of the wish | Gives the number of the value that the TV has |
| Color settings of an HDMI input after the TV has slept | Locks them until someone chooses another input | Keeps them usable. The TV took each change. |
| Game Low Latency off for [a PC](../home/service/README.md#the-picture-of-a-pc) on HDMI 1 to 4 | Allows it, and the picture breaks | Locks the setting while the picture needs it. HDMI-5 is always free. |
| Ad replacement | Shows it as off while viewing data is off | Shows what is set |
| Two Spanish and French time zones | Runs both names together, so no phone can choose either | Keeps them apart |

**The advertising number.** Both managers accept its reset. The original makes a new
number. Lumo has none to replace, because it gives nobody such a number.

Lumo also numbers its menus in another way. No client uses the number of a
menu, only the one of an entry, and those agree.

## How both were compared

A program in the disconnected guest plays the phone. It sent the same 1,815
requests to the original manager and to Lumo's, each on a fresh copy of the TV.
Every field of every answer was compared. Each difference needs a written
reason, and a reason that nothing needs is an error as well.

| What | Result |
| --- | --- |
| Reading | All 271 entries, one by one, by menu and as a whole, in three languages |
| Changing | 133 entries, most of them one step and back, then read again |
| Everything else | Keys, power, inputs and apps, and requests that make no sense |
| Differences without a reason | None |
| Time for all answers, by the guest's clock | 172 s with the original manager, 68 s with Lumo's, side by side on one busy computer |

Afterwards every file on the TV's system partition was the original one again.

**Not compared.** Joining a Wi-Fi network, the size and position of a picture
and streaming itself need more than the guest has. A restart and the factory
reset would end or erase it. Lumo hands them to the TV in the same way. What a
reset [has to do with Lumo installed](roadmap.md#what-the-tv-asks-of-the-manager)
is not built yet.

The checks that need no TV run with `make test-home`. The made-up TV for them is
in [synthetic.rs](../home/synthetic.rs).

## Gaps at the time of that comparison

- **What the TV asks.** Streaming apps, the first setup and more of the TV's own
  programs [use the manager too](roadmap.md#what-the-tv-asks-of-the-manager).
- **A page for the paired phones.** Nobody can see or remove one on the TV yet, except
  the client of an [optional part](../home/assistant/README.md).
- **A newer list of addresses.** Lumo reads the TV's list and does not renew it.
