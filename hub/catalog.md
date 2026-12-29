# Making a local TV app

A Lumo Hub app describes screens and the remote choices that connect
them. Hub renders the screens with the TV's own menu and type sizes.
Every choice needs a person to press OK. App data cannot start a
program, change a setting, open a file or use the network.

This is useful for a quiz, scorekeeper, branching story or an interactive
guide. It cannot make a browser, Android app or video service run on the
TV. Those would need their own runtime, media path and hardware checks.

## A small example

Save this example as `rounds.lumo` in its own catalog directory on the
development machine. The counter resets when the viewer leaves.

```json
{
  "format": 1,
  "id": "rounds",
  "title": "Round counter",
  "version": 1,
  "summary": "Count how many rounds the group has played.",
  "screens": [
    {
      "heading": "Rounds played  $a",
      "body": "Count one completed round or take one back.",
      "choices": [
        {"label": "Add a round", "to": 0, "count": "add_a"},
        {"label": "Take one back", "to": 0, "count": "take_a"}
      ]
    }
  ]
}
```

The [reader](src/package.rs) applies these limits to keep the memory
and drawing work small on this set.

| Field | Accepted value |
| --- | --- |
| File | A regular file up to 16 KiB. Its name is the ID plus `.lumo`. |
| `format`, `id`, `version` | Format 1, a stable ID of 1–22 lower-case ASCII letters or digits, and a positive 32-bit unsigned version. Increase the version for an update. |
| `title`, `summary` | At most 24 and 96 characters. Keep the name short enough to recognize from across the room. |
| `screens` | 1–32 entries. The first is screen 0. Every screen must be reachable from it. |
| `heading`, `body` | At most 40 and 150 characters. |
| `choices` | 1–4 entries for each screen, each with a different `label` of up to 19 characters. `to` is the destination screen number, starting at 0. |
| Optional `count` | `add_a`, `take_a`, `add_b`, `take_b` or `reset`. Add or subtract one, or clear both counters. Values stop at 0 and 99. Use `$a` and `$b` in headings, body text or choice labels. |

Use nonblank printable ASCII text. Extra fields are rejected. Keep the
choices distinguishable for all values of the counters. Back always
leaves the app. Exit returns to the underlying picture. Neither stores
a game in progress.

## Prepare a catalog for the lab

From the repository root, run `make build-hub-catalog OUT=FOLDER` to
prepare the three [examples](catalog). Add `HUB_CATALOG=SOURCE` to
supply a different directory with only the 1–12 desired `.lumo` files.
Use a fresh output location. The builder validates the complete set,
writes the compact packages to `FOLDER/catalog`, and reads them back.
A previously exported set with different contents is left alone.
`make build-hub OUT=FOLDER` adds the separate static ARMv7 program.

Review the source of every package. Hub recognizes the three original
apps by comparing all the parsed fields with the definitions included
when Hub was built. JSON indentation can change during export. A
change to any field, including a counter action or version, removes
the Lumo TV attribution. There is no publisher claim in format 1.

A higher version with an existing ID can replace an installed app
when the owner chooses **Update**. The header describes the installed
copy and the Update row describes the offer. Keep the ID for that
app alone. **Publisher unverified** includes other catalogs, even
when a name matches. Independent publishers still need a trust
mechanism before public distribution.

In the disposable guest, supply only the reviewed catalog directory at
`/system/share/lumo-hub` when starting the optional program. Keep the
directory readable and searchable by Hub, and the files read-only to its
user. Replacing the supply while Hub is stopped leaves installed copies
untouched. On restart, a higher version gets an Update row. An absent
offer leaves Open, Turn off or Turn on, and Remove available.

## Before offering an app

1. Exercise every path with arrows, OK, Back and Exit. Inspect the actual
   frame. Check the longest title, help text, and two-digit counters.
2. Install, open, turn off and turn on. End the Hub process from the base,
   detach the catalog, and start Hub again. Verify that the installed app
   works on its own.
3. Try a new version, a damaged package, an interrupted save and removal.
   Confirm that earlier saved preferences survive a failed operation.
   Removing the last app with default preferences should leave no files.
4. Check memory and idle work in the guest. Record physical measurements
   separately if a named trial is later approved.

The [test record](../docs/changes/hub.md) identifies what has been
checked. There is no live USB scan, public store or installation on a
physical TV in this workflow.
