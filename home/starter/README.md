# Starting Lumo with the TV

The starter runs a Lumo program in a stock program's place when the TV turns
on. If that start fails once, the TV uses its own program again without any
help. It has worked in the [running guest](#in-the-running-guest). It is not on
a TV, and no installer uses it yet. See
[what comes first and last](../../docs/board.md#replace-these-last).

## How it works

One line goes into the stock script that starts the program, directly before
the script's own command:

```sh
test "$(/system/lumo/lumo-starter ask manager)" = yes && exec /system/lumo/lumo-starter run manager STOCK...
exec STOCK...
```

The second line is the stock one and does not change. If the starter is
missing, damaged or does not answer `yes`, the script simply goes on with it.

| Step | What happens |
| --- | --- |
| Ask | The starter creates two marks and then answers `yes`. One is on the card, `/data/lumo-manager.hold`. The other is in memory, `/tmp/lumo-manager.ran`, and disappears when the TV restarts. |
| Run | It turns into Lumo's program. That program keeps the stock one's process number, input, environment and arguments. |
| Confirm | Lumo's program deletes the mark on the card once the TV accepts its work. |

**The mark on the card decides.** If it is there at the next start, the last
start did not work. This covers a program that ends, one that hangs and a power
cut in the middle.

| What went wrong | What runs instead |
| --- | --- |
| The starter or Lumo's program is missing or damaged | The stock program, usually in the same start |
| Lumo's program ends before it works | The stock program, as soon as the TV starts the service again |
| Lumo's program hangs | The kernel ends it after 60 seconds at the latest. Then the same |
| The TV loses power before the program works | The stock program, from the next start on |
| Lumo's program ends later | The stock program until the TV restarts. Then Lumo again |
| The card is missing, full or read-only | The stock program |

## For the owner

After a failed start the TV stays with its own software until you decide:

```sh
rm /data/lumo-manager.hold            # try Lumo again with the next restart
echo stock > /data/lumo-manager.hold  # use the TV's own software from the next restart on
```

Lumo never deletes this file while it has text in it. Unplugging the TV in the
first seconds of a start also counts as a failed one.

## Limits

- **Something must start the service again** after a program ends or hangs. The
  TV does this for its manager. Check it for every other program first.
- **A program that the TV needs to stay on must confirm late.** If it confirms
  and then takes the whole TV down, the next start tries it again.
- **Programs that start before `/data` is ready always stay stock,** because
  the starter could not remember a failure.
- Every program on the TV can write to `/data` and `/tmp`. A forged mark can
  only choose between the two installed programs.
- **A factory reset deletes the mark and keeps Lumo.** It empties `/data` and
  leaves the system partition alone. Lumo would start again, even if you had
  chosen `stock`. The [installer has to change that](../../docs/roadmap.md#what-the-tv-asks-of-the-manager).
- **The backup login must be added first and removed last.** Both use the folder
  `/system/lumo`, and [its command](../package/README.md#starting-the-backup-login-with-the-tv)
  still expects that folder for itself.
- **A start straight into standby is up to the program.** The TV asks nothing of
  it then, so it has to find its own proof. [Lumo's manager](../service/README.md#the-parts)
  asks the TV whether it is on.
- **Not tested:** a real card, which can have a cache of its own.

## In the running guest

One virtual card went through seven starts of the stock system. Lumo's manager
of the phone API took the stock manager's place. In this test it answered the
TV's signs of life and refused every request.

| Start | What happened |
| --- | --- |
| Before the change | The stock manager ran. |
| 1 and 2 | Lumo's manager ran. It reported success 12 seconds after its start both times. |
| 3 | The power went off when Lumo's manager began. The mark was already on the card. |
| 4 | The stock manager ran without any help. Then the owner deleted the mark. |
| 5 | Lumo's manager ended at once. The web server started a program again and the stock manager was back 1.5 seconds later. The owner deleted the mark again. |
| 6 | Lumo's manager hung. The TV ended it and started the service again. The stock manager was back 33 seconds later. |

These are the guest's own seconds. In every completed start the screens and all
26 service states matched the start before the change. Afterwards the line
and the files were removed, and every file on the system partition was the
original one.

**A Lumo program can be too fast for the TV.** The TV starts its manager before
its interface. The stock manager takes seconds to load and never notices.
Lumo's was ready at once, so it waited for the file that the interface leaves
in `/tmp`.

## Check it

```sh
make check-home-starter
```

This builds the starter for the TV's processor and runs 13 unit tests and a lab
in private namespaces, with no TV and no stock file. A made-up startup script
gets the line and then starts working, missing and faulty programs. The lab
cannot show whether the mark survives a power cut on a real card.

| File | Content |
| --- | --- |
| [src/lib.rs](src/lib.rs) | The rules, the marks and `confirm` for Lumo's programs |
| [src/line.rs](src/line.rs) | Adds the line to a script and removes it exactly |
| [src/main.rs](src/main.rs) | The program |
| [lab.py](lab.py) | The lab |
