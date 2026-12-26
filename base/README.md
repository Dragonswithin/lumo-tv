# The base of Lumo TV

The base turns an M60-D1 into a working TV without any of VIZIO's programs. It starts
on the [locked part of the TV](../docs/board.md#never-change), which stays as it is:
the loader, Linux 3.10, `init`, the drivers and the firmware of the chips. Everything
after that is written here from the ground up, in Rust.

**In development.** It runs in the emulator with an empty system partition, and
[beside the original](#beside-the-original) there. On December 24, 2026 it ran on the
reference TV twice, for three and for 25 minutes. The owner had approved each run. Both
started from memory and left nothing there. It has not been installed on a TV.

## The programs

| Program | What it does | If it fails or is turned off |
| --- | --- | --- |
| `lumo-base` | Keeps the TV on. Picture, sound, inputs, the remote and the buttons, settings, the menu, standby | It starts again within a second. After five failures in a minute the TV restarts. |
| [`lumo-net`](../net) | Cable, Wi-Fi, addresses, name servers and the time | Picture, sound and menu go on. It starts again by itself. |
| [`lumo-phone`](../phone) | Answers [phones](../docs/phone-api.md), Home Assistant and, if the owner wants that, [AI assistants](../docs/assistants.md) | The same |
| [`lumo-cast`](../cast/src/main.rs) | Runs Google's Cast receiver as the input Chromecast, if the owner has [brought that receiver](../docs/alone.md#chromecast) and somebody has accepted Google's terms. Pages only, without sound and video so far | The input stays black. It starts again by itself. |
| [`lumo-start`](../start/src/lib.rs) | Decides at each start whether [Lumo or the original](#beside-the-original) runs | The original runs. |
| [`lumo-first`](../first/src/main.rs) | Starts Lumo on a TV that has [nothing else](../docs/alone.md), and restores it from a USB drive | The TV does not start. It is small and never replaced for that reason. |
| [`lumo-fallback`](../home/fallback) | Lets the owner [log in as root](#two-logins) with a key | It starts again after five seconds. The owner's own login goes on. |

Only `lumo-base` is required. Network and phones can be turned off in the menu under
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
| Menu | Picture modes, light, colors, motion, noise and size. Sound, inputs, network, phones, clock and power |
| Power | Standby, Quick Start, restart, timers, and a device that turns the TV on |
| Network | Cable and Wi-Fi with a WPA2 passphrase, fixed addresses, a test of the connection |
| Phones | Everything that Lumo Remote and Home Assistant ask of the TV |

**The emulator doesn't settle everything.** It runs the genuine firmware of the picture,
sound and power controllers, but the chip in front of the panel is only a model. The
first run on the TV found two faults that no emulator had shown: wrong colors with a 4K
picture on HDMI-5, and silence. In the second one HDMI-1 and HDMI-5 were right in 4K at
60 Hz, with sound at the optical socket. The small remote that comes with the TV and Lumo
Remote worked too, and at the end the original system came back as it was.

Since then, HDR10 in 4K from a Chromecast has arrived at HDMI-1, and the TV's speakers and a sound
bar have played. On December 25, 2026 one TV got Lumo to stay, as an update of a Lumo that ran there
already. HDMI-5 came back in 1080p at 120 Hz with all settings as before.

**Not tried on a TV yet:** a start of the TV by Lumo itself after the plug was out, HLG, compressed
sound, Wi-Fi, lamps that follow the light in the room, and Game Low Latency on HDMI-1 to 4.

**Still missing:** Lumo Home and its apps, the analog input, captions, a PIN, other
languages, networks that only take WPA3, and updates from the
menu. Dolby Vision isn't offered, so a device sends HDR10 instead. For now the sockets
promise only stereo sound. Compressed data on the wrong way is a loud noise, so Lumo has
to mute it at once. The TV's chip notices it with the first piece, but Lumo looked in the
wrong place there. The correction has not been on a TV yet.

## How the TV stays on

The power controller restarts the TV when it hears nothing for a while. So
[`main.rs`](src/main.rs) tells it every five seconds that all is well, but only while the
threads that do the work answer too. A program that hangs is a restart, not a dead
screen. [`guard.rs`](src/guard.rs) replaces a program that crashes before the
controller notices.

`init` starts `/system/bin/run_plfapp.sh` once. In Lumo's system that is the place of
`lumo-base`.

## Beside the original

**Installing Lumo deletes nothing.** An owner who wants no other system on the TV can go on to
[Lumo as the only system](../docs/alone.md) afterwards. The original stays on the system partition as it
is. Lumo's programs are in a folder of the data partition, about 4 MB. At a start of the
TV this folder is laid over `/system`, and then `init` finds only Lumo there. No program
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
| `./install.sh root@TV remove` | Takes Lumo and its settings away. The system partition is the same as before, byte for byte. |
| `./install.sh root@TV status` | What runs, the name of Lumo's version, and what comes next. The name follows from the files, so the same version has the same one everywhere. |

`TV` is the address that the menu of either system shows for the network. Many routers also list
a TV with Lumo by its name there, `lumo-tv`.

**The Wi-Fi comes along.** A TV without a cable would be lost without its network. So `try`
takes over what the original knows about it ([`former.rs`](../net/src/former.rs)). This
happens once, at the first installation. After a reset Lumo knows no network, as it should
be.

**Lumo Remote brings the other settings along.** Before the installation, save a copy in the
app for each picture mode that you use, under **Settings → TV settings backups**. Lumo has a
certificate of its own, so remove the TV from the app afterwards and add it again. Then restore
the copies there.

The original once, for an app or its Chromecast, is in the menu under **System → Original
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

## What it keeps on the TV

Settings are in `/data/lumo`, `/data/lumo-net` and `/data/lumo-phone`. Changes are
written once they have been calm for two seconds, so a held key costs one write. **Reset
to Factory Settings** deletes all three folders. It leaves the owner's root login alone,
and `/data/lumo-system`, where Lumo itself is.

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
make test-base                 # all checks of the five crates on a PC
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
