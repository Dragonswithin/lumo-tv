# How an AI assistant uses the TV

**M60-D1 · Phone Control · separate assistant pairing**

An AI assistant can look at the TV and, if the owner allows it, change something.
This page says what it can do, what stays with the owner, and how a program
connects. [`mcp`](../phone/src/mcp.rs) and [its tools](../phone/src/mcp/tools.rs) are the
implementation. The [reference TV](handoff.md) has Phone Control.
The checks on its ordinary remote interface use a phone pairing.
A separate assistant connection through the local client still needs
verification on that TV.

## What stays with the owner

- **Being paired.** An assistant is paired like a phone, with the number that the TV
  shows. It is in the list under Menu, System, Phone Control, Paired Devices, and can be
  removed there.
- **Changing anything.** A new assistant only looks. The switch "Can Change Things" on its
  page in that list allows more, and takes it back.
- **All of it.** The switch "AI Assistants" keeps every assistant out. The TV works the same
  without them.

An assistant that may change things can do everything that a person can do with the remote
control. This includes every extra of Lumo, and Google Chromecast with the terms and reports of
Google. Resets, deleted picture modes, paired devices with their rights, joining a network and
installing apps have no tool of their own, but the keys of the remote control lead there. The TV
does not stop an assistant at the last step. The TV asks each assistant to get a yes first for
what nobody can undo or what would shut it out, such as turning off the network.

The number for a new phone and secret texts such as a Wi-Fi password never leave the screen.
In [Lumo Player](../player/README.md), the TV reports the app, its
standard actions and numbered rows. Server addresses, search text, library
titles, account details, sign-in codes and item identifiers stay out of
the TV screen and Web reports. The Player tools can report titles and
progress during an open, signed-in visit if you have enabled
[Assistant Access](lumo-player.md#assistant-access). The choice stays
on the TV until you change it or remove Player.

## What it can do

| Tool | What it does |
| --- | --- |
| `tv_status` | Whether the TV is on, its input and picture, the sound, and whether the assistant may change anything |
| `tv_settings` | Finds settings by page or by word: the value, all values, the usual one, what it does and why it has no effect at the moment |
| `tv_screen` | The menu, the keyboard, messages and the volume in words. The picture of the input is not in it. |
| `tv_change_setting` | Gives a setting another value |
| `tv_switch_input` | Shows another input |
| `tv_set_volume` | Sets the volume, one call at most 10 louder, or mutes |
| `tv_press_keys` | Presses keys of the remote control |
| `tv_type_text` | Writes into the keyboard on the screen |
| `tv_power` | Turns the TV or only its screen on or off |
| `tv_show_message` | Shows a sentence with the name of the assistant |

Only the first three are there until the owner allows more.

`tv_status` reports `input` and `input_name`. For Lumo Hub these stay
`lumohub` and `Lumo Hub` while an app opens or plays. If the saved Hub
is unavailable, both are null. Use `tv_screen` to read the input chooser.
The separate [Hub inspector](../hub/README.md#ai-tools) identifies the
Hub package even when it is running against a sample library.

**Looking comes before changing.** A change names the value that the assistant has seen
(`from`), and a key names the screen (`mark` and `seen`). The TV compares them at the moment
of the change. If a person was there first, nothing happens and the answer is `changed`.
Every other answer has the value from before and the one that the TV has now, so a change can
be taken back.

In Eco Mode the TV has no network while it is off. So `tv_power` refuses to turn it off
until the assistant says that a person has agreed.

A tool that has not done its work says why in a sentence, and with one of these words:
`invalid_input`, `not_found`, `not_ready`, `changed`, `refused`, `forbidden`, `busy`.

## How a program connects

The [Model Context Protocol](https://modelcontextprotocol.io) runs on the same port and with
the same certificate as everything for phones, at `https://TV:7345/mcp`. There is no new
port. The TV knows the versions `2026-07-28`, `2025-11-25`, `2025-06-18` and `2024-11-05`,
answers each request with one JSON body and remembers nothing between two of them.

1. `PUT /pairing/start` with `DEVICE_ID`, `DEVICE_NAME` and `"DEVICE_KIND": "assistant"`.
   The rest is [the same as for a phone](phone-api.md#pairing-a-phone).
2. Send the key with each request, as `Authorization: Bearer KEY` or as `AUTH: KEY`. It is good
   for `/mcp` alone. The key of a phone does not work there.

| HTTP status | Why |
| --- | --- |
| 401 | The key is missing or was removed. |
| 403 | The owner has switched assistants off, or the request comes from a page in a browser. |
| 405 | Only `POST` is there. |

The certificate is the TV's own. A program has to remember it from the pairing, as Lumo
Remote does. Most programs for assistants cannot do that, so they need a small one in between
that runs on the computer. `lumo-cli mcp` is meant to become that.

50 calls within ten seconds are the most, for all assistants together.
