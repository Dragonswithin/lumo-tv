# Reproduce the M60-D1 changes

Run `make test-home` for the [automated Home checks](../home/README.md)
or `make check-home-rollback` for the [delivery and rollback test](install.md).
See [the results](changes/home.md) for how the ARM build and guest
were compared and what requires private software.

To try the underlying input manager, use the [manager demo and
tests](../manager/README.md). The [comparison record](changes/manager.md)
explains the selection, launch and idle checks. For a paired TV,
`make manager-status` repeats the read-only PC comparison without
putting an executable on the TV. The [temporary TV test](changes/manager.md#physical-observer-trial)
has already been reversed. The older file changes below are independent
of that build.

These results come from one VIZIO M60-D1, group 215, running SmartCast
**11.0.120.1-1**. We kept the existing OS and locked bootloader.
The comparison below runs on a PC. It needs no TV, login or firmware.
If you have your own matching files, you can also [rebuild both
edits](#rebuild-one-file-on-a-pc) without connecting to a TV.

## Start here

Use Git, Python 3.11 or later and Make on Linux. No extra Python packages
are required. Run as a regular user.

```sh
git clone https://github.com/Dragonswithin/lumo-tv.git
cd lumo-tv
make reproduce
make review-candidates
make test
```

Without Make, run `python3 -sB tools/m60_results.py` for the same
report. [All direct commands](build.md) are available separately.
The report reads [redacted TV observations](../examples/m60-tv.json),
the [follow-up](../examples/m60-tv-followup.json),
[PC command measurements](../examples/m60-tv-controller.json),
the [camera pair](../examples/m60-tv-menu-pair.json) and
[emulator timing samples](../examples/settings.csv). It does
not boot a guest, send keys or write anything to a TV.

`make review-candidates` is a separate comparison of the
[remaining proposals](changes/next.md). It recomputes CPU time,
switches and guest opening delays. The [measurement guide](changes/observations.md)
explains how to reproduce the idle, Exit and Back CPU readings on a
matching TV. The physical rows and guest rows are reported separately.

| What we wanted to fix | What changed | What we observed |
| --- | --- | --- |
| Settings slid in through five positions | Four timing bytes in one Settings resource went from 5 to 1. Other animations stayed as they were. | After a restart, the panel appeared at full width in 3/3 recordings. Exit, Back and Exit each restored HDMI-5. |
| Exit got a successful reply but left Settings open | The paired remote now sends one native 4/3 keypress. Back stays 4/0. Screen wake stays separate. | With the previous 9/0 command, the menu stayed open twice. With 4/3, the menu closed and the HDMI picture returned. |
| The storage launcher created a sleep process about every five seconds | Keep the first delay, then wait for the daemon. Keep the liveness check if the wait ends early. The daemon itself is unchanged. | On HDMI-5, two matched 15-second samples saw four distinct sleep processes before and zero after. Each sample had one launcher and one daemon. |
| Each new terminal command started a client and opened a connection | Keep the PC client ready with `lumo-cli remote`. | Menu completed in 26.5 ms connected and 164.7 ms fresh. A separate camera pair showed Settings past halfway at 120–168 ms connected and 404–457 ms fresh. |
| Most status time went into the TV information page | Read four signal fields and check the selected input again. | Fresh status took 305 ms versus 1,243 ms on the full page. All six returned fields agreed across 12 calls. |

### Read the numbers correctly

- **TV camera.** The first recordings were taken after the Settings
  file changed but before the restart. They still showed a five-step
  slide over 200, 233 and 200 ms from first movement to rest. After
  restart, five strips across the panel all crossed halfway in the
  same frame on each opening. At about 30 fps, movement within a
  frame is unresolved. See the [animation checks](changes/settings.md#camera-check-on-hdmi-5).
- **Timed physical opening.** A [separate static picture](changes/observations.md#opening-delay)
  and paired clock readings put the first sample past halfway at
  573–630 ms from the start of the PC command. Recompute it with
  `python3 -sB tools/m60_latency.py examples/m60-tv-menu.json`.
  This is one opening. There is no paired original on the TV.
  Open the [offline viewer](changes/menu-timing.html) locally
  to inspect the scores on either side of the transition.
- **Fresh and connected clients.** Run `python3 -sB tools/m60_menu_pair.py`
  or open the [interactive comparison](changes/menu-comparison.html)
  locally. In the [one complete pair](changes/observations.md#fresh-and-connected-menu),
  the connected client reached the threshold 203–370 ms sooner when
  allowing for the time between frames. Both used the same Settings
  file. Both restored the test card after Exit.
- **Emulator.** HDMI-1 repeat openings took 1,995, 1,852 and 1,811 ms
  with the original transition and 1,109, 1,077 and 1,035 ms with
  one step. Excluding the first opening, the medians were **1,852 and
  1,077 ms**. That is 775 ms or **41.8%** less in this emulator run.
  HDMI-5 had a separate [preview issue](hdmi.md#why-the-hdmi-5-preview-went-black).
- **TV storage.** The six readings in each interval went from six with
  a sleep child to zero. The launcher accumulated six ticks of CPU
  from exited children before and zero after. The samples are too
  short to estimate sustained CPU savings. The earlier
  [100 ms daemon fix](#earlier-work-in-order) solves a different problem.

## Rebuild one file on a PC

Use an unmodified copy from this exact release obtained through your
own existing access or backup. Do not upload your originals or outputs.
Use a fresh private folder **outside the Git checkout**. The paths
below assume your files are in `$HOME/m60-originals`. Set `src` to
your actual directory. Each command works independently of the other
change. The tool rejects any unknown size or SHA-256, symlinks in
place of files, non-regular inputs and any existing output.

```sh
umask 077
src="$HOME/m60-originals"
out=$(mktemp -d /var/tmp/lumo-m60.XXXXXXXX) || exit 1
```

### 1. Settings

The TV file is `/system/res/sysapp/AHomeBackgroundH.bin`. It is 608
bytes. Only offsets 32, 44, 148 and 292 change, counting from zero.

```sh
python3 -sB tools/m60_files.py prepare settings "$src/AHomeBackgroundH.bin" "$out/AHomeBackgroundH.bin"
python3 -sB tools/m60_files.py check settings changed "$out/AHomeBackgroundH.bin"
```

Expect **4 changed bytes** and SHA-256
`e583d3d41f189949a7ee07137db25199eb26b6d53005ff8e50eddcc7aec9b038`.

### 2. Storage supervisor

The TV file is `/system/bin/vizios/storaged-launcher.sh`. It is 515
bytes. A 77-byte region at offset 362 changes the wait loop.
Leave `storaged`, `StartStoraged.sh` and the SmartCast manager alone.

```sh
python3 -sB tools/m60_files.py prepare storage "$src/storaged-launcher.sh" "$out/storaged-launcher.sh"
python3 -sB tools/m60_files.py check storage changed "$out/storaged-launcher.sh"
```

Expect **55 changed byte positions** and SHA-256
`795f3afe3c3cf99a699b07a55bb23238c8146a5e85111a57177c82847c9511dd`.

The [builder](../tools/m60_files.py) verifies the entire input and
output and reads the output back. It writes private PC copies with
mode 0600. These files contain parts of your own firmware. Keep them
out of Git and Discord. To check an independent readback, pass its
path to `check`. Use `original` in place of `changed` to verify an
unchanged original or a restored copy. Stop on any mismatch.

## Repeat the observations

Keep the firmware, input, signal, preceding edits and order of actions
constant. Change one variable per comparison. Record any failed boots
or missing processes separately. Keep original results even when
a later attempt succeeds.

1. **Settings.** With HDMI-5 at 1080p120 SDR, record the same spot
   on the screen while opening Settings three times. Leave focus on
   the same row. Close with Exit, Back and Exit, checking the actual
   video each time. Compare the first visible panel edge with its
   settled position. Keep first use separate from repeat use.
   The UI can retain an [older resource](changes/settings.md#does-the-running-menu-pick-up-a-new-file).
2. **Remote.** Record both the acknowledgement and the screen.
   The [key comparison](remote.md#exit-on-the-m60-d1) used the
   paired PC client on Audio. The old command closed Settings on
   zero of two presses. The corrected command closed it on the first
   try in a separate check. The post-restart recordings are a second
   observation. Keep the two counts separate. To repeat the software
   check, use the [Linux CLI](https://github.com/Dragonswithin/lumo-cli)
   test below. No remote keys reach a TV.
3. **Storage.** In each stable input state, collect six read-only
   process samples three seconds apart. Use PID, parent PID and
   start ticks to check identity. Count only direct sleep children
   of the launcher, deduplicating by PID and start ticks. Subtract
   the first sum of child user and system ticks from the last.
   Keep these separate from the daemon's own CPU. See the
   [physical table](changes/storage.md#physical-process-comparison).

### Compare the PC controller

Run `python3 -sB tools/m60_controller.py` here to recompute the
[measured medians](remote.md#faster-pc-commands). For an optional
read-only repeat on a paired set, use the current
[Lumo CLI](https://github.com/Dragonswithin/lumo-cli) checkout.
Run `python3 compare_reads.py --paired-tv` there. This check needs
no camera. The older CLI revision below predates this command.

### Check the Exit request offline

In a fresh terminal outside this checkout, run the test from the same
CLI revision. It intercepts the outgoing request in memory. Expect one
keypress with code set 4 and code 3. The [Android remote](https://github.com/Dragonswithin/lumo-remote)
uses the same key. Only the PC client was used in the camera comparison.

```sh
git clone https://github.com/Dragonswithin/lumo-cli.git
cd lumo-cli
git checkout --detach 10198b4d0571029e1a7091f6ce5f83f5da6b518d
python3 -m unittest discover -s tests -p test_remote_actions.py
```

### Optional read-only storage check

The [sample script](../tools/m60_sleep.sh) implements the count above.
It prints aggregate results only. If you already have authorized shell
access to your own matching TV, read the script and run this from the
PC with your existing verified SSH alias in place of `my-tv`. Leave
the input and apps alone for the entire sample.

```sh
ssh -T -o StrictHostKeyChecking=yes my-tv '/system/bin/ash -s' < tools/m60_sleep.sh
```

This command contacts the TV. The script reads process and CPU
counters without changing services or writing files. It stops if
the launcher or daemon disappears, duplicates or changes identity.
Allow for sampling overhead. Any in-progress sleep counts, so a
15-second window need not show exactly four processes. The new
script was checked on simulated process trees. The actual TV readings
above used a separate PC observer. The simulated checks covered
polling, waiting, a missing daemon, a changed parent, a restart, a
duplicate daemon and a zombie. All seven ran under the firmware's
ARM shell in isolation. The polling case also passed with the
original three-second delays.

### More emulator comparisons

For the wider emulator comparisons use `make review` and
`make review-changes`. These replay navigation, volume, storage
sessions, standby and rollback summaries. The [hardware emulator](https://github.com/Dragonswithin/lumo-tv-emulator)
is public. Repeating a stock boot requires separate firmware and setup
data. The commands here reproduce the analysis from the published
samples. They do not recreate the private installation.

## What happened during installation

Existing owner access was required on the reference TV. There is no
general installer or verified way to recover this set from an early
OS failure. Treat the PC build and the TV operation as separate decisions.
Keep the original file off the TV and preserve ownership, permissions,
modification time and the normal boot path. A file backup requires a
working system to restore it.

On the reference set, each replacement used a checked temporary file
in the same directory, an atomic rename and a fresh full readback.
Each change had its own normal restart. Both files were
owned by 0:0 with one link. The Settings resource had mode 0644 and
the launcher 0755. Recheck the companion files and read-only mount.

**A failed remount can follow a successful replacement.** The old
launcher remained open, the system mount was busy and our operation
returned 75 with all new bytes already present. Repeating the write
would have been wrong. We checked the complete file and the 13 other
checksums before the authorized restart. The mount was read-only
again afterward. Never force a remount or restart into unknown bytes.
For undo, restore only the verified original for that change on a
working system and recheck its full contents and behavior. Physical
undo remains untested. See the [launcher record](changes/storage.md#undo-and-decision).

## Earlier work in order

The original guides are available as source directories. They describe
earlier starting states. Their optional live steps can remove files or
interrupt the display. None is part of `make reproduce`. Do not apply
a series of changes to an unknown installation.

| Earlier symptom or goal | Change and reason | Recorded result |
| --- | --- | --- |
| The storage cleanup thread retried when no workers existed | [Pause 100 ms only on ECHILD](../guides/m60-d1/README.md#1-reclaim-a-cpu-core-on-hdmi) to let the CPU idle while retaining normal cleanup | On HDMI-1 the daemon went from 99.95% of **one core** to 0.017% in each of two one-minute checks. |
| Unused local apps and update policy | [Optional app and update steps](../guides/m60-d1/README.md#optional-changes-to-local-apps-and-updates) removed unused packages and set local update preferences | Netflix and local ad insertion freed about 20.3 and 9.4 MiB respectively on the system partition. The update rules survived restart. |
| Viewing recognition and remote reporting were unwanted | [Separate privacy steps](../guides/m60-d1-follow-up/README.md#2-remove-the-standalone-inscape-acr-worker) addressed the worker, remote logging and Cast reporting | The removed ACR pair had held 4.48 MiB of private RAM. Five remote logging processes had held 3.07 MiB. The opt-out persisted. This does not establish that all telemetry stopped. |
| Two SmartCast loops polled every 10 ms | [Wait for events and queued notifications](../guides/m60-d1-follow-up/README.md#1-measure-first) with independent checks after each edit | In approximately two-minute samples the manager's share of **all four cores** fell from 1.913% to 0.950% to 0.451%. |

The [startup](changes/startup.md) and [shared timer](changes/timer.md)
experiments remain on hold. One changed process ownership. The other
made the first menu opening slower. Neither is part of the installed pair.
