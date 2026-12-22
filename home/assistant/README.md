# Home Assistant

This folder is an [optional part](../../docs/board.md#the-base-and-the-extras)
of Lumo. With it, Home Assistant's built-in
[VIZIO SmartCast integration](https://www.home-assistant.io/integrations/vizio/)
can control the TV without an add-on. Lumo does not need it, and the owner can
turn it off or remove it at any time.

It has run only in a lab on a PC so far, against the library that Home
Assistant uses. It is not on a TV, and no installer uses it yet.

## What it does

Home Assistant uses the same API as Lumo Remote, with a few differences. The
part translates only those. Lumo answers everything else as for a phone.

| Home Assistant | Without this part | With it |
| --- | --- | --- |
| Asks for the list of inputs | Finds none | Gets the inputs that can be chosen |
| Chooses an input | Cannot | Lumo switches to it |
| Opens SmartCast Home | Refused | Lumo Home opens |
| Checks in its setup form whether it is still paired | Needs a new PIN | Keeps its permission |

The part is one program of 372 KB. It opens no port and no file and gets no
permission or serial number. It can only ask Lumo, which treats the question
like a request from a paired phone.

## What the owner decides

| | Home Assistant | Phones |
| --- | --- | --- |
| **Not installed** | Can pair with the PIN on the screen, like any device. It then has power, volume, mute and the remote's keys. | No difference |
| **Installed** | Also has what the table above lists. No new PIN. | No difference |
| **Turned off** | Has no access and shows the TV as not available. It cannot pair, and no PIN appears. Its permission is kept for later. | No difference |
| **Program fails** | Loses that request after half a second at most. After three failures in a row the program rests for ten minutes. | No difference |
| **Removed** | Loses its permission. The program and its folder are deleted. Afterwards it is like any device without a permission. | No difference |

The owner decides this on the TV with the phone's arrows and OK, under
**Home → Extras → Home Assistant**. The TV asks before it removes anything.

## Limits

- **A volume number is refused.** Volume up, down and mute work. The rest waits
  for the [volume comparison](../../docs/changes/home.md#volume-in-the-stock-guest).
- **Lumo's own apps are missing from its list of apps.** Home Assistant loads
  that list from VIZIO.
- **Lumo forgets the choice when it ends.** Before this goes on a TV, a part that
  was turned off must stay off after a restart.
- **It needs a user without rights on a TV.** In the lab it runs as the same
  user as Lumo.
- **Not tested:** finding the TV by itself, the sound mode, a complete Home
  Assistant server, the stock guest and a TV. Entering the TV's address works.

## Check it

```sh
make fetch-home-assistant
make check-home-assistant
```

The first command downloads the library and what it needs into `sources/`. The
[checksums are fixed](../../tools/assistant-requirements.txt). The second needs
the [ARM tools](../README.md#run-the-tests) and unprivileged user namespaces.
Its lab has a network of its own with nothing but the loopback address.

| File | What it is for |
| --- | --- |
| `extra.json` | The part's name, two sentences for the Extras page, the client it serves and its program |
| `src/lib.rs` | The differences from the phone API |
| `src/main.rs` | The connection to Lumo, one line per message |
| `lab.py` | The checks. A phone must see the same TV in every state. |

[extra.rs](../src/extra.rs) in Lumo's base starts and stops the program. It
knows nothing about Home Assistant.
