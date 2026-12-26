# Lumo as the only system

This page says how a TV gets rid of everything that is not part of Lumo, what is on it afterwards, and how restore mode
brings Lumo back. It is for the owner of an M60-D1 that [already runs Lumo](install.md) beside its own system. The
[locked part](board.md#never-change) stays as it is.

## What is on the TV

| Place | What it is |
|---|---|
| `/system/bin/partition_mount.sh` | `lumo-first`, the program that the locked `init` runs before everything else |
| `/system/lumo/current` | a link to the release that the TV starts |
| `/system/lumo/r-NAME` | that release, with the firmware for the radio chip and the owner's public keys |
| `/system/lumo/access` | the keys of the login, on port 22 |
| `/data/lumo`, `lumo-net`, `lumo-phone` | settings, networks and paired phones |
| `/data/lumo-extras`, `lumo-cast` | Google's Cast receiver, if the owner has [brought it](#chromecast), what makes it the same device for phones after each start, and the address of Google's page while nobody casts |
| `/data/Factory`, `FactoryProtect` | the calibration of this one TV |

The partitions `cast` and `cache` are empty. `init` creates some empty folders in `/data` at each start.

At a start `lumo-first` lays the release over `/system`. No service of the original has a program any more, so `init`
leaves them all out. There is no second version and no backup on the TV.

## Restore mode

It needs a USB drive (FAT or exFAT) with `lumo-restore.bin`.

1. Put the drive into the TV.
2. Switch the TV on, or pull its plug for a moment. Hold a Volume button on its back until the light on the front blinks.
3. The light stays on while the TV writes. Let go of the button. The TV starts again by itself with the release from the drive.

Restore mode also begins by itself if the TV has no whole release. Three flashes and a pause mean that the drive has no
package with the owner's signature. Without a drive the TV goes on after five minutes if it can.

If the main program does not work, the power controller restarts the TV every 40 seconds. Each of these starts is a chance
to hold the button.

Only the release is replaced. Settings, networks and phones stay. If the login has lost its keys, it gets those from the release.

**What it cannot repair:** a TV whose system partition cannot be read at all, or that has lost `lumo-first` itself. Nothing
replaces that file after the installation, also not an update.

## The steps

`make build-base OUT=FOLDER` puts `alone.sh` beside the programs. Each step is a command of its own:

```sh
PROGRAMS=FOLDER ./alone.sh root@TV prepare
```

| Command | What changes on the TV | The way back |
|---|---|---|
| `prepare` | nothing | |
| `drive FOLDER` | nothing. It writes the restore package onto a mounted USB drive | |
| `release` | a new folder and a link in `/system/lumo` | delete them |
| `first` | `partition_mount.sh` becomes `lumo-first`, and the TV restarts. The login moves to port 22 and takes the keys of the owner's own server over | `back` puts the original file back |
| `clean` | nothing. It names what would go | |
| `clean now` | everything goes that is not in the table above | none on the TV |
| `update` | a new release starts once. After a minute of work it becomes the only one | the next start has the old one |

Try restore mode and a start after the plug was out, both after `first` and before `clean now`.

`prepare` keeps a folder on the computer, `~/.local/share/lumo-tv/owner`. It has the private key that signs the packages, and
firmware that belongs to the radio's maker. Keep a copy of it, and never publish it.

## Chromecast

Lumo has an input for Google's own Cast receiver. The receiver itself is not part of Lumo, and there is no download of it
here. It is one squashfs image. An owner who has one brings it with

```sh
./alone.sh root@TV cast FILE
```

and takes it away with `cast remove`. Both count after the next start of the TV. Without the image nothing of Chromecast is in
the menu. With it, **Chromecast** is one more input. Lumo asks for Google's terms when somebody chooses it for the first time,
and the receiver runs only after a person has accepted them there or in Lumo Remote. `clean`, a new release and a TV made as
new leave the image alone.
