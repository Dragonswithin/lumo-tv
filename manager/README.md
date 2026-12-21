# Lumo input and app manager

This is the first original Lumo TV userspace program for the M60-D1.
It tracks the selected input, verifies simulated requests and remembers
the last HDMI port while it runs. It starts with no assumptions about
the TV. The existing remote has priority.

[Lumo Home](../home/README.md) embeds the Rust library for HDMI
selection. A change observed independently can end a pending request.
Only Lumo Remote controls the Home screen. The PC status viewer below
is a separate read-only tool.

**No TV installation is needed.** The Rust program reads standard input and
writes replies to standard output. It has no TV transport, paired
identity, startup service, settings writer or stock software dependency.
Stopping it discards its in-memory state. The simulated launcher uses
catalog IDs only. It cannot execute an app, file, URL or command.

## PC status view

Use Linux with Rust, Cargo, Make and Python 3.11 or later. The live
view uses an existing [Lumo CLI](https://github.com/Dragonswithin/lumo-cli)
pairing with your TV. The CLI must be available as
`~/.local/bin/lumo-cli` or on your executable path. The window uses
PySide6. The text command works without Qt.

| Command from the repository root | Effect |
| --- | --- |
| `make manager-status` | Build on the PC and read a single snapshot in the terminal. |
| `make manager-view` | Open a temporary desktop window. |
| `make install-manager-view` | Install the viewer for this Linux user. Installation makes no TV request. |
| `make remove-manager-view` | Remove the installed viewer, its command and its Applications entry. |

After installation, open **Lumo TV Status** in Applications or run
`lumo-tv-status`. The highlighted HDMI socket indicates selection.
Refresh with the button or F5. Use `lumo-tv-status --text` to read
once and exit. Neither mode changes the input, launches an app,
alters pairing or installs a background service.

![Example desktop reading for HDMI-5](examples/status.png)

Each snapshot opens one CLI session and reads `input`, `status` and
`input` again, then quits. The direct readings must agree with the
single selected input in the status list. The [PC adapter](status_view.py)
sends just that canonical identifier to the Rust manager in
`--from-status` mode and checks the complete reply. The signal fields
come separately from the TV. They cannot prove a visible picture or a
ready app. A selection can change between samples.

The view clears the previous reading on Refresh. Missing, changing or
ambiguous selections show **Unavailable**. Unverified signal fields
show **Unknown**. The read time stays visible until the next refresh.
Closing the window ends the view. An in-flight read has a timeout.

The command is installed in `~/.local/bin`. The application files
are under `$XDG_DATA_HOME/lumo-tv-status` and the desktop entry under
`$XDG_DATA_HOME/applications`. The data directory defaults to
`~/.local/share`. To update, close the view, remove it using the old
checkout and install the new version. The installer refuses to
overwrite a conflicting path. Removal preserves changed files and
the existing CLI configuration.

## Try it offline

Use Linux, Make, Python 3.11 or later, and a recent stable Rust and
Cargo with edition 2024 support. The reference build uses Rust 1.99.1.
From the repository root run

```sh
make manager-demo
make manager-replay < manager/examples/status.jsonl
make test-manager
```

The demo uses a local pipe. Watch HDMI-5 become selected without a
signal, then receive one. Music becomes ready, Return selects HDMI-5
again, and an independent HDMI-1 selection overrides the next launch.
An offline page ends a later launch with a failure. Only an explicit
Return leaves it. The demo also [replays stock guest selections](examples/hdmi.csv)
with immediate readback. It replays the hidden User Manual window and a
delayed HDMI-5 reply after the existing remote selected HDMI-1. The
program does not need access to the guest.

The HDMI file contains twelve switches across three independent guest
boots. `settled` waits for the full No Signal title. `first_match`
also accepts a matching input banner with signal unknown. `active`
starts with a visible chart on HDMI-1, visits empty HDMI-5 and requires
the same chart on return. The reported intervals use the recorded
emulator wall times. Replay sends the observations immediately and checks
the destination, evidence type, order and signal for each switch.

The [sample replay](examples/status.jsonl) uses synthetic input. You
can substitute saved Lumo CLI `status`, `status --full` or connected
session status output. Include just the JSON objects, one after another.
The adapter accepts indented and compact objects. It reads a single
selected input and drops app data on HDMI. If the selection is missing
or ambiguous, it clears the current and previous inputs. A saved status
cannot establish video signal or app readiness. Keep local status files
private.

The Make targets clean their build directories when finished. The
first build needs the locked crates in the local Cargo cache or access
to the registry. If the project already has a `sources/vendor` directory,
the build uses it offline. `LUMO_SOURCES` can point at another such
source directory. No board emulator or firmware is needed.

## Check the ARM program

```sh
make check-manager-arm
```

This uses LLVM LLD, GNU readelf, file, and QEMU user mode
(`qemu-arm-static` or `qemu-arm`). Use a Rust toolchain with the
`armv7-unknown-linux-musleabihf` standard library. With rustup, add it
using `rustup target add armv7-unknown-linux-musleabihf`. With the
existing project source cache and Rust 1.99.1, the script also supports
the matching archived standard library. It checks the archive against
[the source lock](../tools/sources.lock) and extracts it with bsdtar.

The build checks for a dynamic loader and shared-library dependencies,
then runs the release program under an emulated Cortex-A9. That checks
the instruction set and process behavior. The [comparison record](../docs/changes/manager.md)
separates these results from a full guest and a real TV.

Rust lets us use distinct types for ports, apps and pending requests.
The selection logic forbids unsafe code. A small Linux wrapper waits
on the input descriptor with `poll`. With no outstanding request it
waits indefinitely. A request adds one monotonic deadline. Status
updates, an incomplete input line and duplicate replies cannot extend
it. There is no periodic status read, heartbeat or reconnect loop.

## Run a local session

Developers can also build with Cargo directly. Use a disposable
target directory. Supply newline-terminated JSON and consume the replies.

```bash
(
  set -eu
  work=$(mktemp -d /var/tmp/lumo-example.XXXXXXXX)
  trap 'rm -rf -- "$work"' EXIT
  export TMPDIR="$work" CARGO_TARGET_DIR="$work/target"
  cargo build --quiet --locked --release --manifest-path manager/Cargo.toml
  "$CARGO_TARGET_DIR/release/lumo-manager" --simulate --app music <<'JSON'
{"op":"observe","seq":1,"view":{"source":{"hdmi":5},"signal":"present"}}
{"op":"request","id":1,"target":{"app":"music"}}
{"op":"ack","id":1,"accepted":true}
{"op":"observe","seq":2,"id":1,"view":{"source":"apps","app":"music","ready":false}}
{"op":"observe","seq":3,"id":1,"view":{"source":"apps","app":"music","ready":true}}
{"op":"return","id":2}
{"op":"ack","id":2,"accepted":true}
{"op":"observe","seq":4,"id":2,"view":{"source":{"hdmi":5},"signal":"present"}}
JSON
)
```

Expected events are `observed`, `simulate`, `accepted`, `observed`,
`confirmed`, `simulate`, `accepted` and `confirmed`. Each reply includes
a snapshot with `mode`, `seq`, `current`, `last_hdmi` and `pending`.

## Input formats

| Option | Input | Behavior |
| --- | --- | --- |
| Default | Protocol below | Observe only. Requests and Return cannot produce an intent. |
| `--from-status` | Saved status with `selected_inputs` and optional `app_id` | Observe only. Pass `--app music` to recognize that catalog ID on the apps source. |
| `--from-inputs` | Saved successful input list, one `ITEMS` entry with a `VALUE` array of choices | Observe only. Read canonical `CNAME` and boolean or uppercase `SELECTED`. Ignore custom labels. |
| `--simulate` | Protocol below | Emit a local intent for an explicit request. Cannot be combined with either replay option. |

Each record is limited to 4,096 bytes before the terminating newline.
Use one line per protocol record. Invalid records are ignored without
echoing the data. Invalid saved snapshots mean loss of observation.
End of input cancels unfinished work. Read the output continuously if
using pipes. A full output pipe can block the writer.

## Protocol

| Operation | Required fields | Result |
| --- | --- | --- |
| `observe` | `seq`, `view` | A new independent observation supersedes a pending request, even if it happens to match. Include the optional `id` only for a fresh readback tied to that transaction. |
| `request` | `id`, `target` | Request one port or one allowlisted app. An already selected port or ready app returns `already_current`. |
| `return` | `id` | Request the last observed HDMI port. Requires current knowledge of the source. |
| `ack` | `id`, `accepted` | Record the first transport result. A refusal ends the request. Acceptance remains pending until fresh matching evidence arrives. |
| `lost` | None | Clear current view, HDMI history and pending work. |
| `status` | None | Report local state without reading the TV. |

- Use positive, strictly increasing 64-bit integers for observations
  (`seq`) and a separate series for requests (`id`). Continue both
  series after `lost`. A rejected or busy request consumes its ID.
  Stale observations, unrelated replies and duplicate requests cannot
  take over a later action.
- On process restart, start with a fresh stream. Discard any old
  callbacks before reusing an ID. The manager stores no previous
  process identity, request numbers or return history.
- A target is `{"hdmi":5}` or `{"app":"music"}`. Use ports 1–5.
  Register up to 64 distinct app IDs with repeated `--app ID` options.
  An ID contains 1–64 lowercase ASCII letters, digits, dots, hyphens
  or underscores and begins with a letter or digit.
- A view requires `source` equal to `{"hdmi":1}`, `"apps"` or
  `"other"`. Optional `signal` is `"present"`, `"absent"` or
  `"unknown"`. A confirmed selection can have no signal. An app view
  may include `app`, `ready` and an `error` of `"offline"` or
  `"unavailable"`. An error for the requested app ends the attempt as
  `failed`, even if a readiness flag is also present.
- The adapter must observe the requested app in the foreground before
  it reports readiness. A launch reply, app process or old ID is
  insufficient. Either the acknowledgment or the new view may arrive
  first. Only the latest correlated view counts.
- Only `simulate` asks the lab to act. It is never retried or queued.
  Default timeout is 4,000 ms. Use `--timeout-ms N` for 1–60,000 ms.
  A timeout invalidates the current view. Wait for a new independent
  observation before issuing any new request. There is no automatic
  switch back. An independent remote selection takes effect immediately.

[Selection policy](src/lib.rs) · [Stream driver](src/main.rs) ·
[Saved data adapters](src/replay.rs) · [Selection tests](tests/selection.rs) ·
[Executable checks](lab.py)
