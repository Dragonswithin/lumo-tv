# Lumo's manager

The TV has one program that answers phones and decides what the Home key opens.
VIZIO's is called [`manage`](../../docs/apps/manage.md). This folder holds the
program that takes its place. It includes Lumo Home, answers phones and keeps
the list of paired phones.

It has run in the disconnected guest and in a lab on a PC. It is not on a TV,
and no installer uses it yet.

## The parts

| Program | What it does | If it fails |
| --- | --- | --- |
| `lumo-manager` | Everything that Lumo decides, in one thread. Written in Rust. | The TV starts its service again, and the [starter](../starter/README.md) gives it the stock manager until the TV restarts. |
| `lumo-bridge` | Calls the TV's settings service. Only the TV's own library knows the way there. 5.4 KB, written in C. | `lumo-manager` ends, with the same result. |
| `lumo-window` | Shows the pictures of Lumo Home, and takes the TV's connection for picture and sound like an app. Only the TV's own libraries can do either. 3.5 KB, written in C. | Lumo Home closes, and the next Home key starts the program again. After three failures in a row the Home key does nothing for a minute. |
| `lumo-color` | Asks the TV how the colors of its picture arrive and which picture mode is on, for [the picture of a PC](#the-picture-of-a-pc). Only another library of the TV knows. It starts with the first question and ends after a minute without one. 2.7 KB, written in C. | One setting stays free that should be locked. Nobody waits longer than three seconds for an answer, and nobody asks again for a minute. |

The three small programs use libraries of the TV, which stay on the TV. The build
needs no file of VIZIO, only [empty stand-ins](parts/stand_in.S) with the same
names. They decide nothing and write nothing to a log.

**A start has to prove itself.** The starter goes back to the stock manager unless
Lumo's reports within a minute that the TV accepts it. A TV that is on asks for a
sign of life, and the proof is that it has taken the answer. After a power cut most TVs stay dark
until somebody turns them on, and ask for nothing. So Lumo asks as well. The start
counts once the TV says that it is asleep, or no longer says whether it is on,
because it is turning itself off. A failed question never counts.

**Phones can only look at first.** After a restart the TV takes its manager before its
interface program runs, and it may drop changes that come too early. That program sets a
flag for the TV's other programs as soon as it can take them, and Lumo reads it. Until
then the manager answers questions and refuses changes as `BUSY`, for 40 seconds at
most. A phone's key could wait instead, but it would then arrive after the phone has
given up. An app that the TV itself wants open does wait, because the TV asks for it only
once. That is so if the app's button has turned the TV on, or if SmartCast was its last
input.

## Who may ask what

| Who | What |
| --- | --- |
| Anyone in the home network | Whether the TV is on, its name, model and serial number. Starting to pair |
| A paired phone | [Everything a phone can do](../../docs/phone-api.md), Lumo Home, the list of paired phones |
| The client of an [optional part](../assistant/README.md) | What the part allows, never more than a phone. Nothing while the part is off |
| The TV's own programs | What the TV announces in the home network, after they have signed in |

**Phones from before Lumo stay paired.** Lumo reads the stock manager's list at
each start and never changes that file. Its own list is a file of its own.

**A new phone needs the PIN on the TV's screen.** The TV draws the window for
it, as before.

- The window is open for two minutes and belongs to one phone at a time.
- After three wrong PINs it closes, and nobody can pair for 90 seconds. Each
  time this happens again, the pause doubles, up to an hour. Closing the window
  and starting again does not reset the count.
- A phone that pairs again keeps its old key until the new PIN is confirmed. With
  the stock manager the old key ends with the request.
- At most 30 phones can be paired, as before.

**The PIN is in no file and no message of Lumo.** The TV's interface program gets
it, because it shows it. That program can write it to its own log.

## The Home key

A phone's Home key opens Lumo Home, and so does the one on the TV's own remote.
Home closes when another input or app comes up, when the TV goes to sleep, and
when a menu or a PIN of the TV appears, because the TV draws those below it. A Home
key after that covers them until Home closes. Home opens only on a TV that is on.

**With SmartCast as the input, Lumo Home is what the TV shows.** The TV has no picture of
its own then until an app is open. The stock manager always opens SmartCast Home there.
Lumo Home opens in its place and stays after Exit. It comes back once a menu or a PIN of
the TV has gone, and three seconds after an app has ended.

**The arrows of the TV's own remote do not reach Lumo Home.** The TV keeps them.
On that remote a second press of the Home key closes the page again. With SmartCast
as the input it comes back after 20 seconds, which leaves time for the TV's own list
of inputs. Moving around needs a phone.

**The TV asks its manager for apps,** for example after a press of an app button on its
own remote. Lumo opens an app that it knows. In place of SmartCast Home, and of an app
that it cannot open, it shows Lumo Home. For such an app it also makes SmartCast the
input, as the stock manager does. For SmartCast Home the TV usually does that itself.

**Lumo Home then takes the TV's connection for picture and sound, as every app does.** The
TV has only one for all its inputs and apps. When somebody chooses an input, the TV hides
picture and sound, and shows them again once the connection reports the signal from there.
An input that still has the connection from before gets no such report and would stay
black. The TV's browser makes the same call to a library of the TV when it opens a page.
Above an input Lumo Home leaves the connection alone. If the call fails, Lumo Home works
all the same.

The TV hands over a few more keys. They go back to it, and it then does what it does
without a manager. A Home key never goes back. The TV would only hide its input and ask
Lumo for SmartCast Home.

## The picture of a PC

On HDMI 1 to 4 a PC's picture can break: it moves aside, with green bars where it was.
That takes three things at once:

- The signal has a color of its own for each pixel (RGB or 4:4:4), as from many PCs.
- The picture mode is Computer, or one that the owner has made from it.
- **Game Low Latency** is off.

The TV leads such a picture past its image processing, but without that setting it still
waits for the processing. So Lumo keeps the setting on for as long as the other two are true:

- **A phone sees it as locked.** A request to turn it off all the same is refused.
- **A new picture mode can have it off.** The TV keeps a value for each mode. Lumo looks
  a second after the TV has changed the mode, and turns the setting on if the picture needs it.
- **The TV's own menu can turn it off.** The TV does not say so, but it names the key.
  Lumo looks a second after Left, Right or OK, from the TV's remote or a phone.

It looks once more three seconds later, and never without one of these reasons.

**HDMI-5 is never limited.** Its picture takes another way through the TV and is right in both
cases. Nothing is locked, hidden or changed there. On HDMI 1 to 4 the setting is free
with every other signal and picture mode.

## What it keeps

Everything is in `/data/lumo`, which only root can read.

| File | Content |
| --- | --- |
| `phones.json` | The names of phones that have paired with Lumo, a fingerprint of each key, and the phones that were removed. A key itself is never saved. |
| `extras/NAME` | An optional part. It can be added and deleted while the TV runs. |
| `extras/NAME.off` | The owner has turned this part off. The file holds the ID of the part's client, which gets no answer as long as the file exists. An update of the part does not change that, even if it stops halfway. |

A file changes completely or not at all, also if the power goes off. If
`phones.json` is damaged, no phone is paired any more and everyone has to pair
again. A factory reset deletes the folder.

`/tmp/cred.dat` holds a new word for each start, with which the TV's own programs
sign in. Root can read it, and so can the program that announces the TV and the Cast
receiver, which share a group. The stock manager ends the word with a line break.
With that the announcing program can never sign in, and the stock manager answers
it all the same. Lumo leaves the line break out.

## In the running guest

One virtual card went through six starts of the stock system. Phones came from
addresses of their own through the TV's own web server, and a program on the PC
read the PIN from the picture.

| Start | What happened |
| --- | --- |
| Before the change | The stock manager ran. A phone paired with it and found the TV on the network. |
| 1 | Lumo's manager ran in its place. The phone was still paired and found the TV on the network as before. It opened Lumo Home, went to HDMI-3 and back, looked at Signal info and turned an optional part off. A second phone paired after a wrong PIN, and a third one gave up. The Home key of the TV's own remote and one of its app buttons opened Lumo Home. The TV fell asleep and woke up again. |
| 2 | The power had been off, so the TV stayed dark. A phone turned it on. Both phones and the choice for the optional part were still there. The part was turned on again, used by its client and removed. |
| 3 | A phone turned the TV on while the TV was still starting. Three wrong PINs closed the window. Then the program that shows Lumo Home was ended. Its window went, and the next Home key brought it back. After that the connection to the TV was ended. The stock manager answered three seconds later, in an earlier run twelve, with the phones that it knew. |
| 4 | The line and the files had been removed, and every file on the system partition was the original one. The stock manager ran, and the first phone was still paired. |
| 5 | Lumo's manager again, now in Eco Mode. The TV took its own power away 18 seconds after Lumo was ready. This start counted five seconds before that. |

**Two more starts had SmartCast as the input,** which a phone had chosen. Lumo Home was
there after the start and after a night. It stayed after Exit, and came back after the TV's
own menu and after a PIN.

**In one more start a device played on HDMI-1,** a part of the emulator that sends a test
picture. The picture was free again after Lumo Home, after an app button of the TV's own
remote and after SmartCast. The TV had put no color in its place, and neither a menu nor
Lumo Home was above it.

**Five more starts had [a PC](#the-picture-of-a-pc) on HDMI-2,** the emulator's test picture.
A phone found Game Low Latency locked with RGB and 4:4:4, and free with 4:2:2 and with 4K at
60 Hz in 4:2:0. The bars came after choosing a saved picture mode that had the setting off, and
after turning it off in the TV's own menu. They were gone within 0.7 seconds, and the TV said on
the screen that the setting is on. With Lumo's manager paused they stayed. After a new input
and after turning the TV on, the TV had the setting on before the first picture. On HDMI-5 it was
always free, and off stayed off.

**In another start the small programs ran without a manager.** Each of them ended at once. Then
the manager was killed while it had all three running. They were gone a second later, and the
stock manager took over.

Each picture of Lumo Home matched the one from the PC in every pixel. The PIN was in no
message of Lumo.

**It needs less memory.** After a start Lumo's programs used 2.2 MB, and 13.5 MB once Lumo
Home had been open. `lumo-color` adds 1.5 MB until a minute after the last question about a
picture. The stock manager used 50.5 MB.

## Limits

- **Going back to the stock manager** brings back its own list. Phones that have
  paired with Lumo have to pair again there, and phones that were removed with
  Lumo may use the TV again.
- **Streaming apps** also ask the manager, over [another way](../../docs/roadmap.md#what-the-tv-asks-of-the-manager)
  that Lumo does not have yet.
- **Back and Exit in an app** go back to the TV as well. The stock manager opens
  its home screen for them if the app does not want them. Nobody has tried yet
  what the TV does with them here.
- **The TV's terms for apps** need a page of their own in Lumo Home. Until then
  only an owner who has accepted them before can open apps.
- **The first setup** after a factory reset still needs the stock manager.
- **If `lumo-window` never works,** the screen stays black after the button of an app that
  Lumo cannot open. An input comes back once somebody has chosen another one in between.
- **A layer between the picture and the menus** can be solid black in the emulator. The TV's
  apps draw there. It was clear in the start with a device, and black in an earlier one before
  anybody had opened Lumo Home. [The stock programs do the same](../../docs/hdmi.md#why-the-hdmi-5-preview-went-black).
  The emulator cannot tell whether a TV shows that layer.
- **The TV's own menu still offers to turn Game Low Latency off** for a [PC](#the-picture-of-a-pc).
  The picture is then broken for about a second until Lumo turns the setting on again. The same can
  happen once with a picture mode that has it off. Lumo's own menu will follow the same rule
  as a phone.
- **A PC that sends HDR** is treated the same. Nobody has tried that yet, because the emulator has
  no such source.
- **A picture mode of the owner's has one value for all inputs.** The TV stores it that way.
  If Lumo has to turn Game Low Latency on for a PC on HDMI-2, it is on in this mode for HDMI-5
  too, and can be turned off again there.
- **A damaged part that is on** cannot say whose part it is once the TV has
  restarted. Until it is installed again, its client counts as a phone.
- **While the TV carries out a change, Lumo answers nobody else.** The stock manager
  still answers questions then. In the guest the longest change took seven seconds,
  and a key pressed while the TV fell asleep twelve.
- **A change that takes about 20 seconds** would make the TV restart its service,
  with either manager, because the answer to its question for a sign of life has to
  wait. With Lumo the stock manager would come back then. While the TV falls asleep it
  does not ask.
- **In Eco Mode a TV that started slowly can stay on with a dark screen.** Its
  interface program then loses its own report that it may switch off. That
  happens with the stock manager as well. It was seen in the emulator only.
- **The TV's interface program tries to open a second connection** for messages,
  which Lumo does not offer. After ten tries it gives up and works without it.
- **Any program on the TV can write to `/data`.** The stock system allows that.
  Lumo refuses a folder that others can change.

## Check it

```sh
make check-home-service
```

This builds all four programs, runs the tests on the PC and on an emulated
Cortex-A9, and then starts the manager in private namespaces with a TV that
exists only in the lab. That TV presses keys, asks for signs of life, sends too
much and too little, starts into standby, and restarts. The lab ends the helpers
in every way that matters. One of them also hangs and cannot be ended. They are
built with the compiler's checks for memory errors there. It needs the
[ARM tools](../README.md#run-the-tests), Clang, unprivileged user namespaces
and the archives of `make fetch`.

| File | Content |
| --- | --- |
| [src/main.rs](src/main.rs) | The program: what it waits for, and in which order |
| [src/service.rs](src/service.rs) | Who gets which answer, and what an event of the TV leads to |
| [src/pairing.rs](src/pairing.rs), [src/phones.rs](src/phones.rs) | The PIN and the list of phones. [src/pickle.rs](src/pickle.rs) reads the stock manager's list. |
| [src/programs.rs](src/programs.rs) | The TV's own programs |
| [src/launcher.rs](src/launcher.rs), [src/window.rs](src/window.rs) | Lumo Home on this TV |
| [src/extras.rs](src/extras.rs) | The optional parts and the owner's choice |
| [src/color.rs](src/color.rs), [src/picture.rs](src/picture.rs) | What the picture is like, and when to look after it |
| [src/bridge.rs](src/bridge.rs), [src/event.rs](src/event.rs), [src/television.rs](src/television.rs) | The connection to the TV |
| [src/properties.rs](src/properties.rs) | The flag that tells when the TV has started |
| [src/file.rs](src/file.rs) | Files that survive a power cut |
| [parts](parts) | The three small programs and how they are built |
| [lab.py](lab.py) | The lab. [lab_tv.py](lab_tv.py) is its TV, and [lab_color.py](lab_color.py) checks `lumo-color`. |
