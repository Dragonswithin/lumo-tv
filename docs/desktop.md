# Lumo Desktop

A small computer desktop on the TV for a keyboard and a mouse: files, a text
editor, a few tools and later a web browser. It is an optional extra. The base
never needs it, and it runs on the TV alone. Nothing depends on a computer.

**In development.** The Hub has the card, and Base opens, pauses, resumes and
ends the desktop and gives it keyboard and mouse [in a guest](#checked-so-far).
The card stays hidden while no desktop is installed. A release can take the program
`lumo-desktop` [with a switch](#its-program-in-a-release). None on a TV has it yet.

## What a person gets

- The desktop is drawn at 720p and enlarged. **Sharper text** draws it at 1080p.
- **Home** and **Exit** on the remote only pause it and show the Hub. The card
  then says "Paused", and opening it shows the same windows again.
- The power button in the start menu is **Return to Hub**. It closes the windows
  and ends the desktop.
- Volume, Mute, Power, Input and Menu stay with the TV. While a menu is open,
  the desktop gets no keys.
- A keyboard and a mouse work over USB or Bluetooth. Without either, a page says
  so before the desktop opens, with **Not Now** selected and **Open Anyway**
  below. As soon as one is connected, the desktop opens by itself.
- The touchpad of Lumo Remote is a second mouse, with a left and a right button.
  Its keyboard types into the desktop.
- **Ctrl+Alt+Home** on the keyboard goes to the Hub, like **Home** on the remote.
  Not every keyboard has a key for that. Escape belongs to the desktop.
- With the remote alone, every way out works. Its arrows and OK are arrow keys
  and Enter in the desktop, to answer a question in a window.
- **Files** has no trash. Deleting asks first, with No selected, and is for good.
- **Browser** in the start menu says that it comes in a later version, until the
  tabs work from the installed image.
- Documents live in Home, one file of 512 MB on the TV. Downloads is the only
  folder that the desktop and its browser share.
- The Internet is off at first. When a page needs it, a question comes over the
  desktop, at most once in a visit, with **Not Now** selected. The page waits
  and opens by itself after a yes. The question says that websites are riskier
  on this TV than on a current computer, because its Linux is from 2013.
- In the TV's menu, **System → Apps → Desktop** has a switch for **Internet** and one
  for **Home Network**. Only that page can open the home network. Turning the
  Internet off turns both off.
- The same page [installs, updates and removes](#installing-updating-and-removing)
  Desktop. It is there as soon as Lumo brings `lumo-desktop` along.
- Desktop has the same PIN lock as the other apps in the Hub.

## Parts

| Part | User | Job |
| --- | --- | --- |
| [`lumo-desktop`](../desktop/src/main.rs) | root | Checks and mounts the files, starts, pauses and ends the session |
| Its monitor, the same program | root | Watches the session and cleans up if anything else dies |
| Session | 7349 | labwc, LXQt, the programs and [the helper](../desktop/src/bin/bridge-guest.rs) |
| Browser tab: page view, page, network | 26189, 26190, 26191 | One web engine for each live tab |
| Relay for the Internet and for the home network | 26200, 26201 | The only way out |
| Base | root | Card, picture, keys, sound and questions |

The image is a read-only squashfs with its own copy of the web engine. Web
Engine and Desktop come from the same library build, but neither needs the
other. The recipe is still in the emulator repository.

Base talks to `lumo-desktop` over one private socket, with the messages in
[`desktop.rs`](../line/src/desktop.rs) in `lumo-line`. It gets a read-only
picture file, the rectangles that changed and a few fixed numbers. It copies
those rows before it draws them and never maps the file, so a broken helper that
shortens the file can't crash Base. It never sees the desktop's own socket.
Typed keys are never logged, counted by key or shown to an assistant.

A report of a keyboard or a mouse carries both what the device sent and what it
means to the TV. While somebody sees the desktop and nothing covers it,
[`controls.rs`](../base/src/tv/hub/desktop/controls.rs) gives it what the device
sent, because the desktop has its own keyboard layout. When a menu opens or a
device goes away, all keys in the desktop are released. If the helper in the
image is too busy to read, reports are lost and the keys are released too. That
never ends the desktop, so no unsaved work is lost.

The [touchpad of a phone](phone-api.md#the-touchpad-in-lumo-desktop) comes to the
same place, one step per picture. When the phone lets go, stops sending or loses
the TV, Base releases only the buttons that the phone had pressed. A key held on
the keyboard stays down, so Ctrl and a tap on the phone work together.

[Typing on a phone](phone-api.md#typing-in-lumo-desktop) takes the same way.
[`typing.rs`](../base/src/tv/hub/desktop/typing.rs) in Base drops what it has
already had and spreads a long text over several pictures. The helper in the
image has [a second keyboard](../desktop/src/typing.rs) for it. In its keymap each
character is a key of its own, so the desktop's layout doesn't matter. A text
that the helper has no room for waits, and a click after it waits too.

In Base, [`tv/hub/desktop.rs`](../base/src/tv/hub/desktop.rs) only says what
should be: a desktop that somebody sees, a paused one or none. The worker in
[`desktop.rs`](../base/src/desktop.rs) compares this with what it last told the
program, so another input, Cast or standby pauses the desktop like Home does.

A program of the desktop can ask `lumo-desktop` for one thing only, the browser.
It sends one byte to the helper's socket, and no answer comes back. What it asks
for is decided outside:

- **No tabs in this version:** Base says so. This is the case today.
- **First request:** `lumo-desktop` makes a socket pair. The helper starts
  `browser-ui` with one end, and [the broker](../desktop/src/browser/broker.rs)
  serves the other one. The window doesn't start with the desktop, because it
  needs memory and time.
- **The window is open:** it comes to the front, also from the taskbar.

If the window ends or breaks the rules, its tabs end and the desktop goes on.

The card's name inside Lumo is `web.desktop`. An older Hub refuses its whole
list of cards if one has an unknown kind of name, and that Hub may be the
version that the TV goes back to. No web app can have this name.

## On the TV's storage

Everything is in `/data/lumo-extras/desktop`, which only root can enter.

| File | What |
| --- | --- |
| `installed` | The stamp: interface number, size and SHA-256 of the image |
| `<SHA-256>.squashfs` | The image, about 200 MB |
| `before` | After an update, the stamp of the image from before, which is still there |
| `home.ext4` | Home, 512 MB with a journal |
| `home.failed` | A note that `e2fsck` itself has failed, and in which start of the TV |
| `health` | How often this image was opened and crashed, for [an assistant](#for-assistants) |
| `mnt` | Empty. The mounts are visible only to the desktop's own processes |

- **Opening** compares owner, size and stamp. It doesn't read the whole image.
  Installing it does.
- **Home** takes its full size when it is made, and only if 256 MB of `/data`
  stay free after that. It is written to a draft and renamed last, so a power
  cut leaves no Home or a whole one. It also holds the browser's profile,
  sign-ins and Downloads. A part is reserved for the desktop's user, so a web
  page can fill neither `/data` nor the space for documents.
- **A damaged Home is refused, never replaced.** See [below](#a-damaged-home).
- **Loop devices 1 and 2** hold the image and Home. Device 0 belongs to the Cast
  receiver. On December 30, 2026 devices 1 to 7 of the reference TV were free.
  Each opening looks again, and if a device is busy, the desktop doesn't open.
- **A factory reset** deletes Home, the draft of one, the note and `health`. Desktop
  itself stays installed, and the next opening makes an empty Home.
- All other disks are unmounted in the desktop's view. Otherwise a USB drive or
  the Cast receiver's image would stay in use while the desktop is open.

## Installing, updating and removing

All of this is in the TV's menu under **System → Apps → Desktop**. It works only while
no desktop is open. The work belongs to the TV and not to the page, so everybody
can leave the menu. A message says how it ended.

**The file.** The owner makes `lumo-desktop.bin` on their computer and copies it
to the top folder of a USB drive with FAT32 or exFAT:

    desktop/package.sh desktop.squashfs /path/of/the/drive

The first 256 bytes have a name of 16 bytes, an Ed25519 signature and the stamp.
The image follows. The signature covers the name and the stamp, and the stamp has
the size and the SHA-256 of the image. The key is the one that signs releases
for this TV, and its public half is at the end of `lumo-first`. A release is
never taken as a desktop or the other way round. [Web apps](../web/README.md#install-an-app-from-a-usb-drive)
come in a file of the same form, and both use [`usb.rs`](../start/src/usb.rs).

**Install and update** are the same row, **Install From USB** or **Update From
USB**. [`install`](../desktop/src/install.rs) does this:

1. It mounts the drive read-only, only for itself, and checks the signature and
   the interface number before it writes anything.
2. It needs room for the image and 256 MB more, and for Home if there is none.
3. It copies the image into a draft and hashes it on the way. The menu shows the
   percent.
4. If the hash is right, the image gets its name and then its stamp, each with
   one rename. Until then the present desktop stays as it is, also after a power
   cut or without the drive. A power cut leaves at most a draft, which the next
   installation deletes.

The image from before stays until the new one has shown a picture. If the new
one doesn't start, `lumo-desktop` brings the old one back, and the TV says so.
Without a visit in between, the way back is always the last image that worked.
For a short time an update so needs about 200 MB more. The person's files are
the same for both images. Installing the same image again compares every byte
and replaces it only if one is wrong.

**Remove Desktop** asks first, with **Cancel** selected. **Remove and Keep
Files** leaves Home with its 512 MB for a later installation. **Remove and
Delete Files** and **Delete Files of Desktop** are for good. If the TV has a
PIN, both ask for it, like a factory reset.

Phones and assistants have no order for any of this.

### Its program in a release

`lumo-desktop` is an addition to a release, like Lumo Player. The image isn't in
one. `DESKTOP_ACTION` is `add`, `update` or `remove`, together with
`build-base-update` or any `PART` of
[`build-part-update`](alone.md#changing-one-part):

    make build-base-update DESKTOP_ACTION=add HUB_BASE=ARCHIVE OUT=NEW_FOLDER
    make build-part-update PART=desktop DESKTOP_ACTION=update HUB_BASE=ARCHIVE OUT=NEW_FOLDER

Without it, an installed `lumo-desktop` stays as it is. Base and `lumo-desktop`
have to speak the same messages. `PROTOCOL` in
[`desktop.rs`](../line/src/desktop.rs) has their number, and
[`release.py`](../start/release.py) refuses a release whose two programs have
different ones. A Base from before this number needs an update together with
`lumo-desktop`. `make check-desktop-release` checks all of it offline.

Before `remove`, use **Remove Desktop** on the TV. Without the program the menu
can't delete the image or the files, and they stay on the TV's storage. A factory
reset still deletes the files, because Base does that itself.

## For assistants

`lumo-desktop mcp` answers an AI assistant over standard input and output, like
[`lumo-web mcp`](../web/README.md#read-only-mcp). It opens no port, changes nothing
and ends with its client. [`mcp`](../desktop/src/mcp.rs) has three tools:

| Tool | Answer |
| --- | --- |
| `desktop_status` | Installed or not and what is wrong with it, the version, free space, and whether the desktop is closed, open or paused, or a job from the menu is running |
| `desktop_verify` | Whether every byte of the image is right. It reads the whole image, about 200 MB |
| `desktop_health` | How long the last five starts took, crashes and failed starts with this image, memory now, and whether a repair of the files has failed |

No answer has window titles, file names, addresses or typed text. The version is
the beginning of the image's SHA-256. The tools take no lock, so nobody has to
wait for an assistant to open the desktop.

- **On the TV** the command is `/system/bin/lumo-desktop mcp`, as root over SSH.
  [`tv-mcp.sh`](../desktop/tv-mcp.sh) on the owner's computer finds the TV and starts it,
  so an assistant's settings need only this one command.
- **On a computer** `lumo-desktop mcp --review /absolute/folder` checks an image
  before it goes to a TV. The folder has a `lumo-desktop.bin` or is a copy of an
  installed desktop. It belongs to the person who asks, like the one above it, and
  nobody else can write there. Only the TV has the key, so this can't check the
  signature. What needs a running TV is `null`.

The numbers about starts are in the small file `health` beside the image, without
dates or names and never more than 256 bytes. `lumo-desktop` writes it once at the
end of a visit. Base waits for that, so it stays one small write that doesn't wait
for the card. If it fails, nothing else does. An update starts at zero. A visit isn't
counted if the TV refused it or `lumo-desktop` itself crashed. If Base crashed, it
counts like any other visit that had a picture.

Tools that change something come later, with a plan and a confirmation.

## One visit

| Step | What happens | What the person sees |
| --- | --- | --- |
| Open | Stamp, Home, free memory, mounts, session | "Opening Desktop" |
| First picture | The window manager's black one is held back for up to 10 s, until the wallpaper is there | Desktop |
| No picture after 45 s | It ends | "Desktop didn't start" |
| Pause | Base hides it at once. Keys are released and all its processes are frozen | Hub |
| Resume | Everything goes on, Base draws the last picture | The same windows |
| Memory is short while paused | It [moves onto the storage](#leaving-the-memory) and stays paused | "Paused" on the card, as before |
| Resume from there | It goes on at once and reads what it needs first | The same windows. If it doesn't answer within 2 s, "Opening Desktop" until it does |
| Memory is short and the move fails | Base asks to close the windows. If one has unsaved work, all stays as it is | "Unsaved changes" on the card |
| The TV turns off or restarts | The windows close first. If one has unsaved work, the TV asks | See [turning the TV off](#turning-the-tv-off) |
| A page needs the Internet and nobody has allowed it | The question covers the desktop, which goes on below it without the keyboard and the mouse. For the first second no key answers it, because somebody may be typing | **Not Now** or **Allow Internet**, then the desktop again |
| End | Windows close, the session ends, Home is written out | Save dialogs, then the Hub |
| A tab crashes | Only that tab ends | **Reload** |
| The first visit after an update shows no picture | The image from before comes back | "The new Desktop didn't start" |
| Window manager, helper, monitor or `lumo-desktop` crashes | The session ends, Home stays | "Desktop closed unexpectedly" |
| Base crashes | The desktop ends with it | The Hub, with the same message |

## Leaving the memory

A paused desktop keeps its windows, but it doesn't have to keep the memory. When less than 250 MiB
are available, [`away`](../desktop/src/session/away.rs) turns on swap files in the folder of the
desktop and lowers the memory limit of its frozen groups. The kernel writes their pages there and
drops what came from the image. Nothing is lost, and nobody has to save first.

- **Only the desktop goes there.** After the move, only full files stay on, so there is no place for
  a page of Base, Player, Phone Control or Cast. During it, `vm.swappiness` is 0 for all others.
- **It holds as long as the TV has power**, also in Quick Start. It can't survive a restart or a
  power cut, so the [question about unsaved work](#turning-the-tv-off) stays.
- **The files go** when the desktop closes. What a crash or a power cut has left is deleted at the
  next start of the TV by `lumo-desktop tidy`, or when somebody opens the desktop before that.
- **It needs space:** up to 448 MB of files, and 64 MB have to stay free. The log says why a move
  failed. `desktop_health` has the size on the storage as `desktop_on_storage_bytes`.

## Turning the TV off

In Quick Start the TV keeps its power, so the desktop is only paused. In Eco Mode,
and before a restart from the menu or a phone, its windows close first. They have
two seconds. If one stays open, it has unsaved work, and the question
**Unsaved Changes** comes up over whatever is on the screen. **Open Desktop** is
selected and leads back to it, with the PIN if the Hub or the card has one.
**Close Without Saving** closes the desktop and does what was asked for. Any other
way out of the question, such as Back, keeps the TV on.

If nobody answers for 30 seconds, it depends on who wanted the TV off:

| Who | Without an answer |
| --- | --- |
| Power on the remote, a phone or Home Assistant | The desktop closes, its unsaved work is lost and the TV turns off |
| The sleep timer, ten minutes without a key, a cast that is over, a player that turns off | The TV looks switched off, without picture and sound, but keeps its power. The desktop waits, and its card says "Unsaved changes" |
| A restart | It doesn't happen, and the TV says why |

If the screen is off already, a timer doesn't light it up for the question. A
desktop that doesn't answer within ten seconds is taken for one with unsaved
work. One that has [left the memory](#leaving-the-memory) gets 25 seconds, because
it comes back first. After **Close Without Saving** it has ten seconds more, and then the TV
turns off anyway. A factory reset doesn't ask, because its page says that
everything goes.

An update over SSH closes the desktop in the same way before its restart, also in standby. If a
window has unsaved work, the update is refused and removed again, the TV says that it didn't
restart, and the desktop comes back. There is no question, because `lumo-start` only asks for up
to 30 seconds. [`leave.rs`](../base/src/tv/hub/desktop/leave.rs)
has these rules.

## A damaged Home

If the kernel has noted an error in Home, or can't mount it, the desktop doesn't
open. Base then does this with `e2fsck` from the image:

1. **Check.** `lumo-desktop check` runs at once and changes nothing. Home is
   connected as a read-only disk, so the kernel refuses every change.
2. **Ask.** The page says that damaged documents, downloads and browser data can
   be lost. **Not Now** is selected.
3. **Repair.** `lumo-desktop repair` lets `e2fsck` correct everything it can and
   then checks once more. Only if nothing is left does the desktop open. Leaving
   the page or a crash of Base doesn't stop a repair.

Files that have lost their place come back in the folder **Recovered** in Home,
with a number instead of their name. Files of the browser stay hidden.

Neither step runs while Home is mounted. The folder's lock keeps a second
`lumo-desktop` out, and a loop device that already has Home is refused.
`e2fsck` is root without any capability or network and sees only the image. Its
messages can have names of files, so nothing reads or keeps them.

If a repair can't help, the page says so and has **Delete Files** as its second
row. That leads to a question of its own with **No** selected. Afterwards the
desktop opens with an empty Home.

`e2fsck` can also fail itself, for example without enough memory. That says
nothing about the files. So the page only asks to restart the TV, and deleting
is offered only if `e2fsck` fails again after another start. If it didn't run at
all, that never counts.

## Limits

- **Memory.** The session gets 204 MB and two tabs get 128 MB each. The visible tab may
  grow to 256 MB. The desktop opens only if 250 MB stay free for Lumo, and warns
  Base below that.
- **Processes and files.** 240 tasks for the desktop's user and 400 open files
  for each program. Without them a runaway program could use up what Lumo's own
  programs need. Crashed programs leave no memory dump.
- **System calls.** A filter keeps the desktop's programs from making new
  namespaces and other rare calls. They have no device of the TV and no network.

## Security

- **A hostile web page** controls at most its tab. It gets no direct network, no
  graphics chip, no desktop files and no input. If it also breaks the tab's
  network process, it reaches Downloads and the sign-ins of all tabs, which share
  one folder.
- **A broken desktop program** reaches everything in Home and Downloads. It can
  probably watch and type into other desktop windows. It can't reach settings,
  Wi-Fi keys, Player sign-ins or paired phones.
- **The biggest risk is the old kernel.** A hole that a page can reach breaks
  every wall and gives root. The walls make that harder, not impossible.

**The way to the network.** `lumo-net` has one set of [rules](../net/src/going.rs)
for each user, which stay active when Lumo's firewall switch is off. The desktop
and its tabs may send nothing. For each tab
[`network`](../desktop/src/network/mod.rs) starts one relay, which checks every
address itself, and only while three things are true: the person allows it, the
TV has a network, and `lumo-net` answers that its rules are in force. Each
question for a name has a process of its own. Any change of the TV's network or
of the permission ends all relays with their connections. New ones start with the
new state. No answer within five seconds is a no. After a no the next question
comes after 15 s.

**The permission** is two of Base's [settings](../base/src/settings/desktop.rs).
Only the menu and [the question](../base/src/tv/hub/desktop/internet.rs) on the
TV change them. Phones and assistants can read them, and Base refuses to set
them for anybody. A key of the remote still counts as a person at the TV, also
from a phone. Base tells `lumo-desktop` the choice right after its start and
after each change, also while the desktop is paused. Until then, and for a
choice that it doesn't know, nothing is allowed. If `lumo-desktop` can't take a
permission back, the desktop ends. In the other direction it says only that some
page wanted the Internet, never which one or where to. That page's connection
waits in the tab until the answer, for five minutes at most, and the new relay
takes it. Base doesn't report a no, so `lumo-desktop` takes the return of the
keyboard and the mouse for it.

A tab has a network of its own in which only the loopback is up. Before any
program of a page runs, its first process listens on one port there and gives
that socket to `lumo-desktop`, which hands it to the relay. Nothing else is in
that network. Only the tab's network process can make an IP socket, and all that
it reaches is this port. The relay takes one kind of request there and drops
everything else. A page that opens `127.0.0.1` or `localhost` gets a refusal.
Only a tab that began with the start page has this port.

The browser's window can't type an address yet, so this has run only with a test
program in its place.

## What comes next

The owner tried the first installed version on December 30, 2026: a little slow, but the basics
work, and a page can be opened when the computer is down. That is enough for now. The rest of
this list waits until the owner needs it.

The one thing that the owner wanted before that is a paused desktop that
[leaves the memory](#leaving-the-memory) without any loss. It is ready for the next package, and its
speed on the storage of the TV is still to be measured.

1. An image with the helper for typing on a phone. It has interface number 2, and
   an image with number 1 doesn't open any more.
2. Installing from a download. Desktop must stay out of Base's table of programs,
   because Base deletes the folder of a missing one.
3. A question when Lumo Player or a web app needs the memory of a paused desktop.
4. The address field and the buttons of the browser's window.
5. The browser on the open web.
6. Sound through Base, settings, and tools with which [an assistant](#for-assistants)
   can change something. They can't install, remove or allow the Internet.
7. The image recipe in this repository, one package and then the TV.

## Checked so far

Everything here ran on a computer or in an emulated guest with the TV's kernel
version. Nothing has run on a TV.

`desktop/build.sh test` covers the crate that came from the study in the
emulator repository (`bridge/src` at `e0c4d06`) and the new parts. A power cut
is simulated at each step of making Home, and a full disk, a wrong or cut
image, a Home with errors, a second desktop and a busy loop device are refused
without changing a file.

**Without Base** in one private guest without network, sound or window, a small
program (`desktop/examples/visit.rs`) stands in for it. This is the image packed
with gzip, with the helper of this repository.

| In the guest, December 30, 2026 | Result |
| --- | --- |
| Open to the first picture with the wallpaper, from an empty file cache | 5.9 and 6.1 s. The goal is 8 s, the limit 45 s |
| Pause and resume, four times | At most 7 ms and 1 ms, then no change for 3 s although the mouse was moved |
| **Browser** chosen in the start menu with mouse and keys | The request arrives within 15 ms |
| End | About 0.5 s |
| Afterwards | No process, mount, loop device or control group left |
| Window manager, helper, monitor, `lumo-desktop` or the stand-in for Base killed | Nothing left. Opening again right after `lumo-desktop` was killed works |
| In use with no window open | 8 programs with 20 tasks, at most 39 open files in one. The limits of 240 and 400 were in force |

Where the 6 s go: 0.1 s for stamp, Home, mounts and the session, 2.5 to 3 s for
the scripts before the window manager starts, 1 to 1.5 s until it is ready, and
1.2 s until the wallpaper is there.

An earlier image, packed with xz, needed 24 to 25 s.

**From the card in the Hub**, with the real Base, a virtual phone as the remote
and an image still packed with xz (`b408a91f...`, with `e2fsck`):

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| Open to the first picture with the wallpaper | 14 to 20 s, with other work on the same computer |
| Back, Home, Exit and another input | The Hub or the input is there. The card says "Paused". The desktop's 8 programs used no processor time in 3 s, the two that watch them 10 to 20 ms |
| Opening it again, 7 times | The same picture within 0.4 s |
| `lumo-desktop` killed | "Desktop closed unexpectedly." Nothing left, and it opens again |
| Lumo Hub switched off while the desktop is paused | It ends, with nothing left after 1.2 s |

The first of these guests showed a black screen with a pointer for some seconds
before the wallpaper. That is why the program now waits for it.

**Leaving the memory**, on December 30, 2026, with the image `774d467ac60d`, an open page and an
unsaved text, while another program took the memory. The guest doesn't have the storage of
the TV, so the times still have to be measured there:

| In the closed guest | Result |
| --- | --- |
| The desktop in the memory | 286 MB before, 15 MB after. 79 MB were written, the rest was files of the image |
| The way out | 5 to 8 s the first time, with new files. 1 to 2 s for 47 MB with the same files again |
| The way back | The windows after 0.7 s, typed letters after 2.4 s, everything in the memory after 3.6 s. The text and the page were still there, and the page loaded again |
| Opened in the middle of a move | Typed letters after 2.5 s, no file left on |
| Any other program on the storage | None in 2,119 looks during 230 s with four moves |
| Power in Eco Mode while it is away | The question about the unsaved text after 4.4 s |
| `lumo-desktop` killed while it is away | No program, no swap and no file left after 1.4 s |
| No space for the files | The card says "Unsaved changes", and the text is still open |

"Opening Desktop" after 2 s has only unit tests, because the guest was never that slow.

**An update while it is away**, in another closed guest with the finished package `c7db3b347bfb` and the
same image. Another program held 740 MiB the whole time, and `lumo-start deploy` brought a release that
differs only in a license:

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| With an unsaved text | Refused after 8.3 s, with the message on the screen. The new release was gone again, and the text was there with the editor's own question |
| Without unsaved work | Accepted after 5.1 s. The TV ran the next release 17 s after the order, with no program or mount of the desktop left |

Both times include sending and writing the release. The storage of the guest is not that of the TV.

**A damaged Home** in the same kind of guest, with the image packed with gzip:
the test cleared the entry of the folder `Home` in the closed file and set the
kernel's note about an error.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| Open the card | The question after 0.8 s with **Not Now** selected. The first 24 MB of the file, which have the tables, were unchanged |
| Back, open again, Repair, OK | Repaired and checked after 1.0 s, then the desktop opened |
| Afterwards | All five entries of the lost folder were in **Recovered** |
| All superblocks cleared | "The files of Desktop can't be repaired" after 0.5 s, nothing changed |

**The browser's window** in the same kind of guest, with a build in which tabs
are switched on but no page is installed: the window started 68 ms after the
choice in the start menu, came back from the taskbar, and opened again after it
was killed. The tab said that it had stopped, which is right without a page.
After the end nothing was left.

**The relays** in the same kind of guest, with the real `lumo-net`.
`desktop/examples/relays.rs` stands in for the tabs, without a web engine. The
name server, the websites and the device at home were programs on the computer.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| No permission | Refused within 9 ms. No packet, no question for a name, no process |
| Internet allowed | The first page after 0.3 to 0.4 s, others in 8 to 19 ms. A relay has 284 to 296 KiB of its own |
| A device at home, the TV itself, a name for both a website and a device | Refused. No packet to the device |
| Home allowed, then taken away during a transfer | Nothing more to the device after the answer |
| The network of a website becomes a part of the home, 16 times with two open connections | All ended within 25 ms. Until then the kernel still sent what was on its way, usually one or two packets and once six with 3.5 kB. The last one left after 13 ms. Other pages came again after 0.3 s |
| The same with IPv6, while a tab connects | Ended after 13 ms, then no further attempt |
| `lumo-net` says no | Offline, without a relay. Pages came 13 s after it could say yes again |
| `lumo-net` killed | Pages came as soon as it was back |
| The program with the relays killed | No relay left, nothing sent any more |

A finished connection over IPv6 can't be tested there, because the guest's
virtual network chip leaves out a checksum.

**Real tabs with relays** in the same kind of guest. `desktop/examples/sites.rs`
stands in for the browser's window. The websites were again a program on the
computer, with certificates of an authority that only this guest knew.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| The tab's network | Only the loopback up, no route, one listener that root made. Only `lumo-desktop` and the relay have it open |
| An IP socket, for IPv4 and IPv6 | The page view and the page get none, the network process gets one for IPv4 |
| 20 kinds of other bytes and forbidden goals for the relay | All dropped or refused, no packet |
| A page tries 24 addresses of the tab, the TV and the home, each in four ways | None came. The same four ways reach another website |
| The same addresses typed or as a redirect | Refused, and the page before stays |
| No permission | Refused with a message, no packet, no question for a name |
| Internet allowed | `https://a.test` with its title and picture after 1.2 s |
| Back, forward, reload, a click for a new window, a redirect to another site, a site that takes 9 s | As expected. A new window opens in the same tab, and never without a click |
| A certificate that is too old, for another name or from nobody known | Refused as a bad certificate |
| A certificate that isn't valid yet, also with the TV's clock eight years behind | Refused with the clock as the reason. With the clock right the same site opened |
| Home allowed, then taken away | A device at home opened, then no further packet to it |
| Downloads of 5 kB and 20 MB | In Downloads, readable for the desktop. A second file with the same name got a number |
| Two tabs, one closes | Two networks and two relays, then one of each. The other tab goes on. Nothing left at the end |

**The question about the Internet** in the same kind of guest: it came after an
address was typed in the browser, with **Not Now** selected. Until then nothing
went out, and Not Now refused the page. Its two switches in the menu have only
their tests on a computer so far.

**Keyboard and mouse** in the same kind of guest, with a virtual USB receiver at
the TV's own USB driver. For Bluetooth, a small program took the place of
`lumo-bluetooth` and sent its reports to Base. No radio was used.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| Open the card without a keyboard | The page about it, with **Not Now** selected. Back leads to the card |
| Plug in the receiver while the page is open | The desktop opens, with its first picture after 4 to 8 s |
| Start menu, terminal and typing, over USB and over Bluetooth | Commands arrived as they were typed, over USB also with capital letters. OK on the remote is Enter |
| Menu over the desktop, volume key on the keyboard | What was typed into the menu didn't reach the desktop. The volume key changed the TV's volume |
| Receiver pulled out, or the Bluetooth program killed, with a key held down | Nothing goes on typing, and both work again afterwards |
| Ctrl+Alt+Home, then Enter on the card | The Hub, with the desktop frozen, and then the same picture within 0.3 s |
| **Browser** in the start menu, in an image without tabs | "The browser comes in a later version of Desktop." |
| **Return to Hub** | The Hub, with nothing left after 1.7 s |
| Afterwards | The typed test word is neither in the kernel's log nor in the report of the screen |

**The touchpad and the keyboard of a phone** in the same kind of guest, with the
paired virtual phone over its network. The helper of the image was the present one.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| In the Hub | The touchpad works, typing is refused |
| Move and tap on **Start**, then arrows and Enter from the phone | The start menu and the terminal open |
| Letters, é, ß, Cyrillic, Chinese, an emoji, signs | The terminal wrote exactly these into a file. The image has no font for the Chinese sign and the emoji, so it shows boxes |
| The same batch twice | Typed once |
| 690 characters in one batch | All there after 0.3 to 1.9 s |
| Ctrl+C, and Ctrl+Alt with F2, Backspace or Home | Ends a program, and is refused |
| Right click, then Escape | The menu of the desktop opens and closes |
| The Start key | Nothing opened. The image had no shortcut for it yet, the finished package below has one |
| Menu of the TV over the desktop | The touchpad works the menu, typing is refused |
| Afterwards | The typed test word is neither in the kernel's log nor in the report of the screen |

One of these guests found a fault. After the Bluetooth program was lost,
Base let go of a held key only when its clean-up was over, which can take
seconds. Now it does so at once.

A paused program that waits for something is frozen only when it wakes up. None
of its own code runs then, but it can use up to 10 ms once.

**Installing and repairing** in the same kind of guest, with virtual USB drives
and an owner's key that was made for the run.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| **Install From USB** without a drive, and with a file that somebody else has signed | Refused with a message, nothing written |
| Drive pulled out after 20 percent | "The USB drive can't be read", nothing left |
| Install the image of 165 MB | 11.6 s, then the card is there and the desktop opens |
| Install the same image again | "Already installed" after 1.8 s |
| An update with an image that can't start | "The one before is back" after 0.9 s, and the desktop from before opens |
| No superblock in Home, not even a copy | The page asks to restart the TV first, and offers nothing else |
| The same after another start of the TV, simulated by its note | **Delete Files** with a question of its own, then the desktop opens with new files |

The second of two guests found a fault. The menu didn't know about files that
the first visit had made, so it offered to remove the desktop without a word
about them. Now Base looks again after each visit.

A guest with a website found another one. After the question about the Internet,
the Desktop card stood behind Settings, where Left and Right don't lead. The page
about a missing keyboard did the same. Base now keeps the order of the cards
while the desktop covers them. After **Not Now** and the end of the desktop, a
later guest reached the card again.

**Removing the desktop, and turning the TV off with unsaved work** in the same
kind of guest. The text editor had a text that nobody had saved.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| **Remove and Keep Files**, then **Delete Files of Desktop** | First only Home is left, then nothing. The card is gone, and the desktop can be installed again |
| Power with nothing unsaved | The TV turns off without a question |
| Power with the unsaved text | The question after 2.5 s, with **Open Desktop** selected. It leads to the editor, which asks about its text itself |
| Power while HDMI-5 is on | The same question. Back keeps the TV on, with the desktop frozen |
| Nobody presses a key for ten minutes | The question. Without an answer the screen goes dark, the TV keeps its power and the desktop is frozen |
| Power afterwards, then the card | The editor with its text |
| **Close Without Saving** | The TV is off after 2.5 s |

**The finished package** `da87d665e288` with the image `774d467ac60d`, as they
are meant for the TV. The guest ran the package's own programs and took the image
from a virtual USB drive with FAT32. Only the keys for the signature and the
login were made up. It started with the new version, so it doesn't show the
update itself.

| In the closed guest, December 30, 2026 | Result |
| --- | --- |
| **Install From USB**, then the card | Installed after 12.5 s, the first picture after 3.6 s |
| The Start key of a USB keyboard and of the phone | The start menu opens |
| 4,344 characters pasted on the phone, more than can wait | Phone Control answered `BUSY` eight times, the virtual phone sent these batches again, and everything was there once and in order after 9.9 s |
| An address typed in the browser, then **Allow Internet** | The page comes by itself after 1.4 s, over `http://` |
| Power with an unsaved text, then **Open Desktop** | The question, then the editor with its own |
| `desktop_health` and `desktop_verify` after two visits | Two visits, no crash, no failed start, and the image is whole |
| **Remove and Delete Files** | Nothing is left, and the card is gone |

**A known limit:** the image has no font for Chinese, Japanese and Korean or for
emoji. Programs keep these characters and show boxes.

Not tested: a real keyboard, mouse, phone or Bluetooth radio, a USB drive with
exFAT, sound, a real power cut, the PIN lock outside the unit
tests, and how fast any of this is on the TV. The
guest's storage isn't the TV's, so its times say little about it.
