# viziomDNSApp — mDNS discovery and identity

`viziomDNSApp` handles local discovery of the TV.

## What it does

The service advertises the television on the local network. It
uses information from the platform and the [SmartCast manager](manage.md).
Its presence explains how a phone can discover a TV. Discovery alone
does not establish that pairing, a remote action or playback succeeded.
Do not include identity caches or pairing information in reports.

## What it needs from the manager

The program knows nothing about the TV by itself. After each start it

1. looks once a second for a word that the [manager](manage.md) leaves in a file for the
   TV's own programs, and waits as long as it takes,
2. signs in to the manager with that word, from the TV's own address,
3. asks for the TV's name, model, serial number, version, network addresses, language,
   country and power state, and whether the first setup and the terms for apps are done,
4. announces `_viziocast._tcp` with these values and the port of the phone interface.

A question without an answer only leaves its field empty, with one exception: the TV is
then announced as one whose first setup is not done. Without the word the program never
gets as far as the announcement, and a phone then needs the TV's address.

**With the stock manager, the sign-in never works.** The stock word ends with a line
break, and the program puts that into the address of its request. The stock manager
answers the questions all the same. Lumo leaves the line break out.

## Why it matters for Lumo

This announcement is how a phone finds the TV in the home network. Lumo Remote takes the
model from it, and nothing else about the TV's identity.

**Lumo's manager leaves such a word and answers these questions.** The word is new at
each start. Only root and this program's group can read it, and the sign-in opens nothing
beyond the questions. Lumo leaves out VIZIO's own number for the TV. See
[who may ask what](../../home/service/README.md#who-may-ask-what).

A new name in the TV's menu changes the announcement. The program is one of the
[independent services](../roadmap.md#finish-line) that Lumo replaces later. Bluetooth is
separate: the [virtual setup](../bluetooth.md) announces Lumo's own service there.
