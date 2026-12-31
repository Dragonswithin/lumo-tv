# ARM graphics build

The default [Web Engine build](../README.md#build-a-private-release)
uses viewer 2 and has no Mali payload. Viewer 3 is a private development
build. It still uses WebKit's direct page drawing. Only the separate
renderer may use the ARM driver. A successful link does not validate
display memory, prove scanout or enable movie playback.

## Inputs on the development computer

Use the same pinned SDK and host tools as Web Engine. The adapter needs
the vendored Rust dependencies from `make fetch` and the hard-float
standard library from `make fetch-cast-media`. The build checks it against
[the toolchain lock](../../tools/cast-media.lock). Set `LUMO_SOURCES`
for a different source cache or `LUMO_GPU_RUST_STD` for the same archive
at an absolute local path.

Supply two absolute paths from the owner's existing private files.

* `LUMO_GPU_LIB` points to the matching locked `/lib` directory.
  The linker and ABI checks read those files. They stay out of the payload.
* `LUMO_GPU_DRIVER` points to the owner's ARM `libMali.so`. The build
  never fetches the driver. The private development payload contains it.
  Keep all resulting files local to that owner.

## Check the low-level build alone

Run the following in a disposable, owner-only directory directly under
`/var/tmp`, with `TMPDIR` pointing to it. Run the whole sequence through
the project's foreground scratch wrapper. Set `repo` to the absolute
path of the checkout before entering scratch. If the private SDK has
already been prepared, only the last command is needed.

```sh
cd "$TMPDIR"
python3 -B "$repo/web/fetch.py"
bash "$repo/web/platform.sh"
bash "$repo/web/gpu/test-build.sh"
```

The check cross-compiles the window twice and compares all four files.
It builds the measurement tools separately and checks that the packager
rejects mixed programs. No command here executes ARM code or accesses a TV.
The scratch wrapper removes the SDK when the last consumer exits.

To test supervision alone, run `bash web/gpu/test-build.sh rights`
in the private step on a Linux host with subordinate UIDs and GIDs
and `unshare --map-auto`. The harness calls the post-mount code
inside its own user, network and PID namespaces. It checks process
credentials, cancellation, parent exit and both locks with a stand-in
at the point where the real child would apply its system call filter.
It opens no GPU device and starts no driver.

For a Web-only support build, compare the intended input with the
current checked release first. Run `python3 -BI web/baseline.py "$HUB_BASE"`
from the matching source snapshot. The preflight rejects a superseded
archive, a withdrawn or mixed receiver and mismatched media sources.
The wrapper repeats the comparison with the finished archive. With
`HUB_BASE` set, `bash web/gpu/test-build.sh baseline` checks the guards
without a cross build. These checks compare only build inputs. They do
not query the TV or discover whether a later update has been installed.

An archive with separate `receiver/` sources records a launcher update
on top of an existing Web build. Verify the archive checksums first.
In private scratch reconstruct the root revision and patch, then
reconstruct the receiver revision and patch in a second directory.
Replace the first copy's entire `cast/` directory with the second
copy's `cast/`. Keep the Web build's `base/` and `line/` sources.
Use the current [preflight](../baseline.py) in that temporary tree.
Two launcher versions can share a receiver library and still require
different Cast sources. The comparison checks both binaries against
the saved release.

For a Cast-only update, the Base patch lives in the release where
the installed `lumo-base` was built. Reconstruct that patch first,
then import `cast/` from the launcher release. The Web support
builder keeps that launcher intact, including its private GPU assets.
For a runtime-only build, `--runtime` checks the actual pair without
requiring either source copy. A change confined to GPU code can
produce different launcher bytes from the same Rust sources.

For individual link checks, `bash "$repo/web/gpu/build.sh" window` creates
`gpu/`. The `offscreen` argument writes to `gpu-offscreen/` instead.
The latter builds a pbuffer renderer with sample readback, a timing
renderer and the measurement client. Neither renderer imports a window
or a buffer swap. Each launcher carries its build mode in an ELF section.
The verifier also checks ARM hard float, loader dependencies, versioned
imports and rendering symbols. These are static checks.

The window renderer and its base worker are a matched pair. Each of four
initial swaps has two readers. The window callback waits for a zero
byte on the flip socket. The drawing thread waits for `Q` on the command
socket after the swap. Only the base can send either after checking
all four isolated points in that slot. The fourth pass reuses the first
slot. After the fourth grant the renderer sends `R` and begins normal
commands. The offscreen fixtures start at `R` with no flip socket.

## A renderer change for an existing viewer 3 engine

Use the exact previous engine with its film plugin, the locked libraries
and the same private driver as before. In the prepared SDK directory in
scratch, stage a new engine in an unused directory.

```sh
bash "$repo/web/gpu/build.sh" window
python3 -BI "$repo/web/gpu/refresh.py" "$PREVIOUS_ENGINE_FOLDER" "$PWD/gpu" "$TMPDIR/updated"
```

This checks the new renderer against the installed adapter and driver.
Only `gpu/renderer` changes. The resulting `engine.json` and `engine.bin`
still need the matched controller and normal verified engine upgrade.
Set `WEB_RECEIPT=$TMPDIR/updated/engine.json`,
`LUMO_WEB_PREVIOUS_RECEIPT=$PREVIOUS_ENGINE_FOLDER/engine.json` and
`WEB_SCOPE=runtime` for `tools/base.sh build-web-support` on a checked
`HUB_BASE`. Keep the finished bundle private.

The TV presenter alone can supply tightly packed unprotected I420 at
its original or sampled dimensions. The destination keeps the original
aspect ratio after a clockwise turn. One byte `U` marks return from the
texture uploads. The flip socket marks the completed drawing, separately
from the TV's layer exchange. No movie pixels are read from the GPU.

## Private development payload

For a local staging check in the same SDK directory, use a fresh tree
with no earlier `gpu/` or `payload/` output.

```sh
export LUMO_WEB_GPU=window
bash "$repo/web/compile.sh"
python3 -B "$repo/web/stage.py"
```

This creates a viewer 3 receipt and payload. The only additional files
are `gpu/boot` and `gpu/renderer` with mode 0755, and
`gpu/liblumo_window.so` and `gpu/libMali.so` with mode 0644. They live
outside the directory available to WebKit. Diagnostic programs and the
contents of the SDK are excluded.

A full support release is separate. For a graphics development build,
[the builder](../build.sh) requires the same explicit opt-in,
`WEB_SCOPE=runtime` and an absolute `HUB_BASE` pointing to the verified
installed archive. It refuses superseded archives and the withdrawn
Cast player. Verify that the base source also matches the installed
release outside the selected change. A viewer 2 to 3 refresh can add the
four files if the new engine retains every old path. Refresh cannot remove
files. Build checks confer no authority to install or start a program on
the set.

## Restricted engine upgrade

The [Cortex-A9 NEON viewer 3 build](tests/wpe-build/README.md#ordinary-viewer-3)
drops 18 ARM libraries. Its private support controller can optionally
authorize one specific transition from a CPU receipt with viewer 2 or
with no viewer field. The default controller has no previous receipt.
The media experiments and their plugins stay outside this procedure.

### Host build and isolated checks

Keep the complete previous engine package on the computer. Set
`PREVIOUS_ENGINE_FOLDER` to its absolute directory containing the
reviewed `engine.json` and `engine.bin`. Before running the linked viewer 3
build with `LUMO_WPE_PLATFORM`, export the extra input.

```sh
export LUMO_WEB_PREVIOUS_RECEIPT="$PREVIOUS_ENGINE_FOLDER/engine.json"
```

The builder checks both payloads, each file and the allowed layout change.
It embeds both receipts in the new controller. The old engine bytes stay
on the computer. The TV accepts only the two compiled digests in either
order. It takes no list of paths or removal instructions from the sender.

Run `make test-web` in the project scratch wrapper for synthetic host
checks. They cover interrupted changes in both directions, malformed files,
preservation of disabled apps and saved logins, and mocked transfers.
Separately rehearse the exact support update, upgrade, undo and support
reversal in a disposable guest. Check the app inventory, login state and
normal TV controls after each step.

### Transfer on an approved target

Follow the [support release procedure](../README.md#installation-on-the-matching-lumo-only-tv)
only after the guest checks and the owner's approval for that change.
Complete the support update and normal controls checks first. Skip the
`--engine` step, which is for a new installation.
Use the settled **new** support directory as `RELEASE` for every command
below. If it contains no engine, add `--runtime-folder "$ENGINE_FOLDER"`
with the matching new engine directory. Close the web app first.

Check the installed engine, its apps and free space before transferring
any files. The report gives byte counts. `required` includes the full
transfer, 32 MiB of operating space and an initial `retry_reserve`.
That allowance covers all files that can grow, rounded up individually
to 4 KiB, plus 1 MiB for directories and receipts. It assumes no savings
from smaller replacements or removals. A verified `pending` transfer
can use that allowance to stage the full transfer again. It can reclaim
only a checked draft of this transfer. Check space again before undo,
which can require a larger transfer.

```sh
python3 -B web/install.py root@TV "$RELEASE" --upgrade "$PREVIOUS_ENGINE_FOLDER" --check-only
```

For the approved upgrade, send only the new and changed files.

```sh
python3 -B web/install.py root@TV "$RELEASE" --upgrade "$PREVIOUS_ENGINE_FOLDER"
```

The controller checks the space again under the write lock, verifies the
draft and marks the engine unavailable before changing any live file.
It removes only the 18 expected libraries, checks the entire resulting
tree and commits the target receipt last. App data and the engine's
enabled state stay in place. If interrupted, check the settled release,
repeat the same preflight and rerun the same direction. A pending receipt
blocks startup and a change of direction. A completed transfer can be
verified again without resending its files.

### Undo before reverting support

Keep the new controller active for both commands. Undo restores the
previous files from the computer and removes the four graphics files
and their empty directory. The original viewer without a viewer field
cannot run apps that request saved accounts. If any such app is installed,
even disabled or signed out, undo to that viewer stops before changing the
engine or apps. Viewer 2 supports saved accounts.

```sh
python3 -B web/install.py root@TV "$RELEASE" --undo-upgrade "$PREVIOUS_ENGINE_FOLDER" --check-only
python3 -B web/install.py root@TV "$RELEASE" --undo-upgrade "$PREVIOUS_ENGINE_FOLDER"
```

Wait for the previous receipt and inventory to verify. The new controller
will show the restored CPU engine as incompatible. Revert the support
release separately and verify the matching CPU controller and engine
together before reopening apps.
