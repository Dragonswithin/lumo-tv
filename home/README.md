# Lumo Home development checks

Home is a TV application for the [existing M60-D1 firmware](../docs/install.md).
These automated checks run offscreen. They require no TV, phone, root
access or stock firmware files. The full stock guest comparison is
[documented separately](../docs/changes/home.md#stock-firmware-guest).

## Run the tests

Use a Linux build host with Make, a recent stable Rust toolchain with
Cargo and a C linker, Python 3.11 or newer, Pillow, Fontconfig and
DejaVu Sans regular and bold. The build runs `python3 -Bs`. Set
`LUMO_FONTS` to the TTF directory if Fontconfig cannot find it.

```sh
git clone https://github.com/Dragonswithin/lumo-tv.git
cd lumo-tv
make test-home
make check-home-arm
```

- `test-home` runs the Rust tests, virtual remote events and a host
  idle sample. It verifies every page, a round trip from HDMI-5 to
  HDMI-4 and a separate walk through all five empty inputs.
- `check-home-arm` needs QEMU user mode (`qemu-arm` or
  `qemu-arm-static`), LLD, GNU readelf and Rust's
  `armv7-unknown-linux-musleabihf` standard library. For rustup, use
  `rustup target add armv7-unknown-linux-musleabihf`. The project cache
  also supports the locked Rust 1.99.1 archive with bsdtar. The test
  compares 64 complete frames against an emulated Cortex-A9. Twelve
  cover basic navigation, 18 cover the five-input circuit, four cover
  app launch and dismissal, eight cover changes on the Signal info page,
  nine cover interrupted input switches and 13 cover the page for
  [optional parts](../docs/board.md#the-base-and-the-extras). It separately compares
  the complete first pairing screen. With
  virtual radio dependencies present it also tests ARM app input.

The first Cargo build may fetch locked packages. An existing
`sources/vendor` directory selects offline dependencies. These targets
use a temporary build tree under `/var/tmp` and discard it on exit.

## Rollback checks

Run `make check-home-rollback` with the ARM tools above, Clang, llvm-ar, Bubblewrap,
dosfstools, mtools, OpenSSH client and server programs, and GNU coreutils.
Run as an ordinary user. The host needs unprivileged user namespaces.
The reference environment uses `/usr/bin` and a merged `/usr` layout.

The [package lab](package/README.md) makes a signed application and
provides its temporary public key to the verifier separately. The
[sandbox](rollback.sh) exposes the ARM programs, fixtures and private
scratch. The [test](rollback_lab.py) transfers the same signed Home
payload via a FAT32 image and OpenSSH over standard I/O. No SSH daemon
needs to be enabled. No network listener, real credentials or USB device
are involved. After each transfer a separate SSH session requests
[undo with Home closed](../docs/install.md#owner-requested-undo).
The app is kept only after an
[approval from a new login](package/README.md#approval-from-a-new-login).
A separate sandbox first checks the same receiver with the **Control**
role. It holds no app, package or manager files.
The [rollback report](../docs/install.md#what-we-tested)
describes which errors must leave the previous app available.

## Backup login check

`make check-home-fallback` builds the key-only
[backup root login](fallback/README.md) and tests it on a private loopback
network. `make fetch-home-fallback` downloads its four locked sources.

## Starter check

`make check-home-starter` builds the [starter](starter/README.md) that runs a
Lumo program with the TV. Its lab checks that the original program returns
after a crash, a hang or two power cuts in a row. It needs the ARM tools above.

## Manager check

`make check-home-service` builds [Lumo's manager](service/README.md) with its three
small programs and runs it against a TV that exists only in the lab. Home, phones,
pairing, optional parts and the TV's own programs all use this one manager. The lab
then ends its helpers in every way that matters. It needs the ARM tools above.

## Home Assistant check

`make check-home-assistant` controls a lab TV with the library that Home
Assistant uses, through an [optional part](assistant/README.md) of Lumo. Then
the owner turns that part off, its program fails, and the owner removes it. A
phone must work the same in every state. The check needs the ARM tools above
and once `make fetch-home-assistant`.

## Android compatibility

Use an existing [Lumo Remote](https://github.com/Dragonswithin/lumo-remote)
checkout alongside this one, or set `LUMO_REMOTE` to its location.
Use JDK 21, Android SDK Platform 37.1 and the Android project's normal
build prerequisites. The Gradle wrapper and debug unit test dependencies
must already be cached for offline use. The test works from a Git
archive of the named commit in scratch. It leaves the handset checkout
untouched and installs no app.

```sh
make check-home-remote
LUMO_REMOTE_REV=c4b1052edb1c4b2be4dc0ede5e10b3191763afd2 make check-home-remote
```

The default pins [1.2.0](https://github.com/Dragonswithin/lumo-remote/commit/8ad1c4162bc0b5bd901eb7e8a16be844108d8b10).
The second command checks [1.1.2](https://github.com/Dragonswithin/lumo-remote/commit/c4b1052edb1c4b2be4dc0ede5e10b3191763afd2).
Nine [JVM checks](tests/LumoHomeContractTest.kt) exercise the actual
client request builders and response parser against a Rust fixture.
They cover navigation, key ownership, typing batches, input readback,
app launch, foreground identity, audio readback, the names, types, choices
and ranges of 254 menu paths, changing settings through the client's own menus
and opening a streaming app. The fixture answers settings, keys and apps with
the modules of a real manager over a [made-up TV](synthetic.rs). A route marked
`platform` belongs to the TV or to pairing. See the
[control contract](../docs/remote.md#lumo-home-control-contract).

The [local launch tests](tests/launch.rs) separate an exact catalog
match, a confirmed apps input and the visible frame. The phone fixture
uses the same [launch plan](src/launch.rs) with synthetic inputs.
It rejects an ambiguous source or a changed list and avoids switching
when the apps input is already selected.

For the [guest's Cast layout](../docs/changes/home.md#apps-selected-over-hdmi-1)
only, an accepted Cast switch from HDMI-1 can start the
[two-reading check](src/inputs/overlay.rs). Consume it on the next
observation and discard it on interruption, timeout or a different
input. Do not use it to reconcile an unsolicited source disagreement.

For a separate Home process, [Query](src/foreground.rs) brackets a
private status request with two matching input observations. Use a new
request number on every exchange. End the attempt if the reply is
missing or invalid. Only a confirmed catalog entry can supply the
identity in the phone response.

## Bluetooth labs

Install `uv` for the dependency step. It installs wheels pinned by
[hash](../tools/radio-requirements.txt) for `/usr/bin/python3` into
`sources/phone`. Override `LUMO_SOURCES` to choose another cache.
This step downloads only virtual radio dependencies. It does not
install packages into the system Python.

```sh
make fetch-home-radio
make check-home-accessories
make check-home-phone
make check-home-phone-arm
```

| Check | Expected result |
| --- | --- |
| Accessories | Virtual keyboard, mouse and Xbox-style pad pair at once. The foreground test app receives one matching event per device after neutral input. All three links close. |
| Phone | A disposable Lumo phone completes 46 HTTPS exchanges per transport. Check the rear buttons, link changes during pairing, cancellation, enrollment, refused keys, navigation, audio reads, reconnect and HDMI-4 readback. Compare twelve full Home frames per link. A stale receipt leaves Remote guide unconfirmed until timeout. Launch it again, reject a changed message, switch to Signal info and confirm the identity clears on Back and stays empty on Exit. Three virtual accessories stay connected across the Bluetooth reconnect. |
| [Replace a lost phone](../docs/bluetooth.md#replacing-a-lost-phone) | The phone test adds twelve requests and two Home frames per link. Only the independent lab monitor can remove a pairing. Check that a new phone needs fresh pairing and cannot use the previous input version. |
| [Restart the service](../docs/bluetooth.md#service-restarts) | The same test adds 23 requests and four matching Home frames per link. Stop the service three times. Verify that paired phones reconnect, removed phones stay blocked, an interrupted pairing ends and an earlier HDMI request cannot change the selected source. |
| [Restart the whole TV](../docs/bluetooth.md#complete-tv-restarts) | The same test adds 18 requests and three matching Home frames per link. Start the TV three times, the last two after a power cut with only the stored records. The replacement phone and, on Bluetooth, the three accessories resume from stored bonds. The removed phone, an earlier HDMI request and a replayed record are refused. One save the supervisor never recorded is recovered. |
| Phone on ARM | Same exercises with the ARMv7 service under QEMU. Also requires Clang and llvm-ar. |

The TV advertises and the phone connects. In the Bluetooth run the
same simulated TV also connects to three HID peripherals. The Wi-Fi
case substitutes a local byte stream for a wireless network. The phone
and TV share no real accounts or credentials. Bonds persist only in the
run's private directory for the complete-restart step. The
tests never open a host radio. [Bluetooth evidence](../docs/bluetooth.md)
separates these results from the TV's installed software and hardware.

Set `LUMO_TEST_PAIRING_TIMEOUT=1` on either phone command to leave one
additional Wi-Fi pairing idle for 90 seconds. The original instructions
must replace the code before the next phone request. This adds two
requests and two frames. The default checks finish without that wait.

The [setup example](examples/setup.rs) produces only the first screen.
To inspect it, run the following from the checkout root with ImageMagick.
The output contains no code or device details.

```sh
(
    set -eu
    work=$(mktemp -d /var/tmp/lumo-setup.XXXXXXXX)
    trap 'rm -rf -- "$work"' EXIT
    CARGO_TARGET_DIR="$work/target" TMPDIR="$work" cargo run --locked --quiet \
        --release --manifest-path home/Cargo.toml --example setup > "$work/first.bgra"
    magick -size 1920x1080 -depth 8 BGRA:"$work/first.bgra" -strip PNG24:lumo-setup.png
)
```

## Integration points

- [Home](src/lib.rs) owns the screen and its selection. [Remote](src/remote.rs)
  maps the existing handset actions. [Rendering](src/render.rs) produces
  a 1920×1080 BGRA image from bundled code and locally built text masks.
- The [standalone program](src/main.rs) reads newline-delimited JSON from
  standard input and writes one reply per event. `--events` emits state.
  `--frames` also emits the following `bytes` of pixel data. The display
  acknowledges the exact `revision` after it presents the image. OK
  cannot launch an unseen selection.
- [Local launches](src/launch.rs) use an internal `launch` event after
  the adapter has matched a catalog entry and observed the apps source.
  Only Signal info and Remote guide are supported. A matching
  `presented` event makes `current_app` available. An `ended` event must
  refer to the current revision. The [tests](tests/launch.rs) cover late
  display receipts, exit, lost observations and interrupted redraws.
  A handset never supplies internal events or a program to execute.
- [Input management](../manager/README.md) separates a request from an
  acknowledgment and an observed change. The [test harness](lab.py) supplies
  synthetic evidence. The separate [stock guest comparison](../docs/changes/home.md#native-input-control)
  reads power and input state, then tests direct HDMI switching through
  a private platform adapter.
- [The phone interface](../docs/phone-api.md) has one entry, `answer` in
  [smartcast.rs](src/smartcast.rs), which also decides who may ask. Behind it
  are [settings](src/settings.rs), [keys](src/keys.rs), [the TV's state](src/state.rs)
  and [apps](src/apps.rs). They do no I/O of their own. A manager implements
  [`Tv`](src/tv.rs) to connect them to the TV's settings service. The
  [real one](service/README.md) does that with the TV's own library.
- [Idle cost](../docs/changes/home.md#idle-cost-before-opening-home)
  includes the platform helper. Run `python3 -sB tools/m60_manager_idle.py`
  from the project root to check the saved per-role measurements.
- The [input service](src/inputs.rs) checks that a list and the current
  source agree before accepting one versioned HDMI request. It provides
  the same readbacks to the Kotlin and virtual phone tests. Its
  [negative cases](tests/inputs.rs) cover renaming, visibility, unavailable
  ports, stale requests and losing the feed during a switch.
- [HDMI information](src/signal.rs) accepts only a recognized video
  timing between matching input observations. The [tests](tests/signal.rs)
  cover fractional refresh rates, missing fields, duplicate readings
  and a different source selected before the reply. The Android and
  virtual phone fixtures use this reader for their synthetic signal.
  On HDMI-1, Home → Down → OK opens [Signal info](../site/lumo-signal.png).
  The test changes the mode from 1080p at 120 Hz to 4K at 59.94 Hz,
  drops the timing, stops video and disconnects the input reader.
  Back and Exit still work after the last observation is lost.
- The stock browser gets volume and mute before any other program.
  [This module](src/browser.rs) makes it hand them back. Its [tests](tests/browser.rs)
  cover a damaged list, a power cut and a failed write. The
  [guest comparison](../docs/changes/home.md#volume-in-the-stock-guest) shows the effect.
- [App input](src/accessories.rs) has its own receiver. It cannot send
  phone keys. The [phone test service](phone/src/main.rs) shares
  challenge handling and HTTPS code with the separate virtual system.
  Its listener and test display are local sockets supplied by the lab.

These are automated checks. There is no TV installer or public listener.
