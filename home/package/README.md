# Lumo Home package lab

Run `make check-home-rollback` from the project root. The
[build requirements](../README.md#rollback-checks) include Clang and
llvm-ar for the ARM version of ring. All output is disposable. This
test has no live installer, television connection or release identity.

## How to repeat the check

1. The build runs the [format tests](src/lib.rs) on the host and
   emulated ARM. It builds two unmodified open programs, the Lumo
   observer as the previous app and Home as the candidate.
2. A [host tool](src/bin/lumo-lab-seal.rs) creates two temporary
   Ed25519 identities in memory. Each signs the same test body.
   Only the first public key is placed in the verifier's read-only
   test directory. The signing tool exits before the transfer begins.
3. The [sandbox](../rollback.sh) transfers one file twice, first
   through a FAT32 image and separately over a local SSH pipe.
   The test compares each copy with the original. It supplies the
   [ARM verifier](src/bin/lumo-lab-verify.rs) with the staged bytes
   through standard input. The trusted public key and previous
   program are separate inputs outside the transfer.
4. Only a successful check returns the program. The test compares
   those bytes with the independent build and checks the current app,
   its preference file, space and the simulated target details.
   A transfer signed by the other identity must fail before any
   backup or change.
5. Each route runs six independent [rollback cases](../../docs/install.md#what-we-tested).
   Every successful undo must restore both files and receive a reply
   from the previous ARM program. A second resume must do nothing.

For the accepted-app case, a second OpenSSH session runs a fixed
[ARM receiver](src/bin/lumo-lab-undo.rs) in the sandbox with Home
closed. The supervisor has already written the role and trial number
to a private nine-byte record. The [request check](src/owner.rs)
requires that role, number and record length. A request cannot
select its own role. The receiver runs only in `/fixture` in this
sandbox or `/data/lumochk/owner` in the private stock guest, and
only when that directory has mode 0700. Authentication belongs to the SSH channel. Neither
the trial number nor the package grants permission to undo a change.
Check that the receiver refuses stale, misaddressed, incomplete,
extended and approval records, then saves one valid request without
replacing it on a duplicate. Only the supervisor restores the files.
A separate run assigns the **Control** role to the same receiver and
returns only the accepted record. It installs no app. That run also
checks that the receiver refuses a directory other users can enter.

## Approval from a new login

A change that breaks root login must not become permanent. The
[approval receiver](src/bin/lumo-lab-keep.rs) therefore needs an SSH
connection that started after the change. The supervisor writes two
facts to the private directory once the change is active: the time since
boot and the names of the SSH servers that may carry the approval. These
are the one the owner used before the change and Lumo's
[backup login](../fallback/README.md). The [login check](src/login.rs)
follows the receiver's parent processes to the nearest one with such a
name and compares its start time.

The test opens an SSH connection, installs the app and then sends the
approval over the open connection. The receiver refuses it, although the
command itself is new. A separate login with the same key is accepted
once. Stale, incomplete, extended and undo records are refused. If an
undo was recorded first, the approval is refused. Only a recorded
approval lets the test supervisor keep the app, and an undo still works
afterwards.

The check guards against a mistake. SSH authenticates the owner, and root
could bypass it. An approval through the backup login shows that the
backup works. It does not show that the owner's own server still does.
The [running guest](../../docs/changes/home.md#rollback-in-the-running-guest)
repeated it with the TV's stock SSH server and an independent supervisor.

One check holds the display open after the first 1,024 bytes of an
8,294,400-byte Home picture. The independent test process interrupts
the blocked display check at its deadline. It stops and collects only
its own child and checks that the change still needs approval. The
test uses two seconds to exercise this path. The ordinary trial allows
15 seconds. These are lab limits, not proposed TV timeouts.

## Starting the backup login with the TV

[src/start.rs](src/start.rs) adds one line to a stock startup script, or
removes it. It only transforms bytes, so it runs the same in the tests, the
[backup login's lab](../fallback/README.md#start-with-the-tv) and a trial.
[lumo-lab-start](src/bin/lumo-lab-start.rs) applies it to standard input.
It refuses a file that is not a `#!/bin/sh` script, a script that already
mentions Lumo's folder, and a removal when the exact line is not in place.

[lumo-lab-backup](src/bin/lumo-lab-backup.rs) does the whole job on a running
TV. `add` copies the login to the system partition and adds the line.
`remove` takes both away. The partition is writable only during the change.

[src/backup.rs](src/backup.rs) keeps the order safe if the power fails:

1. Adding writes and checks every file before the script mentions it.
2. The script is replaced in one step by a finished copy, so the TV finds
   the old or the new script and never a part of one.
3. Removing changes the script first, then stops the server, then deletes
   the files. A deleted program that still runs would keep the partition
   writable.
4. Files left by an interrupted change are unused. Running `add` or `remove`
   again finishes the job.

It deletes only the files that it added. A removal from inside a backup
login is refused, because it would end that login halfway.

In the running guest adding took 0.25 seconds and removing 0.32. The
partition was then rebuilt on the computer after each of the 1,872 blocks of
512 bytes that the TV wrote. Every state had an undamaged partition and either
the old or the new script, with a complete login whenever the script starts
it. Three of these states also started the TV. Running the command again
completed the two changes that were unfinished.

- **The emulated card has no cache of its own.** A real card can lose
  finished writes when the power fails. This does not cover that.
- **A lost connection can leave the partition writable** until the next
  restart, unless the caller ignores the hangup signal.

## App-owned preferences

An executable rollback can leave the old app unable to read a new
preference format. The [layout trial](src/preferences.rs) uses only
synthetic data in a new, private test directory. The old preference
contains an input number. The new one keeps it and adds a layout
version. The supervisor owns the directory exclusively while it
checks and replaces these files.

Save and sync the old preference and the proposed version separately.
Only switch the active name after checking both copies. The old file
must be available before activation. Reopen the directory as an
independent supervisor and restore the old version with a rename.
Repeat the undo to verify that it is safe after completion.

The host and emulated ARM checks cover the original, backup, prepared
and active states. They refuse changed permissions, redirected files,
an incomplete backup, an independent edit or a second installation.
An unrecognized state is preserved for inspection. This test covers
completed file operations under a single writer. It does not simulate
power loss or migrate actual SmartCast preferences.

## Test format

The signed bytes consist of the exact application prefix in
[src/lib.rs](src/lib.rs), a 32-byte SHA-256 digest of the previous
program, the candidate length as an unsigned four-byte big-endian
integer and the full candidate. The final 64 bytes are an Ed25519
signature over those signed bytes. The prefix fixes the lab version,
model, firmware, group and app. The candidate must contain 1 to
4,194,304 bytes and differ from the previous app. There are no file
paths or commands in the metadata. The verifier emits nothing on
rejection.

### Keeping the two programs separate

The Home screen and its control service occupy different roles. Installing
one at the other's location would leave the wrong program in charge.
The verifier selects the expected `Role` locally. A package signed for
`Home` cannot be used for `Control`, or the other way around, even when
the key and previous bytes agree. Each transfer contains one program.
The byte limit for a new program stays at 4 MiB. The existing control
service can be larger, so the lab accepts up to 24 MiB when checking
that local reference. Only its digest enters the test package.

The public transfer exercise uses the Home role. Both the host and
emulated ARM run five format tests, including cross-role refusal and
the separate size limit on the previous program. Four additional
tests check preference migration and undo. All nine generate their
reference bytes locally and require no stock executables.

The test checks an already selected previous program. It cannot
establish a real TV's identity, administrative access, use of a
particular release key, rejection of obsolete releases or persistence
through power loss. The numbers in the test prefix describe the lab
target. They do not establish approval to install on that model.
