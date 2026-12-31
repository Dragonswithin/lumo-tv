# Lumo Web Engine

Choose **Inputs → Lumo Hub → Apps**. **Lumo Web Engine** opens Screen
check. **Immich Lite** and **Litefin**, if installed, appear separately.
Each opens its own published web interface. Home can keep its assignment
on the phone. Nothing opens at power-on.

| Control | In an app |
| --- | --- |
| Arrows and OK | Move and select. On a text field, press OK to use the TV keyboard. An app may require a first OK to focus the field. |
| Phone text | With the keyboard visible, type on the paired remote and choose Done to replace the field. |
| Back | On the keyboard, delete or leave an empty entry. Back hides visible movie controls, then returns to the title. Back from a photo returns to its thumbnail. In an album, continue back to the album and side menu. At the top level, Back returns to Apps. |
| Exit | Close the app and return to the retained TV input. |
| Menu and volume | The TV keeps its own menu and audio controls. On the keyboard, Menu changes the character set. |

The [bench record](../docs/changes/web.md) separates display, typing and
network results from playback. A service may require its own origin policy,
a platform service, a codec or a login flow that is unavailable here.
Try a server address before entering credentials. Use HTTPS with a
certificate the TV trusts. The original trial clears sign-in and browser
storage on exit. The [updated controller](#saved-sign-ins) can retain one
session per configured app. Both installed packages request this feature.
The installed keyboard was checked with an empty field. Saved sign-ins
were exercised in earlier isolated visits.
Films with sound play through the TV's own decoder, also in 4K and in HDR.
[Films in web apps](movie/README.md) lists the formats. That takes an engine
with the parts for films and a base that knows them. With an older one of
either, an app that plays a film waits forever, and Back leaves it. Protected
films, APKs and general browsing are outside the Web Engine.

The installed [viewer 3 build](gpu/BUILD.md) uses Mali for
supported scrolls and fades. It avoids shading a moving shelf twice.
Litefin groups poster measurements before adding artwork to the page.
Base also animates the Settings panel over a connected HDMI signal.
WebKit still lays out and paints pages on the CPU. See the
[on-set timings](../docs/changes/web-graphics.md#silent-checks-on-the-reference-tv).
The [ARM guest results](../docs/changes/web-graphics.md)
include a separate offline build of Litefin with a generated H.264
movie.
The [platform comparison](../docs/changes/web-platforms.md) covers
the built-in WebKit video route, its current limitations and separate
picture and control layers.

![Hub's first page with a card for each of two web apps](../docs/lumo-web.png)

## Find an app

For the development order, real-TV results and choices about graphics,
saved accounts and playback, see the [Web Engine plan](../docs/web-engine-plan.md).

The TV's **App Store** handles small local packages. The owner installs
these third-party web trials separately from the computer. From the
Lumo TV checkout, run `python3 -B web/trials.py --list` to see the
reviewed versions, network permission, package sizes, test results and
source downloads. Listing them works offline and never connects to a TV.

| Package | Service | Updated viewer on the TV with disposable accounts |
| --- | --- | --- |
| [Immich Lite 0.3.2](https://github.com/cgbeaulieu/immich-lite/releases/tag/v0.3.2) | Immich 4.0.1 | Signed in through a proxy allowing this browser origin. Opened a photo and returned to the timeline. Reopened with the session saved. |
| [Litefin 2.12.0](https://github.com/MoazSalem/litefin/releases/tag/v2.12.0) | Jellyfin 12.4 | Signed in with Quick Connect, browsed twelve generated titles, opened movie details and went back to the row. Reopened with the session saved. Films played in the emulator only. |

These [offscreen checks](../docs/changes/web.md#release-files-on-the-tv)
used temporary files in memory. The installed viewer still uses the
original rendering path and forgets each sign-in.

For more candidates, check [Jellyfin's client directory](https://jellyfin.org/downloads/clients/all/)
and [Awesome Immich](https://awesome.immich.app/). Look for a
remote-friendly web interface that can run from locally packaged
HTML, CSS and JavaScript. Check its license, publisher and dependencies.
An Android APK, a native TV binary or an app that depends on another
platform's services needs a separate compatibility review.

### Open the trial apps

1. In **Apps**, choose **Litefin** to connect to a Jellyfin server
   or **Immich Lite** for an Immich server. Reopen Apps to pick up
   a newly installed package. Check the [server results](../docs/changes/web.md#browsing-on-isolated-servers)
   before trying an account.
2. Check the server address. If it is blank, enter the full address
   including the scheme and any port.
   For example, a test installation might use `https://photos.example`.
   The server must be reachable from the TV. A server or proxy that
   filters browser requests may need to allow the app origin. The
   installed first viewer uses `lumo-app://bundle` for both. Viewer 2
   keeps that address for Immich Lite and gives Litefin
   `lumo-app://app-litefin`. Other packages get their own origins.
   Keep normal server access controls in place.
3. Litefin with a configured server can open the sign-in screen
   directly. If the address form appears, select **Connect**.
   In Immich Lite, move down to the sign-in method and fields. A
   configured copy checks the photo server when the form opens.
   **Server found** means its public ping returned the expected answer.
   Allow time for a visible focus change before pressing OK.
4. On the first release Back closes the whole app. The updated viewer
   sends Back once per supported inner screen, including an Immich Lite photo, its collection and its section. If that screen stalls,
   another Back closes the app. A configured package supplies its original server again on
   every visit. Other packages ask for the address again. Closing the
   browser clears its temporary files. Sign out inside the app to
   request a server logout.

With private server addresses, Litefin fetched the Jellyfin sign-in
list on the TV. Immich Lite reached its server through an owner-managed
HTTPS route. No household account was used.

In an isolated guest, Litefin opened a Jellyfin 12.4 library with
a test profile. The clip's details stayed blank. Immich 4.0.1 returned
an error on the browser's permission check before sign-in. This can
look like a wrong address even when the server is reachable.
Changing the password cannot fix a failed permission check.
In a second guest test, a temporary server-side proxy allowed the app
origin. Immich Lite then showed the timeline and a full-screen photo
preview. Lumo installs no proxy. Keep a private server's access
restricted to trusted clients.

## Build a private release

Use the same locked Rust toolchain and crates as [the base](../base/README.md).
The build uses Python 3.11 or newer, Bash, curl, bsdtar, GNU tar, Clang
and LLVM tools, LLD, readelf, pkg-config, Meson, Ninja, update-mime-database
and the project's unprivileged mount namespace build. Build in the Lumo TV
checkout on the development machine. Keep the output outside the repository.

```sh
make test-web test-hub check-hub-release
make build-web-release OUT="$HOME/.local/share/lumo-tv/releases/hub-web"
```

[build.sh](build.sh) downloads the exact ARM packages and sources in
[dependencies.lock](dependencies.lock) and, for films, in
[movie/inputs.lock](movie/inputs.lock) into a temporary build tree. Each
input is checked by SHA-256. The build never installs a Debian package
on the host or executes its package scripts. It builds Mesa's software
renderer and Bubblewrap, stages the shared-library dependencies of
[WPE WebKit](https://wpewebkit.org/release/) and compiles Lumo's control
programs twice. The TV's release reader checks the completed support
archive. Third-party notices and dependency records remain on the PC.

The builder starts with `$HOME/.local/share/lumo-tv/owner/release.tar`
and the corresponding owner parts. Set `HUB_BASE` to the exact already
installed release archive if it is newer. Preserve this private folder.
Its release includes this owner's access files. Do not publish it.
Keep separate packages for other owners. Never send the build directory,
source patch, IPKs or development tools to the TV.

## Separate browser for the optional TV desktop

The desktop build compiles the launcher and relay with `-DLUMO_DESKTOP`.
It supplies its own root, engine at `/data/lumo-extras/web` and private
`/run`. The regular TV build leaves this switch unset. Both use the same
process checks and system call filters.

The [account list](runtime/ipc.h) sets the first user and group number
for each browser. The three roles use consecutive numbers. A build that
overrides `UI_UID` must use the same value in both programs and reserve
all three numbers. Desktop accounts start above the graphics accounts.

| Process | TV | Desktop | Writable desktop folders |
| --- | ---: | ---: | --- |
| Window | 26183 | 26189 | `/profile` and `/Downloads` |
| Web page | 26184 | 26190 | None |
| Network | 26185 | 26191 | `/cookies` |

Before launch, provide the three folders under `/data/desktop` in the
desktop root. The parent must belong to root and allow writes only by
root. Set each folder's owner and group before setting its mode. The
launcher checks the exact values, refuses symbolic links and uses
*nodev*, *nosuid* and *noexec* for each mount.

| Folder | Default owner | Group | Mode |
| --- | ---: | ---: | ---: |
| `profile` | 26189 | 26189 | 0700 |
| `Downloads` | 26189 | 7349 | 2770 |
| `cookies` | 26191 | 26191 | 0700 |

Only Downloads is shared with the desktop user. The directory's setgid
bit gives new files the desktop group. The window's creation mask is
0007, so a file requested with mode 0666 gets 0660. An application that
requests a private file still gets one. The window does not join group
7349. The online network process alone gets the read-only resolver and
certificate files. Temporary storage stays separate per process.

### Desktop browser work still open

The [TV viewer](runtime/view.c) opens a packaged app. It has no desktop
file picker. A picker must restrict the list to Downloads and say
“Only files in Downloads are available.” WPE's file chooser passes
paths to the other processes. Those processes cannot open Downloads.
Uploading a chosen file needs a way to hand over that file alone.

The viewer uses an ephemeral network session and the document viewer
cache model, which disables caching. The desktop targets of a 64 MiB
cache and 50 MiB per site remain unimplemented. WPE WebKit 2.54.6's
GLib API offers cache models without a byte limit. Its data manager
accepts an origin storage ratio only at construction. The network
session creates that manager internally and exposes no such option.
A size limit on a shared folder cannot enforce a per-site quota.

Run `python3 -B web/test_pack.py Runtime` to check role arguments,
folder permissions and creation masks without starting a browser or
mounting any folders.

## Installation on the matching Lumo-only TV

Use the [existing release procedure](../docs/alone.md) after the
[board checks](../docs/board.md#when-a-change-is-allowed) when the owner
allows the installation. The first command updates the Hub support
release and restarts the TV once. Check the returned version, phone,
picture, sound and login before continuing. The second sends just the
engine to the running release. It checks the installed files afterwards.

```sh
bash start/alone.sh root@TV update "$RELEASE"
python3 -B web/install.py root@TV "$RELEASE" --engine
```

`RELEASE` is the private output directory. Use the owner's existing pinned
SSH login. Both commands accept its usual `SSH` setting. If an intervening
system-only update retained the same engine, use the current system
release as `RELEASE` and add `--runtime-folder "$ENGINE_FOLDER"` to the
Python command. The installer checks both the running release identifier
and the engine digest embedded in its controller. Transfer one app
at a time. For a reviewed web directory with a nonempty `index.html` at
the root, use a new private output file outside the site.

```sh
python3 -B web/pack.py "$WEB_DIRECTORY" albums "Albums" "$PACKAGE"
python3 -B web/install.py root@TV "$RELEASE" --app "$PACKAGE" "$SHA256"
```

Use the reviewed SHA-256 printed by the first command. Offline is the
default. Add `--online` to the pack command only for an app allowed to
reach the network, including local services. The permission is part of
the fingerprint. Check the publisher and upstream files independently.
A fingerprint identifies bytes. It does not identify a trusted publisher.
Only package the app's static web files. No platform service, native
program, app-store entitlement or phone credentials go into this format.
The package limit is 12 MiB in at most 768 files, with at most 8 MiB
in one file and up to eight installed apps.

### Get an app from the Internet

**System → Apps → Web Apps → Install From the Internet** shows the apps that Lumo TV offers. The
row **Web Apps** in Hub's App Store leads to the same page. Both rows are only there while the list has
something for this TV. An app is chosen there, then its page
shows publisher, version, size, what it may reach, its license and where its source is, and only
**Install** or **Update** gets it. Web Engine and Lumo Player have to be on the TV. The other rows are
those of [an app from a USB drive](#install-an-app-from-a-usb-drive).

- The TV asks for the list only when somebody opens this page or Hub's App Store. It says nothing about
  itself, and the server sees only the address of the home network, as with every website.
- Without a network the last list keeps the rows there, and the page says that the apps can't be reached.
- The list is signed with a key of its own, and [`list.pub`](list.pub) is the public half that the TV
  knows. The list has the SHA-256 of every app, so an app needs no signature.
- The TV keeps the newest list that it has seen in `/data/lumo-extras/web-list` and refuses an older one.
- `lumo-player fetch` does the download as Player's user, because Player has the HTTPS client and the
  public certificates. [`online.rs`](src/online.rs) checks what comes.
- These packages have nobody's server in them, so [a sign-in](#saved-sign-ins) lasts for one visit. An
  update from an owner's package to one of these deletes the saved sign-in, and the page says so.

The list and the apps are the files of the release `web-apps` in the GitHub project. A release needs no
commit for a new version, its address never changes, and large files stay out of Git. GitHub sends each
download on to another server, and `fetch` follows that.

Make the key once and keep it on the owner's computer. Without its public half in `list.pub` every list
is refused.

```sh
KEY=~/.local/share/lumo-tv/web-apps-key
install -d -m700 "$KEY"
test -e "$KEY/owner.pem" || (umask 077; openssl genpkey -algorithm ed25519 -out "$KEY/owner.pem")
openssl pkey -in "$KEY/owner.pem" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n' > web/list.pub
```

For every new list, make all packages, sign, and upload the list last. The release itself is made
once, with `gh release create web-apps --latest=false --title "Web apps" --notes "For Lumo TV"`.

```sh
OUT=$(mktemp -d /var/tmp/lumo-web-apps.XXXXXX)
python3 -B web/pack.py --online --publisher "Name" --version 1.0 --license MIT --source https://example.org/albums \
  "$WEB_DIRECTORY" albums "Albums" "$OUT/albums.lwa"
bash web/list.sh "$KEY" "$OUT/release" "$OUT"/*.lwa
gh release upload web-apps "$OUT"/release/*.lwa --clobber
gh release upload web-apps "$OUT/release/lumo-web-apps.bin" --clobber
```

The list has only apps that do something [Lumo Player](../docs/lumo-player.md) doesn't, and that run
unchanged. If an app would need our own changes, Lumo gets a part of its own instead. The package has to
contain the text of the license, and [licenses](licenses) has the common ones. A changed package needs a new
version, because the TV offers an update only then. A list without any app, made with `list.sh` and no
package, takes both rows away again. They are also missing while `list.pub` is empty, and then no TV asks.

### Install an app from a USB drive

The TV can do this without a computer, in its menu under **System → Apps → Web Apps**.
Web Engine has to be installed already. Only the file itself is made on the
owner's computer:

```sh
python3 -B web/pack.py --publisher "Name" --version 1.0 "$WEB_DIRECTORY" albums "Albums" "$PACKAGE"
bash web/drive.sh "$PACKAGE" /path/of/the/drive
```

`drive.sh` signs the package with the key of the owner's releases and writes
`lumo-app.bin` to the top folder of the drive, which holds one app at a time.
[The desktop's file](../docs/desktop.md#installing-updating-and-removing) has the same form
under another name, so the TV never takes one for the other. Add `--experimental`
to the pack command for an app that is still a trial, and `--online` as above.

An app can also be for the website of a service: `--online --opens https://tv.example.org/live`.
The address has https, a public name in small letters and no port, `?` or `#`. The package's own
`index.html` is then for a service that can't be reached. Such an app keeps nothing between visits,
and the page before the installation names the website. An older `lumo-web` refuses the package, and
with an older Web Engine the app doesn't open.

On such a website:

- The page itself stays with the host of its address, also after a redirect. Frames inside it, such as
  players, may come from other hosts, always with https. New windows, downloads, dialogs and
  permissions are refused as in every app.
- It reaches public addresses only, not the TV itself and no device at home. `lumo-net` has a
  [rule in the kernel](../net/src/going.rs) for that. So an app can't open the website of a server at
  home this way. Such an app brings its own pages, as Litefin and Immich Lite do.
- The arrows move the focus, unless the page does that itself. Back goes back on the website and
  closes the app on its first page. Exit always closes it.
- The app's own page appears if the website has no public address, a wrong certificate or no answer, or if it
  leads to another host at once. A server that accepts and then says nothing takes 10 to 20 s.
- The website hears `LumoTV/1` at the end of the browser's name, and never the name of another one.
- Films play as in the other apps. Protected films don't, see [protected films](../docs/drm.md).

1. **Install From USB** checks the signature, the size, the hash and the same limits as
   `install.py`, and writes nothing. The page then shows publisher, version, size, what the
   app may reach and whether it is experimental. For an app that is there already it
   also shows the version on the TV.
2. **Install** or **Update** reads the drive again and only takes the package that
   the page has shown. The card in Hub appears by itself.
3. The page of an installed app has **Update From the Internet**, **Update From USB**, **Turn Off** and **Remove**. Remove
   asks first, and for the PIN if there is one. It deletes the sign-in too.

An update keeps whether the app is on, and a saved sign-in if the new version
is for the same server. It works only while no web app is open. A power cut
in the middle leaves the old or the new version. Only between the last two
renames neither is in Hub, and the next installation then brings the old one
back.

Base calls `lumo-web usb-look` for the first step and `usb-install SHA256` for
the second. [`usb.rs`](src/usb.rs) has both, with the reasons in their exit status.

### Pages of streaming services

[The list of the streaming apps](../line/src/streaming.rs) can name the Web Engine for a service, with
`"browser":"lumo"`. `lumo-web open ID` then goes to the service's page for this TV without a package
([service.rs](src/service.rs)). It works like a website above, with these differences:

- The page takes the screen to be 1280 × 720 or 1920 × 1080, as the list says. WebKit draws a
  smaller page with every pixel of the TV, so its letters stay sharp.
- Where the page draws nothing it is black, not white. These pages write in white, and an old film
  leaves room at its sides.
- It hears the words of the TV's first browser at the end of the name, after `LumoTV/1`, and finds
  Lumo's [helper script](../streaming/src/answers.js) at the address where it looks for it. No serial
  number, no address and no number for advertisements is given.

Every page has the time zone of the TV's menu, and UTC as long as none is set. Base starts both browsers with
the zone's name from the zone database in `TZ`, such as `America/Los_Angeles`, because their own rules
know nothing else ([zones.rs](../base/src/clock/zones.rs)). The Web Engine needs a launcher with
[zone.h](runtime/zone.h) for that. The original's browser has rules from 2018, so its pages are wrong for
Greenland, Cairo, Gaza, Tehran and Norfolk Island, by an hour during a part of the year or all of it.
YouTube and Netflix read the zone in another form and don't get it yet.
- The page itself may go on to other hosts, always with https. The address may have `?` and `#`.
- The page gets the arrows, OK and every Back as keys, and closes the app by itself. Exit always
  closes it.
- If the service can't be reached, the app closes and Hub says so.
- What the page stores stays until the next visit, above all who is signed in. Each app has a folder of
  its own for that, `/data/lumo-extras/streaming/home-lumo/ID` ([kept.rs](src/kept.rs)). Only the
  network process of that app's visit gets it. All other websites still start with nothing.
  **Settings → Manage apps** in Hub has a row for the sign-in under each such app, with
  **Remove sign-in**. Lumo's reset removes all of them, and updates leave them alone.
- An app may store 64 MB, and 12 MB in one file. If it stores more, it closes and starts with an empty
  folder the next time, so the person has to sign in again.
- It has WebGL if the list says so, see below.

Hub shows such a service among the other streaming apps, as soon as the TV has `lumo-streaming` and an
engine whose launcher knows `LUMO_WEB_TV`. With an older engine it stays hidden.

The script needs an engine whose WebKit lets a page with https load it from the TV itself. Without
that the page opens, but many stop at their logo.

Lumo's list has the name, the size and the maker's number of each service, not its address. The address
comes from the list that the TV's first system downloaded, which the cleaner now keeps
([addresses.rs](../line/src/streaming/addresses.rs)). For a TV that was cleaned before,
[streaming_addresses.py](../tools/streaming_addresses.py) takes the addresses out of the owner's saved
copy, before `tools/streaming_put.sh` brings the folder. A service without an address stays hidden.

[The list](../streaming/apps) has 103 services for this engine, as seen on a PC on December 31, 2026.
On the TV, CBS News has played its live channel. Haystack News, Bloomberg, FilmRise, Plex and NFL
have opened there.

- **48 play** a film, a live channel, radio or a game without an account. Of Screambox and RetroCrush
  only the live channel does, and of MagellanTV the first five minutes of a film.
- **55 open** their first page, their sign-in, their terms or the menu of a game. In 48 of them the
  arrows work there. In Pixel Dash nobody has tried them. The other six,
  Amazon Music, Blackdove, CNN, Passionflix, PBS and ZEE5, only have one button or a code for
  a phone, so there was nothing for the arrows to do. What comes after an account, terms or an age is
  not known, because only the person at the TV can answer that. Their films may be protected, and then
  this engine can't show them.
- **Two of the 55** want a number of the device, see below. Without it Bloomberg's server
  plays nothing and Angel Studios shows no code to sign in with.

**The number of the TV** is a random one that the first system made for itself and gave to every app. Bloomberg,
Angel Studios, FOX One and Fox Nation ask for it. Lumo has none, and leaves the answer empty. An owner
with a saved copy of the TV can put its own number back with
[device_number.py](../tools/device_number.py). Then only these four get it, if their line in the list has
`"device":true`, and only pages at the service's own host. Each of them can recognise the TV by it, and so can every script
that such a page brings along. It is in no argument of a process, no line of a log and no message of `look`, which for such an
app keeps only the picture. The picture has the number if the page shows it. The serial number, the network's
address and the number for advertisements stay empty for them too. See
[device.rs](../line/src/streaming/device.rs). Lumo's reset leaves the file on the TV.

Not in the list are services that refuse, have ended or stop with an error here. TV One is one of
them, because its own page doesn't let the arrows reach a film. Services with protected films need the
TV's own browser and stand in the list without this engine.

FilmRise, HappyKids, CoComelon, LEGO TV, Bally Sports, FloSports, Fandor, RetroCrush, Bob Ross, The
Archive, Midnight Pulp, Screambox, TuneIn, Angel Studios, Pixel Dash, Family Feud Game and the games in
Free Games are drawn with [WebGL](#webgl). These services stay hidden until the engine has it.

TuneIn, Stingray Karaoke, Curiosity Stream, Filmzie, PAC-MAN and the other games need an engine whose
WebKit lets the timers of a page run while it draws. Without that they stop at their logo.

### Look at such a page from afar

For somebody who cannot see the TV, root can put an empty file `look` into
`/data/lumo-extras/streaming` before the app opens. This is the same as for
[the TV's own browser](../line/src/look.rs), and all of it is for root alone:

- `picture` in that folder gets the page each time `look` is written again. It is a PPM picture of
  1920 × 1080. Where the page leaves room for a film it is black, because the film never comes there.
- `messages` gets what the engine says, and the errors, warnings and failed loads of the page.
  Addresses lose what stands behind `?` or `#`. The page's part needs an engine whose launcher knows
  `LUMO_WEB_LOOK`.
- The kernel's log gets a line every ten seconds while a film plays: how far it got, how many
  pictures were shown and left out, and how often it had to wait. The first line has one pause more,
  because every film begins with one.

Only the pages of streaming services can be seen this way, never an app that somebody installed.
Remove `look`, `picture` and `messages` afterwards.

Without `look`, the kernel's log still gets one line when any web app ends by itself, such as
`Web app: vix has ended by itself, exit status: 3`. With 0 the page has closed itself. 3 is from the
viewer: the page's process is gone, or the first page did not load. Other numbers below 128 are from
[the launcher](runtime/launch.c), and higher ones stand for a signal. With 1 `lumo-web` did not open the
app at all, or could not go on with it.

### WebGL

About 30 streaming apps draw their menu or their games with WebGL. Without it they show nothing or
buttons that nobody can read, and Angel Studios closes itself after two seconds. 30 of them are in
[the list](../streaming/apps). With `"webgl":true` there, and only then, the process of the page may
use the TV's graphics chip:

- [graphics.h](runtime/graphics.h) makes a second node for the chip that only this process sees and
  may open. The TV's own node stays as it is.
- WebKit finds [our libEGL and libGLESv2](gpu/webgl/front.c) in Mesa's place. They load the
  driver that the owner supplied for the engine's `gpu` folder, so WebGL needs an engine with that
  folder.
- WebKit still draws the page with the processor. [picture.c](gpu/webgl/picture.c) copies each
  finished WebGL picture out of the driver's memory, see
  [the plan](../docs/web-engine-plan.md#webgl-for-the-streaming-apps). Such an app should use the page
  size 1280 × 720. When its first picture is shown, the page's process says on its error output which
  way it uses.

Every other page has no WebGL, no graphics chip and no new library in its process.

### Recreate the reviewed packages

[trials.py](trials.py) knows the two [reviewed downloads](../docs/changes/web.md#packages).
Run it on the owner's computer. Use a private output directory outside
the checkout. The script checks the download and the resulting package.
It reads only the named app's static assets, ignores platform services,
and never executes package scripts. With `--archive FILE.ipk` it uses
a local copy of that exact download. Run one command per app.

```sh
python3 -B web/trials.py --online immich-lite "$OUT/immich-lite.lwa"
python3 -B web/trials.py --online litefin "$OUT/litefin.lwa"
```

The printed fingerprint is the `SHA256` for the `--app` command above.
These packages use the publishers' respective licenses. Keep them
outside the system release. Remove the temporary packages from the
computer once their installation and verification are complete.

### Set a server for each visit

Put one HTTPS base address per app in an owner-only text file outside
the checkout. Include any required base path and omit the API suffix.
For example, the file for a private photo server might contain
`https://photos.example.test/tv`. Use a fresh output directory.

```sh
python3 -B web/trials.py --online --server-file "$PRIVATE/litefin.url" litefin "$OUT/litefin.lwa"
python3 -B web/trials.py --online --server-file "$PRIVATE/immich-lite.url" immich-lite "$OUT/immich-lite.lwa"
```

The builder verifies the unmodified trial first. Those two commands
change only `index.html`. It sets the app's server preference in the empty browser
session before the app starts. Immich Lite also checks
`/api/server/ping` without cookies. The server or its proxy must
accept this origin for the required requests, including preflight.
The helper leaves the server configuration to its owner.

Use the new package fingerprint for installation. The address is
visible in the app and its files. Keep both files and packages private
and never include a password, API key or access token. The builder
rejects URL user information, queries and fragments. A server change
requires a new package if it should last beyond the current visit.

### Saved sign-ins

The updated packages require viewer 2. Use `--tv` to apply the
remote and display adjustments. Use `--remember` with a private
`--server-file` to save a session for that server. Both switches are
optional. Start with a fresh output directory.

```sh
python3 -B web/trials.py --online --tv --remember --server-file "$PRIVATE/litefin.url" litefin "$OUT/litefin.lwa"
python3 -B web/trials.py --online --tv --remember --server-file "$PRIVATE/immich-lite.url" immich-lite "$OUT/immich-lite.lwa"
```

In Litefin, use **Quick Connect** and approve the displayed code in
an already signed-in Jellyfin client. Alternatively, select the username
and password fields with the arrows. OK opens the TV keyboard. Finish
each entry with **Done**, then choose **Sign in**. The TV never saves the
password or the code. Immich Lite can retain a login token. Its API key
mode lasts only for the visit.

In the development viewer, each visit restores a login once. The
viewer then removes the startup script that held it. A reload can
still report a new login or a sign-out. Clearing browser storage
during a visit cannot load the opening account again. A failed
Immich account check due to a lost connection keeps the session.
An authentication rejection for the current account clears it.
If the server is offline, signing out still removes the local sign-in.
Check the server's sessions once it is reachable to revoke access there.

When a different account takes over, the development controller
removes the old saved login first. It saves at most one new login
per second during a visit and flushes a pending choice on exit.
Sign-out takes effect immediately. If the TV cannot write the
replacement you may have to sign in again.

The development viewer sends a sign-out if a replacement exceeds
the saved account limits. This leaves the new account active in
the page for this visit, and prevents reopening the earlier one
on the next launch. Both apps can save a later valid selection.
The controller still checks all fields and rejects oversized messages.

The TV stores a private session record outside the browser mount. A
valid record grants access to that service, so anyone using the TV
can open the account. Use **Apps → Litefin sign-in** or **Apps → Immich
Lite sign-in**, select **Forget sign-in** and confirm with OK to clear it
locally. This works offline. The default choice keeps the sign-in.
The equivalent owner command is `/system/bin/lumo-web forget litefin`
or `/system/bin/lumo-web forget immich-lite`. Clearing a local sign-in
does not revoke the server token. Removing the package deletes its
record. Disabling the app keeps it.

The [factory reset in this source tree](../base/README.md#what-it-keeps-on-the-tv)
removes the whole Web app directory, including installed server presets.
It leaves the Web Engine in place. While a reset is pending the controller
refuses to reopen an old session, including through its command line.

### Updating an installed runtime

Set `HUB_BASE` to the installed private `release.tar` and
`WEB_SCOPE=runtime` for a controller or engine update. The builder checks
the actual Base and Cast pair and replaces only `bin/lumo-web` and
`etc/version`. It identifies the current engine receipt in that controller.
The previous payload can be next to the archive or in the local release
collection. To choose a different location, set
`LUMO_WEB_PREVIOUS_RECEIPT` to its absolute `engine.json` path. The
contents must still match. A new installation that also needs Base uses
`WEB_SCOPE=all` and requires matching sources.

The result includes the previous system bytes under `rollback/`, receipts
and a component list for each direction. If the engine changes, both
payloads stay on the host. After installing the prepared support update
and checking a fresh login, inspect free space and transfer the changes.

```sh
python3 -B web/install.py root@TV "$RELEASE" --upgrade --check-only
python3 -B web/install.py root@TV "$RELEASE" --upgrade
```

Switch the TV on before the system update, for example with
`lumo-cli key power-on`, and run the engine commands right after it.
The restart closes an open Web app. Until the engine
matches, no Web app opens. The engine commands need a kept system without
another update waiting. An update in standby stays on trial. `web/install.py`
then says "expected the matching settled Hub release", and Web apps
wait until the update is kept.

For a return to a fixed system across later app or engine changes,
follow the [fixed fallback procedure](../docs/alone.md#return-across-a-web-engine-change).
The build carries the original engine receipt forward. Keep its
complete payload on the host. Returning directly to that engine
requires a compatible layout and the controller's explicit approval.

For an undo while the new controller is running, use `--undo-upgrade`
in the same order, verify the previous engine, then use the independent
starter to apply `"$RELEASE/rollback"`. The engine commands also accept
a matching previous folder explicitly. Do not remove apps or sign-ins
to undo a runtime change.

For a release with
all earlier files and a controller that supports refresh, follow
the prepared support update with the command below.

```sh
python3 -B web/install.py root@TV "$RELEASE" --refresh "$PREVIOUS_ENGINE_FOLDER"
```

This sends only changed files. The TV checks their expected sizes,
permissions and hashes against the new release and verifies the
remaining files in place. It replaces the receipt last. If interrupted
before the new receipt, retry the same transfer after checking the
settled version and inventory. The installed apps and their network
permissions stay in place. A disabled runtime stays disabled. Use
`--engine` only for an absent runtime. An identical runtime needs no
transfer. Refresh accepts additions but cannot remove old libraries.
For the NEON build, use the [matched engine upgrade](gpu/BUILD.md#restricted-engine-upgrade)
and verify both payloads. The same upgrade takes a viewer 3 engine to one
with the parts for films, or to a repaired one with the same files, and back.
Its controller has to include the original receipt when built. Never mix an
older controller with a new runtime.

### Updating the controller without moving the engine

Use this for a controller change on a [supported starting archive](baseline.py).
The builder uses the two Web receipts in the starting program. On
its first upgrade from an older controller, the installed engine
also supplies the fixed return receipt. An engine migration still
requires the full Web procedure.

```sh
make build-part-update PART=web HUB_BASE="$SAVED" OUT="$NEW"
```

After [installing the system update](../docs/alone.md#changing-one-part)
and confirming its version, keep the starting `release.tar` as
`SAVED`. For either app operation below on a one-way release, pass
`--from "$SAVED"`. The host checks the two releases, the component
manifest and the installed engine before transferring the app.
No inverse folder or engine payload is needed for that transfer.

```sh
python3 -B web/install.py root@TV "$NEW" --from "$SAVED" --update-app "$NEW_PACKAGE" "$OLD_SHA256" "$NEW_SHA256"
```

### Replacing the two configured trial apps

The new controller can replace one configured package at a time. Keep
both package files on the computer. The host checks the requested hashes
and identity and sends the new package. The controller verifies the
existing installation, the requested replacement and the enabled state.
Both packages must be online variants of the same app. Generate each
from the same private server file and check both package hashes. The
controller checks the allowed file changes and cannot compare an
address embedded in the old page with the new server setting. Saved
or pending account state blocks the change.

For Litefin 2.12.0, a change to the playback modules requires the
two matching files together. The [controller](src/app_update.rs)
recognizes the publisher's pair and the [adapted pair](../docs/changes/web.md#checking-the-avc-listing-in-litefin)
by their file hashes. A package still needs its own approval and
matching digest. A different revision of either module needs review
before the controller can move to it.

```sh
python3 -B web/install.py root@TV "$RELEASE" --update-app "$NEW_PACKAGE" "$OLD_SHA256" "$NEW_SHA256"
```

Verify the installed inventory after each change. On Linux 3.10 a
directory replacement needs two renames. An interruption can leave
that app unavailable until the same transfer is repeated. Removing
the app also clears what the update has left. Complete
the retry before signing in. Reverse one app at a time with the old
package and swapped hashes. Restore the original packages before
returning to viewer 0. Disabled apps count too.

### Inspect, disable or remove

When Hub opens and a web app is installed, Base runs `lumo-web ready`. It makes
the check of all files that the first app after a start of the TV would wait for,
and reads ahead what a start uses. It ends when it is done and keeps no memory. See
[where the start of a web app goes](../docs/changes/web.md#where-the-start-of-a-web-app-goes).

Run `/system/bin/lumo-web status` on the TV to read the local inventory,
network permissions and presentation state. `verify` reads every installed
file against its receipt. After closing the web app, use `disable albums`,
`enable albums` or `remove albums` with the same program, or the
[pages in the menu](#install-an-app-from-a-usb-drive). Reopen Apps to refresh the list. Omit the app ID to act on the runtime. Remove its
installed web apps first for complete removal. Removing this runtime
never deletes other extras. The controller stays with the matching
support release and needs no daemon. The TV and native Hub pages work
without a runtime.

## Runtime boundary

The release embeds a list of executable paths, modes, sizes and hashes.
An incoming engine is a stream of bytes in that order. Apps include
a bounded JSON file list and data. The TV checks both, writes a private
draft, reads back every file and renames the complete directory. It
checks the selected files again at launch. A partial draft cannot launch.
The manager holds a nonblocking lock through the visit.

A trusted supervisor creates separate Bubblewrap environments for
the view, renderer and network process. Each has its own PID, mount,
IPC and hostname namespaces, a distinct unprivileged user, empty
capabilities, `no_new_privs`, a syscall filter and a small set of devices.
The renderer and view always lack external networking. Only an online
app's network process can use outgoing IP sockets. It sees a resolver
snapshot and the packaged public trust roots. It has no incoming web
service. This processor has no instructions for AES, so the network
process offers ChaCha20 first and leaves AES-256-GCM out, which most
servers would choose. A server that knows nothing else cannot be reached.
The viewer gives the selected read-only app its own local
origin. In a package with saved sign-in, a content security policy
restricts network requests to the configured HTTPS service and, for
Litefin, its secure WebSocket endpoint. A private channel to the
controller is available only to the top-level viewer. The controller
stores a session token and, for Jellyfin, user and client identifiers
in a mode 0600 file. Nothing mounts this file in a web process. New
windows and page permission requests are denied.

The kernel is older than the call with which today's C library asks for random
numbers. libgcrypt has no other way and ends its process, for example when a page
makes an EC or RSA key or signs something. So the programs of the view, renderer
and network process bring [their own functions](runtime/random.c), which read
`/dev/urandom` then and give either all of the numbers or an error.

This kernel cannot start WebKit's own nested child sandbox. The warning
remains visible in the development harness. The outer launcher requires
its own isolation checks before starting either WebKit helper. Failure
closes that visit. These controls have been tested for the specific apps
and kernel here. They are not a general assurance for arbitrary sites.
See [runtime](runtime) and the [test record](../docs/changes/web.md).

## Read-only MCP

The TV command is `/system/bin/lumo-web mcp`. It opens stdio for a local
owner session. The development command uses the same three tools against
a private release, with no TV access. Build the inspector with
`make build-web-inspector OUT="$HOME/.local/bin"`. Start the client with
the following command and arguments, substituting absolute paths.

```json
{
  "command": "/absolute/path/lumo-web-mcp",
  "args": ["mcp", "--review", "/absolute/path/to/private/release"]
}
```

Call `web_status` first and check the reported scope. For each app it also has the
publisher, the version, the website that it `opens` and whether it is experimental, if the package
says so. `web_capabilities`
describes the limits. `web_verify` checks the payload. Review mode never
reports live viewing or validates a running TV. The client can inspect
only this one scope. Disconnect by removing the entry from the client.
No listener, pairing token, write tool or background job is needed.

## Private scratch for host checks

The media lab examples use this Bash function from the repository
root. Each command and its consumers share one private directory on
disk. Files in that directory disappear when the command finishes.
Run only the checks affected by the change.

```bash
lumo_web_check() (
    set -eu
    umask 077
    scratch=$(mktemp -d /var/tmp/project-step.XXXXXXXX)
    trap 'rm -rf -- "$scratch"' EXIT
    trap 'exit 130' HUP INT TERM
    export TMPDIR="$scratch" TEMP="$scratch" TMP="$scratch"
    export CARGO_TARGET_DIR="$scratch/target" PYTHONPYCACHEPREFIX="$scratch/pycache"
    "$@"
)
```
