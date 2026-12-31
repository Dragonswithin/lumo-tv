# The base of Lumo TV

Lumo TV runs the M60-D1 from its [locked startup components](../docs/board.md#never-change).
The loader, Linux 3.10, `init`, drivers and chip firmware stay in place.
Lumo's own Rust programs provide the TV functions after startup.

**The reference TV runs [Lumo as its only system](../docs/alone.md).**
The owner confirmed the clean installation. The [earlier trial](#beside-the-original)
and its switch back apply only while a second system exists. Optional
[Lumo Hub](../hub/README.md) and Web Engine run on the TV. The native
[Lumo Player](../docs/lumo-player.md) is in development.

## The programs

| Program | What it does | If it fails or is turned off |
| --- | --- | --- |
| `lumo-base` | Keeps the TV on. Picture, sound, inputs, the remote and the buttons, settings, the menu, standby | It starts again within a second. After five failures in a minute the TV restarts. |
| [`lumo-net`](../net) | Cable, Wi-Fi, addresses, name servers, the time and the [firewall](#who-can-reach-the-tv) | Picture, sound and menu go on. It starts again by itself. |
| [`lumo-phone`](../phone) | Answers [phones](../docs/phone-api.md), Home Assistant and, if the owner wants that, [AI assistants](../docs/assistants.md) | The same |
| [`lumo-hub`](../hub/README.md) | Optional full-screen input, favorites, TV tools and local App Store | The input list stays open if Hub was selected. HDMI and the System switch still work. The [Hub update](../docs/alone.md#preparing-an-update-with-lumo-hub) includes it. The regular base omits it. |
| [`lumo-player`](../player/README.md) | Optional Jellyfin client inside Hub. Base draws the pages, routes the remote and plays the film. | Turning it off hides it from Apps and stops the client. The rest of Hub works independently. |
| [`lumo-cast`](../cast/src/main.rs) | Runs Google's Cast receiver as the input Chromecast, if the owner has [brought that receiver](../docs/alone.md#chromecast) and somebody has accepted Google's terms. The owner confirmed clear sound after the [audio update](../docs/changes/cast.md#sound-level-correction). See [Cast graphics](../docs/changes/cast.md#cast-graphics-on-the-tv) for earlier measurements. | The receiver restarts. In the development build a failed start also returns to an available input and shows a retry message. |
| [`lumo-update`](../first/src/bin/lumo-update.rs) | Runs only while somebody brings a [new version from a USB drive](../docs/alone.md#an-update-from-the-menu) | The TV keeps its version. |
| [`lumo-start`](../start/src/lib.rs) | Decides at each start whether [Lumo or the original](#beside-the-original) runs | The original runs. |
| [`lumo-first`](../first/src/main.rs) | Starts Lumo on a TV that has [nothing else](../docs/alone.md), and restores it from a USB drive | The TV does not start. It is small and never replaced for that reason. |
| [`lumo-fallback`](../home/fallback) | Lets the owner [log in as root](#two-logins) with a key | It starts again after five seconds. The owner's own login goes on. |

Only `lumo-base` is required. Network, phones and Hub can be turned off in the menu under
**System**, or be missing. They ask for what they need over a small language of their
own, see [`line`](../line/src/lib.rs).

Each program is one static file. It needs no library of the TV and no other program. Only
the radio chip wants its firmware from two files under `/system/bin/wifi`. They stay on
the TV and are not a part of Lumo.

## What works in the emulator

| Part | State |
| --- | --- |
| Picture | All five HDMI sockets up to 4K at 60 Hz and 1080p at 120 Hz, HDR10 and HLG on HDMI-1 to 4 |
| Sound | The TV's speakers, the optical and the analog socket, and a sound bar on HDMI-1. Dolby Digital plays or passes through to a sound bar, DTS only passes through. |
| Control | The infrared remote, the buttons on the TV, phones, and the remotes of connected devices |
| Speed | HDMI-5 begins with Game Low Latency. With 1080p at 120 Hz, a change was seen on a TV 6 ms after it had left the computer, and 39 ms without it. |
| Menu | Picture modes, light, colors, motion, noise and size. Sound, inputs and [their PIN](#locked-inputs), network, phones, clock and power |
| Power | Standby, Quick Start, restart, timers, and a device that turns the TV on |
| Network | Cable and Wi-Fi with a WPA2 passphrase, fixed addresses, a test of the connection. Networks that require protected management packets were only tried [with another radio](../docs/roadmap.md#limits-to-check-again). |
| Phones | [Phone API](../docs/phone-api.md) for Lumo Remote and Home Assistant, including input selection, pairing and keys |

**The emulator doesn't settle everything.** It runs the genuine firmware of the picture,
sound and power controllers, but the chip in front of the panel is only a model. The
first run on the TV found two faults that no emulator had shown: wrong colors with a 4K
picture on HDMI-5, and silence. In the second one HDMI-1 and HDMI-5 were right in 4K at
60 Hz, with sound at the optical socket. The small remote that comes with the TV and Lumo
Remote worked too, and at the end the original system came back as it was.

**Only the camera or a person can say that a movie looks right.** The log counts the pictures that the
decoder has handed over as "shown". What the display makes of them comes after that, and neither the log
nor the emulator knows it. On December 28, 2026 the log had 1,094 of 1,124 pictures of a VP9 movie as
shown, and the film of a phone had a green and a grey half for all 19 seconds. So a format counts as good
on a TV when somebody has seen it there.

With the [combined low latency and processing change](../docs/changes/movie-completion.md#panel-check-on-912e792d46c0),
both halves of two 24-second VP9 clips matched the source through
the end. In 4K, eleven early motion checks remain inconclusive.
The player keeps [one prepared copy](../docs/changes/movie-completion.md#writing-a-large-vp9-picture-once)
across the 128 KiB writes of a large picture. It updates the decoder's
cursor only at the last step. A seek drops partial data. The same films
reached 1,440 and 720 handoffs after this change. The real queue is
uncached and write-only. All byte comparisons use ordinary test memory.
VP9 commands to repeat an earlier frame stay out of the decoder because
they can exhaust its reference memory and restart the TV.

Since then, HDR10 in 4K from a Chromecast has arrived at HDMI-1, and the TV's speakers and a sound
bar have played. On December 25, 2026 one TV got Lumo to stay, as an update of a Lumo that ran there
already. HDMI-5 came back in 1080p at 120 Hz with all settings as before.

**Not tried on a TV yet:** a start of the TV by Lumo itself after the plug was out, HLG from a device,
real Dolby or DTS sound, Wi-Fi, lamps that follow the light in the room, Game Low Latency on HDMI-1 to 4,
and full color on HDMI-2 to 4.

**Dolby Vision** is offered on HDMI-1 to 4 if the board and the chip allow it. The picture chip
unpacks such a picture and fits its light to the panel. Lumo tells it what the panel can do, and
works that out from published standards. The chip takes only the standard form, not the one with low
latency. If it does not take Lumo's numbers, a device sends HDR10 instead. On December 27, 2026 a film
from a Chromecast at HDMI-1 had the right colors on a TV, as far as the film of a phone can show that. Its
brightness has not been measured. The emulator has no source for this kind yet.

**Full color from the start.** `Full UHD Color` is on for each HDMI socket, so a device can send 4K at
60 Hz in HDR without a visit to the menu. Not every cable can carry that. If a device sends and no picture
comes, the TV lets it start again, and then once more with a simpler offer. When a picture comes of the
simpler one, the cable was the reason: the TV turns the setting off for this socket and says so on the
screen. That takes about 20 seconds, and it only begins a minute after the device got its power, so that it
cannot disturb a start. Anything else that keeps the picture away leaves the setting on. Once a
person has turned it on, the TV never turns it off again and only says what can help. The TV
does not notice a cable that only makes single mistakes, such as dots or a short black screen. HDMI-1 takes
up to 600 MHz, the others 375 MHz. With the setting off, each of them takes up to 300 MHz, still enough for
1080p at 60 Hz with 10 bits and all colors.

**A computer can start at any time.** It asks the TV what it can show, and may not ask again if nobody
answers. HDMI-1 to HDMI-4 always answer. HDMI-5 [now also does](src/picture/resting.rs) while Lumo Hub or
another input is on the screen. For the first minute after a device got its power, the TV
[keeps still](src/silent.rs). If nothing has come by then, the device sees the TV plugged in anew every 15
seconds, until 3 minutes after its power. Choosing its input does the same at once, also if it is chosen
already. This works in a guest and is not on the TV yet.

**The menu comes up from below.** The display can move between two
pictures by changing which row comes first. Filling the next picture
can still take too long. One filmed opening over a 4K movie paused up
to 67 ms. [Preparing Settings and reusing rows](../docs/changes/menu-rows.md)
still need a panel check.

**In development.** Hub can open [Lumo Player](../docs/lumo-player.md)
for Jellyfin, including text subtitles. The menu has English, Spanish
and French strings. Check remaining translations, inputs and caption
paths separately. Analog video and WPA3-only networks remain open.

### Surround sound

The current build advertises **stereo PCM** on HDMI. The planned surround
choices in Digital Audio Out are gated by [SURROUND](src/edid.rs).
Optical devices cannot report their supported formats. Lumo keeps the
stereo fallback when the device can decode Dolby Digital but the film
carries Dolby Digital Plus. Conversion is disabled by
[CONVERTS_PLUS](src/format.rs).

An emulator experiment converted selected streams with the required
metadata. Missing metadata and changes during a film can leave the output
silent. Enabling the feature requires reliable format transitions and
listening checks on the actual outputs. No listening result is available.

Compressed data that is played as plain sound is a noise at full level. Lumo shuts all outputs as
soon as the chip notices such data, and holds plain sound back for 60 ms until then, or for 71 ms
while DTS is promised. In a silent test on the TV with harmless data at HDMI-5, the outputs were
shut 11 to 17 ms after each of 12 changes. Dolby and DTS themselves have only been played in the
emulator.

In the updated Base, repeated disagreement between the input and
the decoder keeps a stereo path closed. A steady plain signal can
play again once the sound controller acknowledges the interruption.
Switching to a movie clears the previous alarm after the HDMI
outputs close. Returning to HDMI restores the check immediately.
A second consecutive refusal logs the incoming format once. Further
refusals stay quiet until a successful opening or a switch to the
player. This uses the existing format read.

## How the TV stays on

The power controller restarts the TV when it hears nothing for a while. So
[`main.rs`](src/main.rs) tells it every five seconds that all is well, but only while the
threads that do the work answer too. A program that hangs is a restart, not a dead
screen. [`guard.rs`](src/guard.rs) replaces a program that crashes before the
controller notices.

After a restart the controller cannot say whether Lumo wanted it. So the base leaves
[a word on the card](src/restart.rs) first, and the next start writes a line into the
kernel's log: as ordered, because the chips did not answer, or unexpected. An unexpected
one means that Lumo had no time for a word.

Before it starts the other programs, the base switches on
[protections of the kernel](src/shield.rs) that are off by default. Programs without rights
then see no addresses of the kernel and cannot read its log. If one fails, the log names it
and the TV starts all the same.

At startup `init` runs `/system/bin/run_plfapp.sh` once. On Lumo this is the entry point for `lumo-base`.

Base restarts an enabled program if it exits. It also
[checks for a reply](src/parts/hearing.rs) from Network, Phone
Control, Hub and Player every 30 seconds. A missing socket and an
unanswered request both count toward a minute of silence. Base
then stops that process and starts it again. Each has an address
space limit of 64 MiB, and Player has 128 MiB because it reads films
ahead. Cast has [separate supervision](../docs/changes/cast.md#graphics-supervision-after-startup).

Earlier Network and Phone Control measurements each peaked at
about 5 MB of address space in the guest and under 7 MB on the TV.
The guest included a full set of 24 phone connections.

In the emulator a frozen Network or Phone Control returned in
about 90 seconds. A Hub with a missing socket returned in 93.66 s.
The [Hub check on the TV](../docs/changes/player-install.md#isolating-the-hub-program)
confirmed the address space limit and network isolation. No live
service was deliberately stalled on the TV.

## Beside the original

**This section describes the trial installation.** For a clean installation,
see [Lumo as the only system](../docs/alone.md). During a trial the original
stays on the system partition. Lumo's programs are in a folder of the data
partition, about 4 MB. At startup Lumo mounts this folder over `/system`,
and then `init` finds only Lumo there. No program
of the original starts, apart from the owner's own SSH login. Lumo adds [a second
one](#two-logins) that needs nothing of the original.

The system partition gets one new file, a folder with [the keys of the login](#two-logins) and one
more line in a script that runs before all services. The line asks [`lumo-start`](../start/src/lib.rs), and that reads the
owner's decision.

`make build-base OUT=FOLDER` puts the programs into a folder, and beside them
[`install.sh`](../start/install.sh) for a computer that can log in on the TV as root:

| Command | What it does |
| --- | --- |
| `./install.sh root@TV check` | Says whether this TV can have Lumo, and changes nothing |
| `./install.sh root@TV try` | Brings Lumo and starts it once. After that the TV's own system starts again. |
| `./install.sh root@TV keep` | Starts Lumo from now on. It only works while Lumo runs and after a new login through Lumo's own server. So whoever keeps it has seen it and has two ways in. |
| `./install.sh root@TV update` | Brings another version to a TV that keeps Lumo, and starts it. It ends with an error if the version before it came back, or if Lumo's login is on and does not work. |
| `./install.sh root@TV original` | Goes back to the TV's own system. `lumo` goes back to Lumo. |
| `./install.sh root@TV remove` | Takes Lumo and its settings away. The system partition is the same as before, byte for byte. Chromecast, the library of Lumo Hub and the apps [stay](#what-it-keeps-on-the-tv). It names their folders and sizes before it asks. |
| `./install.sh root@TV remove --with-data` | Takes those away as well, with all sign-ins. Nothing brings them back. It also works after a `remove` without the word. |
| `./install.sh root@TV status` | What runs, the name of Lumo's version, and what comes next. The name follows from the files, so the same version has the same one everywhere. |

`TV` is the address that the menu of either system shows for the network. Many routers also list
a TV with Lumo by its name there, `lumo-tv`.

**First phone.** A fresh interactive start with Network and Phone Control
offers [Add a Phone](../docs/phone-api.md#pairing-a-phone). Rear Volume
moves the highlight and Input selects. Pick the title or Not Now to leave
the input alone. The page also closes after five idle minutes. To come
back, go to **Menu → System → Phones → Add a Phone**. Phones also lists
the paired devices and asks before it removes one. No Bluetooth connection to a
real TV is offered.

Startup checks only whether settings or phone state already exist, before
Phone Control creates its certificate. Standby, an HDMI device asking to
wake the TV, a restart of Base, and an incomplete reset skip this page.
Use the menu in those cases. A completed reset on an interactive start
can offer setup again.

**The Wi-Fi comes along.** A TV without a cable would be lost without its network. So `try`
takes over what the original knows about it ([`former.rs`](../net/src/former.rs)). This
happens once, at the first installation. After a reset Lumo knows no network, as it should
be.

**Lumo Remote brings the other settings along.** Before the installation, save a copy in the
app for each picture mode that you use, under **Settings → TV settings backups**. Lumo has a
certificate of its own, so remove the TV from the app afterwards and add it again. Then restore
the copies there.

The original once, for an app or its Chromecast, is in the menu under **System → About This TV → Original
System**. The next start is Lumo's again.

Lumo knows one TV, the M60-D1 with firmware 11.0.120.1-1, by the numbers of its board and its
panel and by its kernel. On any other one `update` and `install` refuse, and a start is
always the original's ([`model.rs`](../start/src/model.rs)).

**The way back needs nothing of Lumo.** Without its folder, with a damaged file or after a
factory reset of the original the TV just starts the original. A start of Lumo counts as
failed until the TV has run for three minutes or was switched off with a key. After three
failed starts in a row the original runs again. So whoever sees no picture and has no
remote control unplugs the TV three times, each time soon after it has started.

**An update that does not work goes away again.** The version before it stays on the TV. If
the new one fails three times in a row, that one comes back and says so on the screen. Only
if it fails as well does the original run. Half an archive is an error and changes nothing.

In the emulator the original came back each time by itself: with a damaged program after
109 seconds, with one that crashed again and again at the next start, and at once
without the folder. The power was cut 360 times while the line, the decision and other
versions were being written. Each time the next start had a whole script and a whole
version, the old one or the new one.

## Two logins

The owner's own login runs on as before. It starts from a script of the original, so it depends
on that. Lumo brings a second one, which does not:

| | |
| --- | --- |
| Address | `ssh -p 2222 root@TV` |
| Who gets in | Only the owners of the public keys that the installer brought. There is no password. |
| Which keys | Those that `ssh` on this computer would use for the TV. `KEYS=FILE ./install.sh ...` names others, and `lumo-start allow` on the TV adds them. An update leaves the list alone. |
| On the TV | **System**, **Root Access** turns the login on and off with the remote, names each key and removes it. |
| What starts it | `init`, with Lumo and apart from `lumo-base` ([`login.rs`](../start/src/login.rs)) |
| What it shows | The whole original, as the owner's own login does. If that has no shell any more, the shell of the locked part. `/sbin/toolbox` has `mount`, `mv`, `ls` and `chmod` for repairs there. |
| Where its files are | `/system/lumo/access` on the system partition. It is read-only in everyday use, unlike the data partition, where programs of the original write all the time. |

It only runs while Lumo does. **Reset to Factory Settings** leaves it alone, and `remove` takes it
away with the rest.

Off means that no port is open, also after a restart, an update or a reset. The keys stay, and
the same switch opens it again without a network. Whoever is logged in over it is out at that
moment, and also when a key goes. If no other login answers on port 22, the page asks before it
turns off the last one. The login itself answers for this page ([`login/menu.rs`](../start/src/login/menu.rs)), and
only `lumo-base` can ask it, not the programs that are open to the network.

In the emulator another key and a password were refused. The login was back within about five seconds after
its server had been killed. It went on working when the owner's own server was killed, when `lumo-base` was
killed, and when the original had lost its shell, which ended the owner's own login. The new login
then gave the original its shell back with nothing but the locked tools. `keep` refused as long as
the login did not work. With the remote alone, the login went off and came back while no other login
was left. It also came back after standby and after the cable had been out, and the good key in a damaged file still
counted. On the TV both logins have worked beside each other since December 25, 2026.
None of these failures was tried there, and the version on that TV does not have the page yet.

## Automatic picture modes

As long as nobody has chosen a picture mode for an input, Lumo does. It looks at the size and the rate of
the picture when it arrives:

| Picture | Mode | Why |
| --- | --- | --- |
| A size of television with 24 pictures per second | Calibrated | Films keep their colors, without added motion |
| More than 60 pictures per second, or 240 or 288 lines as whole pictures | Game | Only games and computers send that, so the time counts |
| Everything but films from a device with the name of a game console | Game | At 60 pictures per second, only the name tells it from a television set |
| Any other size, such as 1024 x 768 | Computer | Every pixel stays sharp |
| Up to 60 pictures per second, but no film, from a device with the name of a computer | Computer | In 1080p and 4K, only the name tells it from a television set |
| Everything else | Standard | The TV cannot know more |

The label at the start of a picture and **Picture, Automatic Mode** say what Lumo took it for. The mode only
changes together with the signal, never in the middle of a scene. The one exception is the name of a console
or a computer, which can come a few seconds after its first picture. Except for Computer, a mode that Lumo has
chosen also follows the light in the room. Choosing a mode in the menu or on a phone turns this off for that
input, and the switch turns it on again. Changed values belong to the input and the mode, so they come back
with the next film.

This is on from the start, because most people never look for a picture mode. The owner decided that on
December 28, 2026. A mode that somebody chose with an older version stays, also if it is Standard.
`AUTOMATIC_MODE` in [`picture.rs`](src/settings/picture.rs) has this usual value.

HDR changes nothing about the choice. A film with 24 pictures per second in HDR10, HLG or Dolby Vision gets
Calibrated with its values for HDR, which are a little less light and less color than in Standard.

Many devices send films, games and computer pictures as 1080p or 4K with 60 pictures per second. Those stay
in Standard, unless the device is a console or a computer. Its name comes over CEC, or somebody has given it to
the input, such as "PlayStation 5", "Switch 2" or "Console", and "PC", "Laptop" or "MacBook". The name of the input
counts first. Computers have no CEC as a rule, so name their input. No console has been tried at this TV yet, and
one behind a switch or a sound bar is only known by the name of the input. Movies from the net stay in Standard,
too, on Chromecast and in web apps. Their size follows the speed of the network, so one of them can go from
1080p to 1440p while somebody watches. The rules are in
[`signal.rs`](src/signal.rs), [`look.rs`](src/look.rs) and [`source.rs`](src/tv/source.rs).

## Tips for the device

Often the TV is not the problem, but a setting of the device or the socket that it is in. If Lumo sees that, the
row **Picture** in the menu says "Tips", and the last row of that page, **Better Picture**, has them. One press of Up from
the first row goes there. Nothing comes onto the screen by itself, and Lumo changes nothing.

| Tip | When |
| --- | --- |
| Choose 1080p for Motion | The picture comes in halves |
| Choose 1080p or 4K | Any device sends 720p |
| Choose 4K on the console | A console that has 4K sends less with up to 60 pictures per second. Its name has to say which one it is, such as "PS5", "PS4 Pro", "Xbox Series X" or "Switch 2". |
| Choose 4K on the computer | A computer sends another size than 3840 x 2160 |
| Choose 60 Hz | A console or a computer sends 25 to 30 pictures per second |
| Use HDMI-1 | A computer sends 4K to another socket. Only HDMI-1 takes 600 MHz, so only there 4K at 60 Hz has a color for every point. |
| Turn on Full UHD Color | The same computer at HDMI-1, but with that setting off |
| Use HDMI-1 to HDMI-4 | A console with HDR is at HDMI-5, which promises none |

Films, Chromecast and signals above 60 Hz get no tips. A console can send SDR when the game has no HDR.
The HDR suggestion follows the capabilities Lumo advertises in [the EDID](src/edid.rs).
[HDMI-5 HDR output](../docs/hardware.md) still needs a picture check. No device has been tried
with these [menu rules](src/tv/advice.rs) on the TV.

## Lumo Hub as an input

Home selects Lumo Hub and opens its first page. Back stays there. Inside Hub, Back returns to the previous page and keeps the selected card. Exit and Home open the first page, including from an app. To watch a device, choose it in Inputs or on the Devices page.

Hub and its apps use the TV’s internal picture and sound path. Switching to Hub leaves the volume, mute and HDMI settings alone. Auto Power Off treats idle browsing like an input without a signal. Playing a film or a song suspends that timer. The sleep timer still applies.

Standby and restart remember the selected input. A temporary Cast visit keeps that choice. If Hub cannot open, the input list stays available until someone chooses a source.

With the streaming extra, five streaming apps stand among the cards as far as they are installed: Prime Video, Tubi, YouTube, YouTube TV and Netflix. The card **Streaming** after them opens [all of them](src/tv/hub/services.rs) from A to Z. **Choose for Hub** above the tiles leads to the same tiles again, and there OK puts an app on Hub’s first page or takes it away. Up to 12 can be there. Phones, **Apps** and the app locks know all of them, wherever they stand. On the page **Manage apps** they come after everything else, from A to Z.

## Locked inputs

**Inputs, Locked Inputs** in the menu has a PIN of 4 to 8 digits and a switch for each socket,
Chromecast and Lumo Hub when present. Nothing is locked until somebody chooses a PIN. A locked input opens with the PIN and
stays open until the TV shows another one or goes off. The PIN can come from the remote control, the
buttons on the TV or a phone's keyboard.

- **Every way asks:** the keys and cards, phones and Home Assistant, Hub, and a device that wants to
  be shown or turns the TV on. The TV itself never starts with a locked input. So one socket always
  stays open.
- **A cast opens nothing.** While Chromecast is locked, the TV only says so, and it stays off if it is
  off. After a cast it stays on Chromecast if the previous socket is locked. A locked Hub asks for its PIN.
- **Changing the locks and a factory reset** need the PIN too.
- **Wrong PINs cost time.** After the third one the TV takes none for 30 seconds, and each further one
  doubles that, up to an hour. After a restart the pause begins again.
- **A forgotten PIN** goes over the root login: `echo > /data/lumo/forget-pin`, then restart the TV. That
  opens all inputs and keeps the other settings.

After choosing a PIN, open **Lumo Hub → Apps → App Locks**. Choose an
app and enter the PIN to turn its lock on or off. Press Back to return to
Apps. A locked app asks when opened from Apps, Favorites or the store.
The same lock protects its saved Web sign-in. Buttons inside an open app
keep working until it closes. Removing any Hub app requires the PIN when
one is set. A reinstall under the same app ID keeps its lock. Removing
the PIN clears all input and app locks.

The lock keeps children out of an input or app. It cannot stop somebody who moves a cable,
starts the original system where that still exists, or has the root login.
[`lock.rs`](src/lock.rs) says what is kept of the PIN.

## Who can reach the TV

If Lumo is the only system, [`lumo-net`](../net/src/firewall.rs) gives the kernel rules for what may
come in. They stay in force while the program starts again, and a fault in them does not keep the TV
from starting.

| From | What may come in |
| --- | --- |
| The home network | TCP for login (22), phones and Home Assistant (7345, 9000) and Cast (8008, 8009, 8012, 8443, 10101). Other TCP connections are refused at once. UDP ports 1024 through 65535 and ping are allowed. |
| Anywhere | Answers to what the TV has asked for, and what an address needs |
| Everywhere else | Nothing, and no answer |

Home means every private network, also one behind another router of the home, and the TV's own
network. So on a TV that is plugged straight into a modem, neighbors in the same public network
count as home. **A login that the router forwards from the internet does not come through.**

For screen mirroring, Cast can ask the phone to send to a UDP port outside the range Linux
normally assigns. This rule also lets the home reach any future UDP service on those ports.
Services for the TV alone must bind to loopback.

On **Network**, **Blocked** shows packets dropped by the current incoming rules for IPv4 and
IPv6 together. The number in parentheses counts new drops since opening the page. The count
can restart when the rules change. It excludes TCP refusals and forwarded packets. The row
is hidden if either count is unavailable.

**Firewall** on the page **Network** turns it off and on. Over the login an empty file does the same,
`touch /data/lumo-net/firewall-off`. That and deleting it take up to a minute. **Reset to Factory
Settings** turns it on again.

The same table limits [what these users may send](../net/src/going.rs). Everybody else on the TV may
send anything.

| User | What it may send |
| --- | --- |
| 7349 (desktop) and 26189 to 26191 (browser tab) | Nothing, not even to the TV |
| 26200 (relay for the internet) | TCP to public addresses outside the home |
| 26201 (relay with the home) | The same, and TCP to other devices at home |
| 26202 (search for names) | Port 53 of the name servers that the TV uses |
| 26204 (the website that a [web app](../web/README.md#install-an-app-from-a-usb-drive) opens) | As 26200 and 26202 |
| 26208 (Cobalt, for YouTube) | As 26202, and TCP to port 443 of public addresses outside the home |
| 26210 (Netflix's program) and 26214 (the way out of Prime Video's server) | As 26208, and TCP to port 80 there |

These rules are on every TV, with or without the desktop, and also while **Firewall** is off. `lumo-net`
loads them before any interface has an address. The kernel exchanges the whole table in one step, and it
keeps the table when `lumo-net` ends, for example because **Network** is off. So they hold from the first
start of `lumo-net` until the TV turns off.

Before the desktop starts a relay or the search for names (`desktop/src/network/keeper.rs`), the order
`{"order":"users"}` to `lumo-net` has to end with `{"done":"users"}`. Any other answer, or none within five
seconds, is a no. Then these three stay off and with them the desktop's online browser. The desktop itself
opens without a network, for the files on the TV. Only root can ask, because each question loads all rules
once more.

The kernel goes by the user who has opened a socket, so a program has to change its user first. Two things
are beyond these rules. The kernel itself tells the home that somebody listens to a group, so the desktop
and its tabs need a network of their own. And it still sends what a program wrote before it closed a
connection, even if the other end has become a part of the home since. So a relay has to throw such data
away (`SO_LINGER` without a time) when the network changes.

On December 30, 2026 this was tried in the emulator with the TV's own kernel, not on the TV. Each user sent
to 42 addresses over TCP and UDP, eleven of them the TV itself, and the other end counted. What may not
leave left no packet, with **Firewall** on and off. All seven users also kept sending while **Firewall**
changed twelve times, `lumo-net` was killed, and **Network** went on as after power-on. Nothing got out then
either. Root reached all of the addresses, except for TCP to groups and to everybody at once, which the
kernel refuses to any user.

`lumo-net` reads what strangers send, so it [gives up the rights of root](../net/src/rights.rs) before
it hears anybody. It keeps those for networks alone. A second process of it starts the radio's driver,
which needs all rights. That one opens no socket and [takes nothing but a sign](../net/src/helper.rs)
that it is time.

If `lumo-net` cannot have its own folders, for example on storage that cannot be written any more, it
goes on as root and says so in the log, because the login needs the network. The firewall works then, too.

`lumo-base` stays root, because the driver for the chip's registers also opens all memory, so another
user with that driver would be no weaker. Therefore it matters who can give it orders. Each program
gets [only those that it needs](src/clients/rights.rs), and the kernel says who is asking:

| Program | Its orders to the base |
| --- | --- |
| `lumo-net` | The time, and a sentence for the screen |
| `lumo-phone` | What a person can do in front of the TV, and what shows on it |
| Programs of root, such as `lumo-cast` and the owner's tools | Everything |
| Everybody else | Nothing |

The pages of `lumo-phone` in the menu can let phones in, so only root reaches them. The same goes for
those of the login, of the update and of Hub.

If another program has port 9000 already, `lumo-phone` goes on with 7345 and tries again every 30
seconds. Before, phones and Home Assistant could not get in at all then.

The firewall, the user of `lumo-net` and the list of orders are on the TV since December 28, 2026. A
stranger's network, the start of the radio and the switch in the menu were tried in the emulator only, on
closed networks with a real driver and a virtual access point.

## What it keeps on the TV

Settings are in `/data/lumo`, `/data/lumo-net` and `/data/lumo-phone`. Changes are
written once they have been calm for two seconds, so a held key costs one write.
`/data/lumo-hub` has the library of Lumo Hub, and `/data/lumo-cast` what Chromecast and the
apps that somebody casts [have stored](../docs/alone.md#chromecast). In `/data/lumo-extras` are
the programs and apps that the owner has brought, each app with its saved sign-in.
The optional Player has its own private `/data/lumo-player` folder.
Sign out in Player to remove its Jellyfin login. Turning it off keeps
the login. The software package contains no user login.

**Reset to Factory Settings** in this source tree removes settings, networks,
paired phones, Hub, Player and Cast data, and all installed Web apps. This includes
disabled apps, unfinished installations, server addresses packaged in an app
and saved sign-ins. It keeps the Web Engine, receiver software, owner's root
login and `/data/lumo-system`. If cleanup is interrupted, startup retries it.
If cleanup fails, saved sessions stay closed. The owner can still log in to
fix the cause and restart. The installed December 28 build clears sign-ins
but keeps the Web apps. Remove any private apps separately on that build.

Beside the original, it does not touch what
the original itself has stored, such as its radio networks. Only the original's own factory reset
deletes that, and Lumo with it.

Lumo reads what belongs to this one TV, such as the white that the factory measured and
its network address, and never changes it. No such value is in the source.

## Where the numbers come from

Much here talks to chips without public documentation. The names, numbers and order
of such calls were learned from the TV, and
[the project's rule](../AGENTS.md#our-own-work) says how far that goes. The programs are
written from what they have to do. What somebody has to choose, such as picture modes,
volume steps or texts, is Lumo's own, with the reason beside it.

## Build and test

```sh
make check-line-users          # after a shared line change, compile each direct user's tests
make test-base                 # host checks for the core crates
make build-base OUT=FOLDER     # the programs for the TV, and lumo-system.tar with all of them
make check-base-remote         # Lumo Remote's own tests against lumo-phone
```

The tests need no TV, no emulator and no file of the maker. The tools are those of
[Lumo Home](../home/README.md#run-the-tests), and the letters come from DejaVu Sans.

`lumo-base` never runs together with the original programs: both would use the same chips.

## Find your way

[`lib.rs`](src/lib.rs) names every module in a sentence. A good order to read:

1. [`main.rs`](src/main.rs): the loop that everything goes through.
2. [`tv.rs`](src/tv.rs): what the TV is doing, and what each key changes about it.
3. [`worker.rs`](src/worker.rs): the thread that talks to the chips.
4. [`picture.rs`](src/picture.rs) and [`sound.rs`](src/sound.rs): the way from a socket to the panel and to the speakers.
5. [`settings.rs`](src/settings.rs) and [`menu.rs`](src/menu.rs): what a person can set, and where.

The folder `examples` has tools for the lab. `look` draws the elements of the menu as
picture files on a PC. `probe` and `show` run in the emulator only.
