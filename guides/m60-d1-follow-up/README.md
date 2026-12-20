# Vizio M60-D1 • SmartCast idle CPU, viewing recognition and reporting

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
cp -R guides/m60-d1-follow-up/. "$work/" && cd "$work" || exit 1
sha256sum -c SHA256SUMS || exit 1
```

**Rooted M60-D1 running stock 11.0.120.1-1 only.** I used HDMI-1 at 1080p
and 120 Hz with no app playing. My [previous storage workaround](../m60-d1/README.md) was already
installed. If you only want to measure CPU, run the first section and stop.
For the SmartCast fixes alone, go from the first section to section 5.

## 1. Measure first

Use Python 3.11
or newer and an existing SSH alias for a root shell on your own TV. Check
the full model and version on the TV. Replace `my-tv` with your alias.
Run all examples on the PC from the private copy.

```sh
umask 077
TV=my-tv
ssh -T "$TV" 'id; grep " /system " /proc/mounts; df -k /system'
python3 tv.py "$TV" measure
```

Let the TV settle for at least three minutes first. Keep the same input for
the whole minute. The check reads the running manager hash, process start
time and CPU counters. Whole-TV busy time excludes idle and I/O wait.
The manager's share uses its user and system ticks divided by all four
cores' ticks. One fully occupied core would be about 25% of the TV.

| SmartCast version | Sample | Manager, all cores | Manager, one core | Whole TV busy |
| --- | ---: | ---: | ---: | ---: |
| Original manager | 120.45 s | 1.913% | 7.58% | 4.287% |
| Cloud fix | 120.44 s | 0.950% | 3.77% | 1.841% |
| Cloud and WebSocket fixes | 120.43 s | 0.451% | 1.79% | 1.463% |

That is a **76.4% drop for the manager**. A separate minute also measured
0.45% for the manager. Other jobs varied. The first sample was hours into
a boot, the other two started just over 3½ minutes after their respective
reboots. Panel state after reboot was unconfirmed. I saw higher CPU during
startup. The measurements don't establish a RAM improvement for SmartCast.

### Before making a change

* A bad system edit or power loss can stop the TV from booting. Have stable
  power, an independent PC display and a recovery method you have verified
  before changing anything. These rollback steps **require a working shell**.
  They cannot recover a no-boot TV.
* My `/system` was ext4, mounted read-only from
  `/dev/block/platform/sigma-sdhci.0/by-name/system`. Stop if that differs,
  an update is pending, an app is active or any check fails. Never force a
  version mismatch or run a later command after an error.
* Run one command at a time. `backup` reads only the listed files and checks
  each SHA-256 on the PC. Keep `stock/` and `managers/` private. Keep another
  copy of the verified originals off the TV. These are also needed to undo
  the work. Never share the working directory.
* The system file installers check versions, stage separate files and return `/system` to
  read-only. They never reboot. After a failed transfer, check the mount and
  the live files before taking further action. If the mount is writable or
  a staging file remains, stop. Don't reboot or delete the recovery copy.
* At each reboot use the normal **Reboot TV** menu action. Confirm uptime
  reset, HDMI-1, paired remote response and the privacy settings you started
  with. My Viewing Data and Ad Replacement were off and Limited Ad Tracking
  was on. Recheck `grep " /system " /proc/mounts` on the TV after each edit.

## 2. Remove the standalone Inscape ACR worker

**This step has a specific starting point.** I had already applied the first
guide's Netflix and dynamic ad insertion removals, update controls and
storage workaround. Those edits affect files checked here. The original
SmartCast manager must still be installed. Skip this section if your files
differ. Check that no ACR package, demo image, mount or pending manifest
entry is present. Keep the local manifest private.

With Viewing Data already off, the worker and its restart monitor still
held 4,584 KiB (4.48 MiB) of private memory. `acr/change.py` removes only
the worker and `acrctl`, takes out the launch entry, mount and fallback
block, service entry and type mapping, and leaves two executable scripts
that exit successfully. The TV interface calls both monitor paths. Keep the
rest of `/system/bin/acr` including the certificate and shared libraries.
SmartCast still loads code there. Keep `COG_ACR_PATH` and `sym_reader`.

```sh
python3 tv.py "$TV" backup acr
python3 tv.py "$TV" acr before
python3 tv.py "$TV" acr stop
```

The last command checks the two process identities before asking the
monitor to exit, then checks the worker again before stopping it if needed.
Wait at least four minutes. Check HDMI-1 and the paired remote. If either
process returned or another service restarted, stop here.

```sh
python3 tv.py "$TV" acr check
python3 tv.py "$TV" acr install
python3 tv.py "$TV" acr verify
```

Expect six edited files, two absent executables and 16 retained files. Reboot
normally, wait for startup and run `acr verify` again. The installation on
my TV freed 32 KiB on the system partition. This confirms removal of
the standalone worker and monitor. Other software can still collect data.

**Undo** any later SmartCast edits first. Run `python3 tv.py "$TV" acr verify`,
then `python3 tv.py "$TV" acr restore`. The helper verifies the eight originals
and restores the programs before the launch scripts. Reboot normally and run
`python3 tv.py "$TV" acr restored` to check the worker and monitor.

## 3. Stop Vizio remote logging

The cached logging option was already off. Five processes still held 3,148
KiB (3.07 MiB) of private memory in my sample. I saw no evidence of an upload.
This change leaves local logging and the remote client's binary in place.

```sh
python3 tv.py "$TV" backup logging
ssh -T "$TV" '/bin/stop S3LoggingClient'
```

Wait a minute. Check the TV and remote. If you want to undo just that stop,
run `ssh -T "$TV" '/bin/start S3LoggingClient'` with the original launcher.

```sh
python3 tv.py "$TV" logging check
python3 tv.py "$TV" logging install
python3 tv.py "$TV" logging verify
```

Only `/system/bin/StartS3LoggingClient.sh` changes. It asks the service
manager to keep the client stopped when the apps mount. Verify checks that
the remote client is absent and the local `logdwrapper` is running. Repeat
`logging verify` after a normal reboot. No logs are read or deleted.

**Undo** with `python3 tv.py "$TV" logging restore`, then
`ssh -T "$TV" '/bin/start S3LoggingClient'`. Check normal service startup.

## 4. Opt out of Google Cast usage and crash reporting

```sh
python3 tv.py "$TV" cast show
```

Record the effective choice. Mine was true. If yours is already false,
leave it alone. Otherwise, to opt out, run each command separately.

```sh
python3 tv.py "$TV" cast off
python3 tv.py "$TV" cast verify
```

The helper uses Cast's local settings service from the TV, changes only
`opt_in.stats` and checks both the active value and the saved preference.
It keeps the uploader installed. In an isolated test with reporting off,
the worker discarded a dummy report. No real report was submitted in that
test. Neither reporting change showed a measurable CPU benefit.

**Undo** only if the original choice was true and you want reporting enabled
again. `python3 tv.py "$TV" cast restore-on` refuses a missing or nonempty
queue file. This restores the effective choice. It can make a previously
implicit setting explicit. Verify with `cast show`.

## 5. Build the SmartCast fixes on the PC

I changed two waits in `/system/bin/scpl/bin/manage`. The cloud queue now
sleeps on its existing condition and wakes on work or shutdown. The
WebSocket loop waits for socket activity or an empty-to-nonempty queue
signal through a pipe. A one-second recheck bounds delays after a missed
signal. If pipe setup fails, the listener falls back to the original
polling interval. A corrected branch also keeps the connected, empty queue
out of the stale-message discard path.

You need Bubblewrap (`bwrap`), `/usr/bin/qemu-arm-static`, a working Linux
user namespace and a compatible ARMv7 cross compiler. I used the compiler
in `toolchain-binary/bin` from this
[MediaTek toolchain snapshot](https://github.com/unitedcolorsofg/vizio_oss-toolchain/tree/e0d306a97f73e84cc868d10221837b8a6ebe4ff5).
Only the compiler comes from that older release. Keep the toolchain tree
intact. Set `CC` to your compiler's path. Use the TV's own runtime files.

```sh
python3 smartcast/build.py --list
python3 tv.py "$TV" backup smartcast
CC=/path/to/toolchain-binary/bin/armv7a-mediatek451_001_vfp-linux-gnueabi-gcc
python3 smartcast/build.py --compiler "$CC"
```

The builder checks all 23 inputs and uses the TV's Python 2.7 runtime under
QEMU without network access. It tests event delivery, shutdown and the
WebSocket queue guard before writing either version. Both outputs must
have 18,657,992 bytes. The native code, file length and module offsets stay
unchanged. No extra service is installed on the TV.

| PC file | Expected SHA-256 |
| --- | --- |
| `stock/system/bin/scpl/bin/manage` | `98834e559d24ef49de0ab532481523abd3a85a060a95bad6921a7d3716bfa414` |
| `managers/manager-cloud` | `48637792e4b7369cd9789c30466830d8e34de1bc238d84c67619d78a4f9c9daa` |
| `managers/manager-both` | `8b31c5f1d09b1b5f319081a22ff9d1f76437593c572b99408cae14c5abf764e9` |

### Install one version at a time

Keep both builds and the original. The preflight requires over 35,000 KiB
free on `/system`. The helper checks the running process and disk, keeps a
link to the old executable, and compares every byte after the rename.
Leave the running manager alone.

```sh
STEP=cloud
python3 tv.py "$TV" manager "$STEP" check
python3 tv.py "$TV" manager "$STEP" install
python3 tv.py "$TV" manager "$STEP" pending
```

At `pending` the previous manager should still be running and the new
file should be on disk. **Before reboot only**, if you need to back out,
use `python3 tv.py "$TV" manager "$STEP" cancel` while that old process
is still running.

Otherwise reboot normally, confirm input and remote response and wait
at least three minutes before measuring.

```sh
python3 tv.py "$TV" manager "$STEP" loaded
python3 tv.py "$TV" measure
```

Only after those checks pass, release the inactive link and verify again.

```sh
python3 tv.py "$TV" manager "$STEP" finish
python3 tv.py "$TV" manager "$STEP" verified
```

Now set `STEP=websocket` and repeat **from the check command** through
`verified`, including a second normal reboot. After each reboot repeat
`acr verify`, `logging verify` and `cast verify` for the steps you applied.

**Undo after a completed install** using the same check, install, pending,
reboot, loaded, measure, finish and verified sequence. From both fixes use
`STEP=undo-websocket` first. From cloud only use `STEP=undo-cloud`. Each
step needs its own reboot. If a new version cannot reach `loaded`, retain
the prior link and use your recovery plan.

## What I verified

The physical TV returned to HDMI-1 and answered the paired remote after
both SmartCast reboots. The privacy settings and reporting changes held.
The same 22 observed processes kept their start times across two checks
about 6½ minutes apart on the final boot. I haven't verified streaming,
standby or physical button navigation with the complete set installed.

The public helpers are adaptations of my install steps. I rebuilt both
manager files and the six ACR edits byte for byte. I tested the helpers
and rollback paths offline with the release's ARM shell, disposable files,
host utilities and simulated services and mounts. I left the changes installed on
the physical TV. This guide includes source, public file checksums and
instructions. Use your own originals for restoration.
