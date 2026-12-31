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
| `/data/lumo-hub` | private library and preferences when [Lumo Hub](../hub/README.md) is installed |
| `/data/lumo-extras/web`, `web-apps` | [Lumo Web Engine](../web/README.md) and its separately installed web apps, if present |
| `/data/lumo-extras`, `lumo-cast` | Google's Cast receiver, if the owner has [brought it](#chromecast), what makes it the same device for phones after each start, the address of Google's page while nobody casts, and what the apps that somebody casts have stored |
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

### Checking a drive on the computer

The owner drive writer checks the public key at the end of the saved
ARM reader, the supported reader format, the owner signature and the
entire archive before it replaces a drive file. The original reader is
identified by a reproducible program digest excluding the owner trailer.
New readers identify the inventory format. A missing or unknown reader,
a withdrawal or a mismatch stops the copy. A short write to the temporary
file leaves the previous drive package intact. The writer checks the
bytes again after replacement. Keep the saved reader with the owner's
private backup. This check cannot establish that the TV can recover.

Keep the reader and signing key for each TV in its own owner folder.
`prepare` writes the next reader to `lumo-first.next`. The ordinary
`update` command does this too. Both leave `lumo-first` alone.
For a new owner, the initial `prepare` marks the planned installation
so that a drive can be checked before `first`. In an existing
installation, a missing saved reader stops the check even when a
new build is available. The PC uses `flock` on the owner directory
to exclude simultaneous preparation, installation and drive checks.

When installing a new reader, `first` keeps the exact file being sent
as `lumo-first.pending`. Only a successful reply to the installation
command promotes it to `lumo-first`. If the reply was lost, keep
the previous drive and both records. The drive writer refuses to
guess which reader was installed. A confirmed installation resolves
that state. A successful file transfer alone does not prove that
the program can start the TV.

Older owner folders with only `lumo-first` still work. An earlier
version of `prepare` could already have overwritten that copy.
If it did, use a verified backup from the last reader installation.
A newer build cannot reconstruct that history. The [offline
test](../start/tests/owner_reader.sh) uses both ARM readers, an
isolated signing key and a simulated TV.

The format permits extra programs in `bin` and notices in `etc/licenses`.
The builder accepts eligible regular files in `PROGRAMS/additions`.
Their names and hashes must match the sorted `etc/additions.sha256`
manifest. Extra files cannot supply a startup command, a link, login
material or a new directory. An old reader without this check still
requires the owner's signature. The writer validates the complete
inventory before preparing a drive for that reader.

## An update from the menu

**System, Software Update** takes a new version from the same USB drive as restore mode, while the TV goes on. It
needs neither a computer nor a network.

1. On the computer, `./alone.sh root@TV drive FOLDER` writes the signed package onto the drive. With a
   [prepared package](#preparing-an-update-with-lumo-hub) as one more word, it signs that one.
2. Put the drive into the TV and choose **Install From USB**. The TV checks the signature with the owner's key, writes the
   new version beside the present one and compares it with the drive.
3. **Restart Now** starts the new version once. **Discard** deletes it instead.
4. Open **System → Software Update** to see how much trial time remains.
   After the first minute, **Confirm Now** keeps the new version and deletes
   the previous one. **Go Back** restarts the TV with the previous version.

The TV can also keep the update automatically. It needs ten minutes of
uninterrupted operation, including at least two minutes with a picture on
the screen. The page rounds the remaining time up to the next minute.
If a check misses an answer, the TV hides the estimate and waits for
fresh evidence before confirming. The count starts over after one
minute without a good answer, if Base, Start or Phone restarts, or if
the record of the trial is damaged. Another update waiting to start
clears the count. If you discard it, the trial starts counting again.
A failed confirmation leaves the trial in place. The TV waits at least
an hour before trying again.
An update that [removes Lumo Player](#removing-lumo-player) always needs
your approval.

### After an update in Quick Start standby

The TV stays dark and silent during the restart. The next time you press
Power, the new version is running on trial. Quick Start standby counts
toward the first minute and the ten minutes. Time in standby or with
**Screen Off** does not count toward the two minutes of picture time. The TV
waits until the screen is on and its checks pass before it confirms the
update automatically.

You can still choose **Confirm Now** or **Go Back** while the trial is
running. Until the TV keeps the update, a full restart, power loss or Eco
Mode shutdown brings back the previous version.

The TV refuses a package with another signature and the version that it has already. It cannot know whether a version is
older or was withdrawn. `alone.sh` refuses to sign one that is marked `SUPERSEDED`.

### Space for a trial

The updated installer can reclaim space left by an earlier unconfirmed
trial. It first identifies the running version and both startup selections.
If it cannot read a selection, the update stops before cleanup. Only a
missing `next` link means that no trial is pending. A repeated offer uses
an empty slot, so the previous selection remains usable until the new
link is in place.

Cleanup recognizes a release directory by its exact version name,
matching version file and Base program. It moves it to the reserved
draft name before deletion so another update can finish interrupted
cleanup. Other directories and links stay in place. An unknown running
system cannot select first installation. These checks passed on a
disposable filesystem, including simulated interruptions and low space.
The reference TV is still on the earlier installer.

### Removing Lumo Player

Turning Player off keeps the accounts on the TV. To end the
sessions on the servers too, sign out of each one in Player
before removing it.

The installer checks that the starter can clear every saved sign-in
and the Assistant Access setting, including unfinished writes. For a removal, it
checks the Player in the version being replaced. For an installation
or update, it checks the new Player. The check needs only the programs.
It never opens a saved sign-in. When adding private files to Player,
use the [Player build with Base and the starter](../player/README.md#owner-updates)
with `PLAYER_WITH_BASE=1`. For changes to the interface between
Player and Base that add no private files, `PLAYER_WITH_BASE=only`
keeps the current starter and USB updater.

For an update or rollback that drops Player, the trial page says
**Player removal needs approval**. Choose **Confirm Now** only if
you want to remove Player and its saved sign-ins. From a computer, use
`./alone.sh root@TV update FOLDER --from "$saved" --remove-player` from the computer.
Here `saved` names the archive currently installed. For an older paired
folder, omit `--from "$saved"`.
The computer checks both versions before starting the trial.
The TV never confirms this removal automatically. A confirmation sent for
an ordinary update cannot approve it either. **Go Back** keeps the old
version and its sign-ins.

Confirming removal clears all local Player sign-ins and Assistant
Access before the new version becomes permanent. If power fails then, you may need to sign in
again on the old version. Reinstalling the app does not restore
those sign-ins. The TV keeps the app lock and PIN. Older development
versions may lack this cleanup. Sign out before returning to one
of those versions, even when using a recent computer tool.

## The steps

`make build-base OUT=FOLDER` puts `alone.sh` beside the programs. Each step is a command of its own:

```sh
PROGRAMS=FOLDER ./alone.sh root@TV prepare
```

| Command | What changes on the TV | The way back |
|---|---|---|
| `prepare` | nothing | |
| `drive FOLDER` | nothing. It writes the restore package onto a mounted USB drive | |
| `drive FOLDER RELEASE --from ARCHIVE` | nothing. Signs a [prepared update](#preparing-an-update-with-lumo-hub) after checking the installed archive | |
| `release` | a new folder and a link in `/system/lumo` | delete them |
| `first` | `partition_mount.sh` becomes `lumo-first`, and the TV restarts. The login moves to port 22 and takes the keys of the owner's own server over | `back` puts the original file back |
| `clean` | nothing. It names what would go | |
| `clean now` | everything goes that is not in the table above | none on the TV |
| `update` | a new release starts once. After a minute of work it becomes the only one | the next start has the old one |
| `update FOLDER --from ARCHIVE` | update using the exact [prepared package](#preparing-an-update-with-lumo-hub) and installed archive | the same trial protection as `update` |

Try restore mode and a start after the plug was out, both after `first` and before `clean now`.

`prepare` keeps a folder on the computer, `~/.local/share/lumo-tv/owner`. It has the private key that signs the packages, and
firmware that belongs to the radio's maker. Keep a copy of it, and never publish it.

## Preparing an update with Lumo Hub

For a [reviewed update](changes/hub.md#release-for-a-tv-already-running-lumo),
use its prepared folder. Building again picks up the current checkout,
including any edits made since the review.

On the computer used for the clean installation, use a new private folder
outside the checkout. This builds an update for that TV without connecting
to it.

```sh
make build-hub-release OUT="$HOME/.local/share/lumo-tv/releases/watch"
```

The [builder](../tools/hub-release.sh) requires the saved `release.tar`
and matching `parts` in the owner directory. It reconstructs the starting
release and compares every byte. It keeps the network program, login,
radio files and public keys intact. It also keeps the USB updater
if the saved release has one. Older releases without it stay that way.
It builds the base, phone service,
inventory tool and Hub together twice, validates the local catalog and
checks the package with [the TV's reader](../start/examples/check_release.rs).
The first program stays in place.

Keep both `release.tar` and `release.txt` private. The latter contains
the required starting version, new version and SHA-256 of the archive.
It checks for a changed file. Only use a package you built and reviewed.
No private signing key goes into the update. The local USB files are
untouched.

### One update for the ready changes

Keep one [fixed fallback](handoff.md) separate from the running release.
The normal app builder writes only a forward update. For a single
build, use its folder as `ready` below. Set `saved` to the exact
`release.tar` currently installed. Each later build can use the previous
build's archive as its input without installing that intermediate version.

To deliver several checked changes together, set `final` to the last
build's `release.tar` and `ready` to a new private directory path. Run
this command once to bind that archive directly to the running release.

```sh
python3 -BI start/release.py "$final" --installed "$saved" --stage-update "$ready"
```

Send the update in one restart with the normal updater.

```sh
bash start/alone.sh root@TV update "$ready" --from "$saved"
```

For a USB package use `drive FOLDER "$ready" --from "$saved"` instead.
The saved USB reader still checks the package. Preparation and signing
do not replace that reader. The forward path checks both archives, the
component manifest, owner login keys, radio files and unchanged Web
Engine receipt. Full engine migrations use their separate Web bundle.
Older paired folders still use `update FOLDER` or `drive FOLDER RELEASE`
without `--from`.

If an update fails, check what the trial kept. If the TV is already at
the fixed fallback, fix the problem before retrying. When the Web Engine
is unchanged, use the same two commands with the running release as
`saved` and the unchanged fallback archive as `final`. If the engines
differ, use the [Web return procedure](#return-across-a-web-engine-change).
This applies to a working TV that accepts the normal updater. It does
not establish device recovery.

The command checks the archive before connecting. The builder
and updater both reject releases marked `SUPERSEDED`, including through
file links. They also reject the older Cast player layout with a bridge
but no software decoder notice. The updater reads the TV's current
version before sending any files. A pending update, a different starting
version or a changed package stops the transfer.

After restart the updater checks the running version and pending updates
before each attempt to keep the trial. If the previous version returned
or another update is waiting, it stops without settling that release.
Keep a single TV slot throughout. The status read and the command to
keep the release are separate operations. Keep the prepared archive
after installation. For a later Hub build use
`HUB_BASE=/absolute/path/to/that/release.tar` to start from it.

For the [Web Engine edition](../web/README.md#build-a-private-release),
use `make build-web-release` with that same starting archive. Keep its
controller in later releases. Install the matching runtime after checking
the new Hub release. The runtime and web apps are independent of the
boot and USB files.

### Return across a Web Engine change

Use this path only if the installed release and the fixed fallback
have different Web Engines. The regular forward command rejects that
case. Keep both full engine folders with their receipts and payloads
beside the respective archives or in the private releases directory.
An app-only update can have just a receipt if its complete engine
is still there. The first controller built with this support remembers
the starting engine. Later controllers keep that destination when
the immediate predecessor changes. It authorizes returns only.

After a failed update, first read the settled system version. If it
is already the fixed fallback, leave it in place. Otherwise set
`saved` to the exact installed system archive and `final` to the
unchanged fallback archive. Use a fresh private directory for
`return_dir`. Prepare it only when needed. Close any open Web app.
The following check reads the TV without changing it.

```sh
python3 -BI web/baseline.py "$saved" --stage-return "$final" "$return_dir"
python3 -B web/install.py root@TV "$return_dir" --undo-upgrade --check-only
```

The installed controller must authorize the fallback engine. The
check also verifies both complete payloads, the release pair and
available space. Stop if the check fails. After it passes, restore
the engine first. Wait for successful inventory and payload readback
before applying the system archive.

```sh
python3 -B web/install.py root@TV "$return_dir" --undo-upgrade &&
    bash start/alone.sh root@TV update "$return_dir/rollback"
```

If the transfer stops, check the running system again. With the same
settled source, repeat the check and use the same directory to finish.
The top-level archive is marked `SUPERSEDED` so it can only identify
the running system. The only installable side is the exact fallback
under `rollback/`. Verify the login, the settled version and Web apps
after restart. Keep the original fallback and both engine folders.
This procedure requires a live TV with working SSH.

### Changing one part

A release for a TV with Hub, Web Engine and Chromecast can also change a single part. Everything
else stays the same, byte for byte, so a trial on the TV says something about that part alone.

```sh
make build-base-update HUB_BASE="$saved" OUT="$new"
make build-part-update PART=network HUB_BASE="$saved" OUT="$new"
```

| Command | What changes |
| --- | --- |
| `build-base-update` | `lumo-base` |
| `build-part-update PART=hub` | Only `lumo-hub`. Requires Hub already installed. The catalog, Base, Web Engine and optional apps stay in place. |
| `build-part-update PART=network` | `lumo-net` |
| `build-part-update PART=phone` | `lumo-phone` |
| `build-part-update PART=base-phone-network` | `lumo-base`, `lumo-phone` and `lumo-net`. A TV with the Bluetooth program also needs `BLUETOOTH_ACTION=update`, which replaces that one as well. |
| `build-part-update PART=web` | Only the Web controller, `lumo-web`. It requires a qualified Base and Cast combination. The active engine and [fixed return](#return-across-a-web-engine-change) stay the same. |
| `build-part-update PART=updater` | `lumo-start` and `lumo-update`, for the [update from the menu](#an-update-from-the-menu). Its page also needs a `lumo-base` that knows it. |

Both commands also take `DESKTOP_ACTION=add`, `update` or `remove` for
[the program of Lumo Desktop](desktop.md#its-program-in-a-release). `PART=desktop` changes only that one.

`saved` is the `release.tar` that the TV runs, and `new` a new private folder. Install it with
`alone.sh ... update FOLDER --from "$saved"`, as above. The `release.tar` in it is the start for the next part.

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

When somebody starts something on the receiver, the TV changes to Chromecast by itself. It goes back five seconds after the
end, unless a person has chosen another input meanwhile. **Show Casts at Once** on the page of Chromecast turns this off, for
example for a TV that is the screen of a computer. A cast opens no input that needs a PIN.

With Quick Start under **Power Mode**, a cast also turns the TV on. Only a phone or another program in the same network can do
that, by starting something. A question, a phone that comes back, or a receiver that starts again leaves the TV off, and so does
the cast during which somebody has turned it off. A minute after the end the TV turns off again, unless somebody has pressed a
key or chosen an input meanwhile. **Casts Turn On the TV** is the switch for this. In Eco Mode the processor has no power while
the TV is off, so no cast arrives.

Before Lumo Remote sends a page, it asks the TV for the number of its receiver, so that no other device can answer for it. The
TV tells paired phones that number as `google_cast_id` in the folder `cast` of its settings, and as `google_video` the largest
video that its own decoder takes, `1920x1080@60`. Both are there once the terms are accepted. Without `google_video` a phone
should send no more than 1280x720 with 30 pictures per second.

An app can store settings or a sign-in on the TV when somebody casts it. The receiver itself never writes to the TV's
storage. Lumo copies the local storage of the apps into `/data/lumo-cast/pages`, where only root can read it, and gives it
back at the next start. Everything else ends with the receiver: databases, caches and cookies. So does the account in
YouTube, because YouTube's page for Cast never stores that.

**Remember App Data** on the page of Chromecast in the menu is the switch for it. Turning it off deletes the copy at once.
So does turning off **Google Chromecast**, a TV made as new, and `cast remove` with the next start of the TV. The copy can
hold sign-ins, so it is in no message, no report and no release, and nothing copies it to another computer.

A copy is made a few seconds after the receiver has written something, at most every five minutes to spare the flash
memory, and whenever the receiver ends. It has at most 16 MB: the browser lets each app store 10 MB, and YouTube needs less
than 100 KB. If there is more, or if less than 32 MB would stay free, the log says so and Chromecast works without it. What
an app has stored in the last six minutes can be lost if somebody pulls the plug, but not if the TV is turned off.

### Building the playback library

The [software player](changes/cast.md#software-playback-on-the-tv)
completed a local clip on the TV with skipped pictures and quiet sound.
After the [sound correction](changes/cast.md#sound-level-correction),
the owner confirmed clear audio on replay. The installed
[Cast graphics update](changes/cast.md#cast-graphics-on-the-tv) uses
the [optional GPU build](#optional-cast-graphics). On the same clip,
fresh display exchanges rose from 93 to 151 of 300 decoded pictures.
Video skips remain unresolved.

Normal media starts at the source level. The sender can turn it down or
mute it. Restarting the receiver resets the media level to 1.0.

The [previous hardware decoder trial](changes/cast.md#on-the-tv)
ended in a restart. Keep that version out of updates. Its [mistake is
understood](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard). The following
commands only prepare and test files offline.

The normal `make build-base` launcher displays Cast pages. The optional player
needs a matched base, receiver library and launcher built by
`make build-cast-release`. The launcher links the pinned FFmpeg H.264 decoder
for ARMv7. The receiver loads Lumo's separate GNU ARMv7 library. Linking
that library needs a private, local copy of the locked system's `/lib`.
Keep it, the receiver image and the build output outside the checkout.

```sh
make fetch
make fetch-cast-media
make test-cast-player
make build-cast-media CAST_LIB="$private_lib" OUT="$work/media"
```

Use fresh output directories under a private scratch directory (`work`).
Set `private_lib` to the local library directory. The host check needs a C
compiler, `llvm-ar`, FFmpeg with the x264 encoder, and the development
files for libavcodec, libavutil, GLES 2 and EGL. The Cast page test
needs Mesa with software rendering and a surfaceless EGL display. It
compares each pixel in a private 1080p buffer without opening a window. The bridge, player, compositor, socket
and base audio tests run without a TV. The last command compares two
builds of `libcast_lumo.so`. The standalone library is useful for checks.
The release command below rebuilds it with both of the other components.

For an already installed receiver, use the saved private archive of the
**running** system as `saved`. The following command builds and checks
an update offline. Use a new output directory. To retain the GPU renderer
on the reference TV, use the [graphics build](#optional-cast-graphics)
below.

```sh
make build-cast-release HUB_BASE="$saved" CAST_LIB="$private_lib" OUT="$work/update"
```

The builder reproduces the saved archive byte for byte and compares two
independent ARM builds. The default scope covers `bin/lumo-base`,
`bin/lumo-cast`, `bin/libcast_lumo.so`, `etc/licenses/FFmpeg-LICENSE`
and the version. It preserves the other programs, catalog, radio files
and owner access.

For a change confined to the receiver and its launcher, add
`CAST_SCOPE=receiver` to the same build command, including when using
the optional renderer below. This requires an installed software
player with its decoder notice. Verify the base protocol has not
changed. This scope retains the saved base byte for byte. Compare
the files in the resulting archive with the saved release. Check the
changed playback path on that exact Base at the candidate's one guest
start. Keep the [fixed fallback](handoff.md) unchanged.

For a change confined to one part, use `CAST_SCOPE=library` for
the receiver library or `CAST_SCOPE=launcher` for the launcher.
Both builds still check the launcher, library and decoder notice.
Only the selected file and version enter the update. The existing
notice must match. Verify that the private interfaces to the other
component and Base are unchanged. Check this combination once in
the guest. Use the [same update procedure](#one-update-for-the-ready-changes)
for all three scopes.

The launcher mounts Lumo's library read-only over `/cast/oem/libcast_lumo.so`
and over Google's empty `/cast/chrome/lib/libcast_avsettings_1.0.so` in the
receiver's private mount namespace. The receiver image stays intact.
The fixed fallback restores its own launcher and library together.
Future Hub and Web builds must start with the latest installed archive to
retain the matching launcher and bridge. No Google receiver or private
link-time dependency goes in the new library. Keep the entire prepared
archive private to this TV.

#### Optional Cast graphics

Use a fresh private build step for the [early renderer](changes/cast-presentation.md#starting-graphics-with-the-receiver).
The local build needs the [graphics toolchain](../web/gpu/BUILD.md),
the host EGL and GLES 2 headers, and the regular ARM library from the
owner's receiver image as `private_driver`. The build checks the pinned
SDK packages, makes two independent copies and compares all three Lumo
files. The resulting launcher carries no copy of the owner driver.
Keep the entire release on the owner's machine. The supervisor links
the SDK's static C library and libseccomp. Retain the matching sources,
notices and relinking inputs before considering any distribution.

```sh
export LUMO_GPU_LIB="$private_lib" LUMO_GPU_DRIVER="$private_driver"
export LUMO_CAST_GPU="$TMPDIR/gpu-cast"
bash tools/cast-gpu.sh
make build-cast-release HUB_BASE="$saved" CAST_LIB="$private_lib" OUT="$work/update"
```

With `LUMO_CAST_GPU` unset the existing software display build remains
available. Only the Cast window uses the extra three slots at 96 MiB.
The Web window and its release stay independent. At runtime the isolated
supervisor uses a read-only mount of the existing file in the receiver
image. Removing or disabling Cast takes that renderer out of use.
