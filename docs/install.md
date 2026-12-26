# Installing Lumo TV

**For Lumo's own system read [Beside the original](../base/README.md#beside-the-original).**
It has an installer that works in the emulator. This page is the plan from the time when
Lumo replaced single apps between the stock programs. What it says about
[root access](#keeping-root-access) holds for both.

**Planned for the VIZIO M60-D1. No installer has been released.**
Your TV must already have root access and a working stock installation.
Lumo TV provides no rooting tools, instructions or support. The reference
firmware is SmartCast 11.0.120.1-1, group 215. Other builds are unverified.

Lumo replaces applications in userspace. The TV keeps its firmware,
kernel, drivers and locked bootloader. The planned package includes
Lumo files only. You will not need a firmware download, a dump from
another TV, an emulator or a replacement operating system.

## One package, two ways to deliver it

| Method | Prerequisite | Planned use |
| --- | --- | --- |
| USB | The running TV can read the drive. The owner can start the installer with existing root access. | Copy the package from the drive into private staging on the TV, then verify it before changing an app. The drive can be removed after staging. |
| SSH | The TV already accepts an authenticated SSH connection with the required privileges. | Transfer the same package into staging and invoke the same installer over that connection. No USB drive is needed. |

Root access alone does not imply that SSH is available. An SSH login
alone does not guarantee permission to replace an app. USB storage
provides files, not authorization or automatic execution. A way for an
owner to launch the USB installer without SSH still needs to be verified
on the target system. This plan leaves firmware update paths and the
bootloader untouched. Startup changes are limited to two kinds of added lines.
One starts the [backup login](#keeping-root-access) in the background. The
other lets the [starter](#staying-after-a-restart) run a Lumo program.

## Keeping root access

**Installing Lumo TV must never lock the owner out of root.** Lumo
does not obtain root or explain how to. It keeps the owner's existing
access working and adds one independent way back in. These are
requirements for any installer. The one of [Lumo's base](../base/README.md#beside-the-original)
brings [a login of its own](../base/README.md#two-logins) and only stays after a new login through
it. The other rules have no installer yet. The
[running guest](#usb-delivery-in-the-running-guest) has tested undo and
approval from a fresh root login, and expiry when that login is blocked.

1. **Leave the owner's access alone.** Before changing anything the
   installer records how it was started: the SSH server program, its
   configuration, host and authorized keys, listening port and start-up
   entry, or the owner's other root method. Those files, user accounts
   and shells are protected. Lumo never writes them, stops their
   processes or takes their ports. After activation the installer checks
   they are unchanged. The one exception is a single added line in one
   stock start-up script, described in rule 3. All other bytes of that
   script stay as they were, including the owner's own additions.
2. **Keep the network with the stock software.** SSH depends on Wi-Fi
   or Ethernet. Before an app is replaced, confirm that it does not
   bring up or configure the network. Refuse to replace one that does.
3. **Add a key-only fallback.** Lumo may install its own small SSH
   server for root alongside the owner's. It accepts only the owner's
   existing public key, supplied at install, and never a password. It
   uses its own port and never replaces or reconfigures the owner's
   server. It is started independently of Home and the Lumo manager,
   so a broken app cannot take it down. Its boot start must not block
   or alter normal startup. One [background line](../home/fallback/README.md#start-with-the-tv)
   in a stock start-up script does this in the guest, and removing it
   restores the script exactly. The program and its keys stay on the
   system partition, because every program on the TV can write to `/data`.
4. **Approve only from a fresh root login.** A trial becomes permanent
   only after the owner approves it from a **new** root login. Their own
   SSH server and the backup login both count. If neither works, approval
   cannot arrive. The trial then expires and the independent supervisor
   restores the previous app. An approval through the backup does not
   show that the owner's own server still works.
5. **Undo without Lumo.** Undo and uninstall are fixed commands for a
   root shell, handled by the independent supervisor. They work when
   Home, the Lumo manager or the phone service is broken.

Lumo cannot protect root access from a firmware update or a change
made outside Lumo. The owner keeps the stock update choices.

## Rollback plan

**One app change at a time.** Keep the previous version as an inactive
backup on the TV. The owner should be able to undo the change without
launching Lumo Home, reconnecting the phone or finding the original USB
drive. Only one version of the app runs.

1. **Check before writing.** Confirm the model, firmware, existing access,
   package authenticity, expected app version, available space and
   ability to restore the original. Stop on a mismatch. Keep the original
   working if a transfer ends early.
2. **Save the previous state.** Record the exact program, app-owned
   settings to be migrated, file metadata and any new files. Verify the
   backup locally. Keep other apps, shared settings and pairing records
   outside the transaction.
3. **Try the new version.** Stage locally, record the pending change,
   then activate the app. A separate process must be able to restore it
   if the installer disconnects or the app fails. Startup must remain
   independent of the new app.
4. **Check the result.** Verify that Home appears, the existing Lumo
   Remote controls work, Exit returns to the input and the surrounding
   services respond. Require a bounded trial and explicit acceptance
   before keeping the change. A successful file copy is insufficient.
5. **Undo or retain.** On failure, timeout or an owner-requested undo,
   restore and restart the previous app. Check its response and verify
   the saved settings. Refuse to overwrite a later independent edit or
   apply an incomplete backup. Keep the saved version after acceptance
   for a later rollback.

Rollback depends on a running OS and an independent way to manage
the app. A failed userspace change could still interrupt the UI, SSH
or other services. **Lumo TV does not offer device recovery.**

### Staying after a restart

An approved app has to start with the TV without putting the start at risk.
The [starter](../home/starter/README.md) does this for one program at a time.
One line goes into the stock script directly before the command that starts the
program, and that command stays as it is.

- **One failed start is enough.** The original program then runs again by
  itself and stays until the owner decides. A crash and a hang count at once.
  After a power cut during the start, Lumo gets one second try.
- **The starter can be missing or damaged.** The script then goes on with the
  original program.
- **The owner decides over SSH.** One command allows the next try, and one
  returns to the TV's own program.

It works in the running guest. No installer uses it yet.

## What we tested

Run [`make check-home-rollback`](../home/README.md#rollback-checks) to
repeat the isolated test. The previous app is the open Lumo input
observer. The candidate is the ARMv7 Home build. A test preference
models an app-owned settings migration. Both run under emulated
Cortex-A9 processors. No stock files, physical USB drive, real login
or elevated privileges are used.

| Scenario | FAT32 disk image | Isolated OpenSSH |
| --- | --- | --- |
| Transfer the same signed application | ARM verified it | ARM verified it |
| Different signing key, damaged, appended or truncated package | Refused before backup | Refused before backup |
| Accept after Home, Signal info, Back and Exit, then undo over a separate SSH session | Previous app answered | Previous app answered |
| Stale trial number, wrong app, truncated or extended record, approval or duplicate request | Refused | Refused |
| New app exits before first presentation | Previous app answered | Previous app answered |
| Display stops reading the first picture before approval | Timed out and previous app answered | Timed out and previous app answered |
| Installer stops after changing the executable, before migrating preferences | Previous app answered | Previous app answered |
| Healthy app without timely approval | Previous app answered | Previous app answered |
| Undo stops after restoring the executable, before restoring preferences | Undo resumed once and the previous app answered | Undo resumed once and the previous app answered |
| Missing privilege flag, different model, build or group, low space, symlink, hard link or existing backup | Refused | Refused |
| Incomplete backup or later independent preference change | Acceptance and restore refused | Acceptance and restore refused |

All twelve restorations checked the previous executable and preference
bytes, owner, group and modes. The SSH test used an unprivileged,
disposable account and a pinned temporary host key over local pipes.
FAT32 file copying and SSH transfer were real. Access and compatibility
checks used synthetic inputs. The [package lab](../home/package/README.md)
uses a fresh test key per run. A separate process resumed an interrupted
activation and an interrupted rollback from the on-disk record. The
late-approval case advances the test past its deadline. The blocked
display case waits for a real two-second deadline and verifies that
the guard collected the child before undo. Power loss was outside the
experiment.

### Owner-requested undo

If Home breaks, its own menus may be unreachable. After accepting
the test app and closing Home, the lab opens a separate authenticated
OpenSSH session. The [ARM receiver](../home/package/src/bin/lumo-lab-undo.rs)
can record one undo for the current trial. It cannot choose a file,
run an owner-supplied command or keep a change. The supervisor writes
the role and trial number to a private record before the session
opens. The request must match both. Access comes from the SSH session.

For **each** transfer method, five incorrect requests left the accepted
app alone. The valid request created one record. A duplicate could not
replace it. The independent supervisor checked the record, restored the
previous executable and preference, then received a reply from the
previous ARM app. A second resume did nothing. This test uses local
pipes and a disposable account. The TV has no new SSH command.

Keeping the app needs a separate
[approval from a new login](../home/package/README.md#approval-from-a-new-login).
In both transfer tests the lab opened an SSH connection before the change.
An approval over that connection was refused. A login made after the
change was accepted once, and an earlier undo blocked approval. A
separate lab accepted it through the [backup login](../home/fallback/README.md) too. The
[running guest](#usb-delivery-in-the-running-guest) repeated this with the
stock SSH server.

A separate sandbox assigned the **Control** role, as used by the
[running guest](#usb-delivery-in-the-running-guest), to trial 2. It
held only the receiver and its checks. The same five incorrect
requests, including one addressed to Home, failed. So did a valid
request while other users could enter the lab directory. The valid request
was recorded once and a duplicate could not replace it. Only that
record left the sandbox, where the host compared it byte for byte.
The [running guest](#usb-delivery-in-the-running-guest) then used the
same receiver.

### App settings during rollback

The [layout test](../home/package/README.md#app-owned-preferences)
checks whether the original app could read its settings again after
an interrupted migration. Its simulated layout changes one app-owned
file. A separate supervisor can reopen and undo each completed step,
including a second undo after successful restoration. Both host and
ARM tests preserved unrelated data and refused to overwrite a later
edit. This uses synthetic data under an exclusive writer.

### Returning to the original manager without restarting the guest

The [stock guest comparison](changes/home.md#rollback-in-the-running-guest)
tested a different part of the plan. A separate supervisor temporarily
placed the Lumo API manager at the original program's path while the
underlying system stayed read-only. Only one manager ran at a time.
Removing the temporary mount restored the original file. The controller
started that manager and verified its power readback before the guest shut
down. Settings also opened and closed. This worked after an intentional
failure to start Home, after a normal Home session and after a
display stall that left the API responsive.

In another run the guest received a signed **Control** package and
a separately supplied test public key. The ARM supervisor refused a
truncated copy before touching the service. It verified the full
package against the installed program, wrote and checked the staged
executable and ran the same Home test. Seven frames matched. After
undo it compared the original manager byte for byte and removed the
staged executable. The test fixture delivered these files directly
to the disconnected guest. The FAT32 and SSH trials above delivered
the **Home** package in a separate lab.

### USB delivery in the running guest

Preloading a file skips USB detection, mounting and transfer. To check
those steps, start the stock interface with the drive detached. Put
only the signed **Control** package on a read-only virtual FAT32 drive.
Keep the test public key and supervisor in the guest separately. Attach
the drive after the UI starts. The guest must read the package through
its own mounted filesystem before the original manager stops.

| Check | Result |
| --- | --- |
| Read the package with the original manager running | The verifier read 402,264 bytes from the virtual drive, rejected a shortened copy and accepted the complete package. No app changed. |
| Repeat and temporarily activate Lumo | The guest verified the package, staged the program and answered nine accepted presses. Seven Home frames matched. The supervisor restored the original manager and removed the staged file. |
| Repeat with a synthetic layout preference | The supervisor prepared both versions before stopping the original manager. It checked the migrated preference after Home closed, restored the original before restarting the manager and repeated the undo. An unrelated file was unchanged. |
| Request undo after closing Home | The supervisor rejected a request from an earlier trial. It accepted the current request and restored the original manager and preference. |
| Leave the same trial unanswered | The stale request failed again. The supervisor started undo after five nominal guest seconds. The original manager and preference returned. |
| Let the public receiver decide | The supervisor wrote the Control role and trial number to a private directory and ran the [ARM receiver](../home/package/src/bin/lumo-lab-undo.rs) once per request. The receiver refused a stale trial and a request addressed to Home, recorded the current request once and refused a duplicate. The supervisor acted only on that record. The original manager and preference returned, matching the run in which the supervisor read requests itself. |
| Undo over a fresh root SSH login | The stock SSH server accepted the owner's key and refused another one. The receiver recorded the current request once. The original manager returned with its own pairing record and other saved data unchanged. |
| Block the owner's SSH login during a trial | No request could arrive. The trial expired and the original manager returned. The owner's next login worked. |
| Approve a trial over SSH | A connection from before the change was refused, and a new login was accepted once. Lumo stayed in place after the deadline that restores the original. The owner then undid it from another login. |
| Use the backup login while the owner's own login is blocked | The [backup server](../home/fallback/README.md) let the owner in with the same key, with the stock account file unchanged. It carried an approval and an undo. The original manager and the owner's own login returned. |
| Start the backup login with the TV | One [added line](../home/fallback/README.md#start-with-the-tv) in a stock startup script started it 1.69 seconds after the kernel, and the owner logged in. The screens and all 26 service states matched an unchanged boot, also with the server missing or cut in half. |
| Add and remove the backup login on the running TV | [One command](../home/package/README.md#starting-the-backup-login-with-the-tv) added it in 0.25 guest seconds. The TV started it at the next boot and the owner logged in. The command refused a removal from inside that login, then removed it in 0.32 seconds and restored every file. The owner's own startup line ran in all six boots. |
| Cut the power during that change | The partition was rebuilt after each of 1,872 blocks of 512 bytes that the TV wrote. Every state had an undamaged partition with the old or the new startup script. Three of these states also started the TV. |
| Start Lumo's manager with the TV | One [added line](../home/starter/README.md#in-the-running-guest) let the starter run it at two starts in a row. It reported success 12 seconds after its start both times. Without the line and the files, every file on the system partition was the original one. |
| Let that start fail | After a manager that ended at once and one that hung, the original manager ran again without any help. That took 1.1 seconds after the crash and 33 seconds after the hang. |
| Cut the power during that start | Lumo's manager started once more and confirmed. After two power cuts in a row the original manager ran and stayed. |

Each run recorded 28 to 32 reads and zero writes to the drive. The original
Settings panel returned to HDMI-1. The emulator host checked the whole
disk after each run. The manager did not consume the test preference.
The administrator in the three tests before the SSH rows used a private
emulator console. The SSH logins crossed that console too because the
guest has no network. Every test used a supervisor already in place. The
drive supplied data only. No change was kept after a trial. The
emulated card has no cache of its own, so a power cut on a real card needs
more care. Starting an installer on an owner's TV and keeping an approved app
there still require independent verification.

## Before release

The test key is discarded after each run. A release still needs a
trusted distribution path for its public key, version policy and a
plan for replacing that key. The same source also has to give the same
program for everyone. Today the path of the builder's folder is still in
the Rust programs. Other open items include a verified
USB launch method, a supported SSH transfer method on the target,
rollback of an installed application with its filesystem metadata
and confirmation of the complete
[phone API](remote.md#lumo-home-control-contract). The project will
publish installation steps only after those paths have been tested.
