# What Lumo's manager answers a phone

**M60-D1 · SmartCast 11.0.120.1-1 · December 22, 2026 · emulator only**

Lumo Remote, Home Assistant and other remotes ask the TV through one
interface. The stock program behind it is [`manage`](apps/manage.md), and Lumo's is
[one manager](../home/service/README.md) for everything. This page says which
requests it answers, where it differs on purpose and how both were compared.
[Remote control](remote.md#lumo-home-control-contract) describes the part that Lumo
Home handles itself.

Nothing here is installed on a TV.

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

## What is missing

- **What the TV asks.** Streaming apps, the first setup and more of the TV's own
  programs [use the manager too](roadmap.md#what-the-tv-asks-of-the-manager).
- **A page for the paired phones.** Nobody can see or remove one on the TV yet, except
  the client of an [optional part](../home/assistant/README.md).
- **A newer list of addresses.** Lumo reads the TV's list and does not renew it.
