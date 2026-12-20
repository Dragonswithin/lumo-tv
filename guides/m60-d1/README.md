# Vizio M60-D1 on 11.0.120.1-1

> **December 16, 2026 · earlier procedure.** This covers an older state of one TV.
> The [December 20 changes](../../docs/reproduce.md) are independent.
> Start with the offline comparison. The optional administration steps
> below require existing owner access. Some remove files permanently.
> No physical recovery from a failed boot has been verified.

From the repository root on Linux, make a private working copy first.
Keep the resulting directory and any device files outside Git.

```sh
umask 077
work=$(mktemp -d /var/tmp/lumo-m60.XXXXXXXX) || exit 1
cp -R guides/m60-d1/. "$work/" && cd "$work" || exit 1
sha256sum -c SHA256SUMS || exit 1
```

I tested these changes on a rooted M60-D1 running the stock OS. The storage workaround is independent. Start there if you just want the CPU improvement. The remaining sections reproduce my optional changes in their tested order.

## Before touching the TV

* Confirm the model and **full firmware version** in System Information. Have a working root shell, an independent screen for the PC and a recovery plan before changing system files. Leave the boot path alone. A bad edit or power loss can prevent boot. A normal reboot interrupts video. Never use Factory Reset for these steps.
* My `/system` was ext4 on `/dev/block/platform/sigma-sdhci.0/by-name/system`, normally mounted read-only. Stop if the layout, permissions, expected files or hashes differ. I used HDMI-1 with no app active and no queued update. Keep power stable.
* These PC examples use a POSIX shell, Python 3.9 or newer and an existing SSH alias with root access. Set `TV` to your own alias. The helper builds files from your copies. Keep your work directory private. Never upload the originals, generated files, app data or credentials.
* Read the short scripts first. Run only one change at a time. After each, sync, check that `/system` is read-only, reboot normally and verify the input and remote before continuing.

```sh
TV=my-tv
umask 077
mkdir stock
ssh -T "$TV" 'id; grep " /system " /proc/mounts; df /system'
```

The commands above and in the storage section run **on the PC**. On shells that need the TV libraries, prefix the remote command with `export LD_LIBRARY_PATH=/system/lib;`. Use a private backup on the PC for every file you change, including original permissions and symlinks. Do not edit files in place on the TV.

## 1. Reclaim a CPU core on HDMI

On this build, `/system/bin/vizios/storaged` runs per-app storage helpers. A cleanup thread immediately retried a failed `wait4` when it had no children. The workaround sleeps 100 ms only on `ECHILD`. It preserves the existing blocking wait and successful cleanup path. A very short-lived helper can wait until the next check for cleanup. Leave the service and both launchers running.

**Measure before installing.** Leave HDMI-1 idle for the full minute. If the service is already quiet, skip this change.

```sh
ssh -T "$TV" '/bin/sh -s' < measure.sh
ssh -T "$TV" '/bin/sh -s check' < storage.sh
ssh -T "$TV" 'cat /system/bin/vizios/storaged' > stock/storaged
python3 prepare.py storage
```

Expect `Original executable on disk.` The Python builder checks the exact input SHA-256 and output SHA-256. It changes 44 bytes in a 1,929,956-byte file. The ARM assembly is in `idle.S`. The hashes below are for the original and the 100 ms version, in that order.

```text
451843bc7f0b0e2de679833663ab8fcda33a267c8d4f98c2df3c19dde0bbd4e5
ef6d8de69a639f211200dc8d4622b4167eda8e727623599a1c69a6abde60deab
```

**Install.** Run one line at a time and stop on any error. Leave at least 3 MiB free on both `/tmp` and `/system`. The upload goes to a new root-only directory. The installer verifies the launchers, file permissions and checksums, keeps the original by hard link, and uses a same-directory rename. It does not reboot or stop the daemon.

```sh
ssh -T "$TV" 'umask 077; mkdir /tmp/m60-stage && cat > /tmp/m60-stage/storaged' < prepared/storage/storaged
ssh -T "$TV" '/bin/sh -s install' < storage.sh
ssh -T "$TV" '/bin/sh -s check' < storage.sh
ssh -T "$TV" 'cat /system/bin/vizios/storaged' > readback.storaged
cmp prepared/storage/storaged readback.storaged
```

Expect `System read-only.` and a verified backup. A successful `cmp` is silent. Reboot once through the TV's **Reboot TV** menu action. On HDMI-1 repeat the two check commands below. The first checks disk, the second measures the running executable and prints its SHA-1. The new running SHA-1 is `c04274e22d4be94e6f95d3eccd89bb67f6af3ac5`.

```sh
ssh -T "$TV" '/bin/sh -s check' < storage.sh
ssh -T "$TV" '/bin/sh -s' < measure.sh
```

| HDMI-1, 1080p at 120 Hz | Storage CPU relative to one core | Whole TV, all four cores |
| --- | ---: | ---: |
| Immediately before, 20.08 s | 99.95% | 29.21% |
| After reboot, 60.22 s | 0.017% | 4.17% |
| Second check, 60.22 s | 0.017% | 3.85% |

Each post-boot minute counted 0.01 CPU seconds for the daemon. A separate 60.71 s measurement before the change counted 60.69 CPU seconds in the busy thread alone. These numbers compare just the storage change, with the other changes already in place. Other inputs and running apps will give different totals.

In separate ARM Linux tests, both builds wrote and read the same test value and returned it to a second client after an explicit disconnect. The test used an isolated Vizio SDK client with a substitute UI notification callback. The physical TV checks covered the running process, HDMI signal and paired remote.

**Undo the storage change.** Keep `/system/bin/vizios/.storaged-original-11.0.120.1-1` intact. Run the restore command below, check for a read-only mount, then reboot normally. Repeat the measurement and compare the restored file with `stock/storaged`. The original running SHA-1 is `d1edbef5f24f2898ce38f53a0b3c3a68e7a2cd3f`.

```sh
ssh -T "$TV" '/bin/sh -s restore' < storage.sh
```

## Optional changes to local apps and updates

These are manual procedures. The builder only generates replacement files. You can do the storage section alone. If reproducing all four changes, my original order was Netflix, ad insertion, update controls, storage. The update boot script here expects the earlier ad insertion edit.

### Replacing system files safely

Before each section, save the original files and directories on your PC. Use a file-transfer method that preserves modes and links. Check the backup against the originals before deleting anything. For a mounted app, save both the downloaded package and the underlying fallback after unmounting it.

For each prepared file, use a new temporary filename in the destination directory, for example `ApplicationList.xml.new`. Copy as root, set owner and group 0:0 and the indicated mode, and read it back to the PC for a byte comparison with `cmp`. Rename the verified file over its destination with `mv`. Check the final path too. Keep originals available off the TV.

For system changes I used these commands in the **root TV shell**. Keep the writable interval short. If any operation fails, restore the affected files and return the partition to read-only before rebooting.

```sh
export LD_LIBRARY_PATH=/system/lib
S=/dev/block/platform/sigma-sdhci.0/by-name/system
/bin/mount -o remount,rw -t ext4 "$S" /system
grep ' /system ' /proc/mounts
# Perform the specific file changes for one section here.
/bin/sync
/bin/mount -o remount,ro -t ext4 "$S" /system
grep ' /system ' /proc/mounts
```

### 2. Remove local Netflix

The program occupied 20,784 KiB on the system partition. Its background process had 73.23 MiB of private memory in one HDMI sample.

1. On the PC, save the launcher and build the replacement.

   ```sh
   ssh -T "$TV" 'cat /system/misc/ApplicationList.xml' > stock/ApplicationList.xml
   python3 prepare.py netflix
   ```

2. Back up `/system/bin/netflix`, the launcher and the `/system/etc/netflix` symlink itself. Its target on this release is `/protected/netflix`. The generated XML removes only the top-level `netflix` application with index 6. It keeps all other IDs, including nested entries.
3. While on HDMI, locate `GIBBON_MAIN` via `/proc/[0-9]*/comm`. If running, verify its current executable with `readlink /proc/PID/exe` and its start time in field 22 of `/proc/PID/stat`. Only after confirming the same Netflix process under `/system/bin/netflix/`, send it `kill -TERM PID`. Use its actual numeric PID. Verify it stays closed and the remote works.
4. Install `prepared/netflix/ApplicationList.xml` at `/system/misc/ApplicationList.xml`, mode 0644. Remove the verified symlink itself and the dedicated `/system/bin/netflix` directory. Sync and return the system to read-only.
5. **Optional, irreversible sign-out and local data deletion.** I also cleared the dedicated `/data/tv/netflix`, `/data/netflix` and `/protected/netflix` directories. Check for symlinks, hard links and mounts first. Leave shared directories untouched. This may permanently remove device-specific provisioning. A program backup cannot restore those records. Skip this step if you may want them back.
6. Reboot normally. I verified 18 top-level launcher records, no Netflix process and no installed Netflix files. The TV can recreate empty data directories.

To undo program removal, restore the program directory and symlink from your private backup and the original launcher last. Preserve any later launcher edits.

### 3. Remove the local dynamic ad insertion service (DAI)

This removed the worker and monitor, which used about 1.62% of total CPU on HDMI, and freed 9,624 KiB on the system partition. The separate viewing recognition service and ads inside streaming content are outside this change.

Save these three originals on the PC and generate the replacements.

```sh
ssh -T "$TV" 'cat /system/bin/dcp_sys.sh' > stock/dcp_sys.sh
ssh -T "$TV" 'cat /system/bin/vzservices/bin/config.json' > stock/config.json
ssh -T "$TV" 'cat /system/misc/vizio_typename_default.conf' > stock/vizio_typename_default.conf
python3 prepare.py dai
```

1. Save `/data/apps/dai`, including the version file, image and relative `CURRENT` link. Check `/proc/mounts`. On this build the app image was mounted over `/system/bin/dai`. There was no extra DAI image in `/data/Demo/apps`. Leave that shared directory in place.
2. Verify the monitor and worker with `/var/run/monitordai.pid`, `/var/run/inscape_dai.pid`, their current `/proc/PID/comm`, command lines, executable paths and start times. Send TERM to the confirmed `monitor_dai.sh` process first and then to `inscape_dai` only if still running. Never signal from a stale PID file. Verify both remain gone, HDMI and remote work, and the `dai_wm_capture_dev` reference count in `/proc/modules` is zero.
3. When the exact mount is idle, use `umount /system/bin/dai`. Confirm the mount is gone. Back up the now-visible fallback and all files listed below. Check that no other process maps the three libraries or holds the device.
4. Install the three files from `prepared/dai/` at their original paths. Use 0755 for `dcp_sys.sh` and `config.json`, 0644 for the type file. The builder removes the DAI driver load, package mount and fallback block, the single DAI service object and the DAI type mapping. It preserves `sym_reader`, the Vizio SDK and the other 11 service entries.
5. Remove only these dedicated items after checking their backups.

   ```text
   /system/bin/dai/                    (unmounted fallback)
   /system/bin/start_dai.sh
   /system/bin/stop_dai.sh
   /system/bin/monitor_dai.sh
   /system/bin/insmod_dai.sh
   /system/bin/rmmod_dai.sh
   /system/bin/testdai
   /system/bin/drivers/dai_wm_capture_dev.ko
   /system/lib/libTVISAdDecision.so
   /system/lib/libTVISWmReader.so
   /system/lib/libdaiextapi.so
   /system/misc/dai_config_register.xml
   /data/apps/dai/
   ```

6. Sync, restore read-only and reboot normally. Verify the monitor and worker stay absent and no DAI mount or driver appears in `/proc/mounts` or `/proc/modules`. I removed the cached DAI manifest record after setting the two app flags below.

To undo, restore the downloaded package with its original link, modes and ownership, then restore the fallback, helpers, libraries, driver and registrations. Restore the boot script last. Preserve any later update hook if keeping it. Restore only the DAI record in a newer manifest.

### 4. Set local update controls

The TV remained online. The flags and five loopback mappings survived reboot. The USB updater and recovery checks were left unchanged. These controls cover the identified paths in this firmware. Other endpoints and remotely served content can still change. Plan to review security updates manually.

1. In the TV shell confirm `/data/tv/save` exists and both flag names are unused. Create two empty root-owned files, mode 0600.

   ```sh
   (umask 077; set -C; : > /data/tv/save/NO_DLM)
   (umask 077; set -C; : > /data/tv/save/NO_CHECK4UPDATE)
   ```

2. If DAI was removed and there is still an `APPS.DAI` entry, copy the current manifest to the PC. Remove only that key and compare all other records before replacing the file. The local inventory is private.

   ```sh
   ssh -T "$TV" 'cat /data/apps/manifest.json' > stock/manifest.json
   python3 prepare.py manifest
   ```

   Install `prepared/manifest/manifest.json` at the same path with mode 0600, using a verified same-directory rename. Skip the replacement if the record is already absent.

3. Verify `/system/etc/hosts` points at `/tmp/hosts`, that the DHCP exit hook is absent and that the live boot script still matches the one installed in section 3. On the PC run the following.

   ```sh
   ssh -T "$TV" 'cat /system/bin/dcp_sys.sh' > current-dcp.sh
   cmp prepared/dai/dcp_sys.sh current-dcp.sh
   python3 prepare.py updates
   ```

4. Install `prepared/updates/dhcpcd.exit-hook` at `/system/etc/dhcpcd/dhcpcd.exit-hook` with mode 0644. Install `prepared/updates/dcp_sys.sh` at `/system/bin/dcp_sys.sh` with mode 0755. It invokes the hook before the standalone apps start. The DHCP client also calls it when it rewrites the hosts file. The hook adds the normal and trailing-dot spellings for these five names to both IPv4 and IPv6 loopback.

   ```text
   lbr.updatelogic.com
   uws.updatelogic.com
   extdev.updatelogic.com
   tools.google.com
   home-omaha-stub-server.sandbox.google.com
   ```

5. Sync, return the system to read-only and reboot normally. Check both flags and the ten address lines in `/tmp/hosts`. On my TV, resolver tests returned only loopback addresses or no IPv6 address. I left the shared SmartCast web app hosts alone.

To undo only these controls, restore the pre-hook boot script, remove the added DHCP hook and the two flags you created, sync and reboot. Check the rebuilt hosts file. Preserve independent app removals.
