# Installing Lumo TV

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
on the target system. This plan leaves startup, firmware update paths
and the bootloader untouched.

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

## What we tested

Run [`make check-home-rollback`](../home/README.md#rollback-checks) to
repeat the isolated test. The previous app is the open Lumo input
observer. The candidate is the ARMv7 Home build. A test preference
models an app-owned settings migration. Both run under emulated
Cortex-A9 processors. No stock files, physical USB drive, real login
or elevated privileges are used.

| Scenario | FAT32 disk image | Isolated OpenSSH |
| --- | --- | --- |
| Transfer the same application | Byte-for-byte match | Byte-for-byte match |
| Accept after Home, Signal info, Back and Exit, then request rollback | Previous app answered | Previous app answered |
| New app exits before first presentation | Previous app answered | Previous app answered |
| Installer stops after changing the executable, before migrating preferences | Previous app answered | Previous app answered |
| Missing privilege flag, unsupported version, low space, damaged transfer or symlink | Refused | Refused |
| Incomplete or missing backup, or later independent preference change | Restore refused | Restore refused |

All six restorations checked the previous executable and preference
bytes, owner, group and modes. The SSH test used an unprivileged,
disposable account and a pinned temporary host key over local pipes.
FAT32 file copying and SSH transfer were real. Access and compatibility
checks used synthetic inputs. An independent process in the test
resumed a pending transaction. This was a process interruption, not a
power-loss test.

The [stock guest comparison](changes/home.md#stock-firmware-guest)
separately verified app substitution and restoration by the emulator
host. Neither comparison exercises a released TV installer.

## Before release

The test trusts an independent local build. Release verification still
needs a trusted package identity. Other open items include a verified
USB launch method, a supported SSH transfer method on the target, an
independent rollback controller in the running stock guest, preservation
of target filesystem metadata and confirmation of the complete
[phone API](remote.md#lumo-home-control-contract). The project will
publish installation steps only after those paths have been tested.
