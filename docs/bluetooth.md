# Bluetooth on Lumo TV

**A virtual phone, keyboard, mouse and Xbox-style gamepad work together
in the lab. The physical M60-D1 has no verified Lumo Bluetooth path.**
The Android app still uses its existing network API.

[Run the Bluetooth labs](../home/README.md#bluetooth-labs) · [Home comparison](changes/home.md) · [Packaged voice remote](apps/bluetooth-remote.md)

## Who controls what

| Role | Why | Current behavior |
| --- | --- | --- |
| First setup | A phone cannot control the TV before it pairs. | Home accepts simulated rear Volume and Input buttons. Both connection choices appear on the first screen. The phone initiates the connection. |
| Lumo Remote | Keep one way to reach and leave every primary screen. | Home accepts the existing [eight actions](remote.md#lumo-home-control-contract). A paired test phone uses them over either lab transport. |
| Keyboard and mouse | Let an app accept text and pointer input without changing the TV source. | A foreground test app receives keyboard usages, buttons, motion and wheel events. |
| Xbox-style controller | Give games a separate input path. | The same app receives two sticks, two triggers, a directional hat and buttons from one synthetic layout. |

Home's UI tests use virtual handset events. The phone integration
test exercises pairing separately. No keyboard, pointer,
controller or infrared handset is required to operate Home.

## First pairing

![First pairing screen with Wi-Fi and Bluetooth options](../site/lumo-setup.png)

The [Home setup screen](../home/src/setup.rs) runs in the offline phone
test. The owner uses either rear Volume button to move and Input to
choose. The display must acknowledge the selected tile before Input
can open it. The pairing window opens only after the corresponding
connection instructions have appeared. These choices are independent
of the phone API.

Changing connections clears any pending code. Selecting the same
connection again requires a new pairing request. Canceling returns to
the instructions. Once paired, the setup screen gives up the rear
buttons and Lumo Remote controls Home. The [setup example](../home/examples/setup.rs)
renders the first screen without any pairing data.

Two optional idle tests on emulated ARM left the Wi-Fi code untouched.
The display returned to the original instructions after **90.08 and
90.10 wall seconds** without a request. The service blocks until a
button, a connection, a code deadline or a pending app deadline. This
observation concerns the virtual TV service. Phone battery life has
not been measured.

## What the virtual radio proved

[The phone test](../home/phone_lab.py) uses a software Bluetooth link
with a TV and four peers. The TV connects to three peripherals and
advertises the Lumo service to the phone. The phone discovers the service,
pairs, opens encrypted LE credit-based channels and sends HTTPS requests.
The link and the Lumo Remote grant are separate. Even after Bluetooth
pairing, a Home key without the application grant is refused.

The standard sequence uses **46 HTTPS requests per transport**. The Wi-Fi
run checks 11 setup frames. The Bluetooth run checks 10 because it moves
to the other tile once. A canceled pairing cleared the digits. A completed
pairing let the phone navigate both local pages and reconnect.
Nine requests check the [audio meter](changes/home.md#reading-the-audio-meter).
The phone needs its grant to read the menu. Static settings, live
values and four individual fields agreed. A volume number without a reading
and one with an outdated reading were both refused. The Home selection
stayed in place.

The separate test display received twelve full Home frames on each link.
Their image hashes matched in order. For the first Remote guide launch,
the display deliberately confirmed an earlier revision. The service
reported no foreground app and closed the unconfirmed launch after
its eight-second deadline without further phone traffic. From the first
launch request to dismissal on emulated ARM, both links took 8.03
wall seconds in the two-app test. Both measurements include
the deliberate wait for the deadline. The next launch displayed the
same image with a fresh confirmation. A rejected
request left the guide visible. Signal info then replaced it. Back
cleared the identity and Exit closed Home. All three
peripherals sent reports before and after the phone reconnected. The
selected input and Home focus stayed under phone control. The Wi-Fi
case uses a local stream in place of the radio. All bonds and grants
are disposable.

The test waits for both channel endpoints to close before reusing a
channel ID. The pinned Bumble release removes one of its two lookups
per close callback. The harness completes the remaining lookup only
after both endpoints have reported disconnection. Eight repeated phone
runs passed with this ordering. This is simulator behavior.

[The accessory test](../home/hid_lab.py) checks an encrypted
[HID over GATT](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/HOGP_v1.0/out/en/index-en.html)
connection for each device. It reads the report map, reference and
neutral value before subscribing. The [app receiver](../home/src/accessories.rs)
requires both a current connection and a foreground app. A neutral
report must arrive before held controls can act. Disconnect, malformed
data or loss of focus prevents stale presses from reaching a new app.

The fixtures use [HID usages](https://usb.org/sites/default/files/hut1_2.pdf)
and deliberately limited report maps. The 16-byte gamepad fixture draws
on a [published report example](https://gist.github.com/adzierzanowski/948d56f6d260d7c1f316a0a88322dd84)
and a [controller example](https://cdn-learn.adafruit.com/downloads/pdf/control-wled-with-an-xbox-controller.pdf#page=16).
It covers one input layout. It makes no claim about a specific Xbox
model, controller firmware, rumble, Bluetooth Classic or wireless
latency. Match the actual descriptor before accepting a new device.

### Replacing a lost phone

Disconnecting a phone should let it reconnect later. Removing its
permission must end control even if the Bluetooth link stays open.
The [phone lab](../home/phone_lab.py) tests both cases with disposable
phones and a separate local owner action. This action exists only on
the lab monitor. No new phone endpoint or rear-button shortcut was added.

1. Launch Remote guide, read the selected input and keep its version.
2. Remove the controlling phone. Check that the guide closes, both
   connection choices return, and the old phone cannot open Home.
3. Use the simulated rear buttons to select the transport again. Pair
   a fresh phone with the displayed code. The old phone must still fail
   after reconnecting. The TV certificate must stay the same.
4. Check for an empty app identity. The new phone's attempt to select
   HDMI-1 with the previous input version must fail. Read the input
   again, verify the same source with a new version, then open Home
   and exit using the new phone.

Both links passed on the host and ARM. The extra sequence used twelve
HTTPS requests and two Home frames per link, bringing the standard
total to **57 requests and 14 matching Home frames**. Setup added five
frames on the Wi-Fi stand-in and four on virtual Bluetooth. The test
replaces the application grant in memory.

### Service restarts

An app restart should keep the paired phone working without reopening
enrollment. A removed phone should still be unable to control the TV.
A fresh service must reject old input commands even if the TV still
reports the same HDMI source.

Run `make check-home-phone` and `make check-home-phone-arm`. For each
link, the [test](../home/phone_lab.py) keeps a separate supervisor and
the virtual transport running. It starts the service four times,
terminating the first three processes without a shutdown callback.

| State before termination | Expected result after restart |
| --- | --- |
| Original phone paired, HDMI-1 selected, Home open | The phone reconnects to the same TV certificate without setup. Home is closed. Read HDMI-1, try switching to HDMI-4 with the earlier version and verify HDMI-1 and the new version are unchanged. |
| Original permission removed, another pairing in progress | The old phone is refused and the interrupted code cannot complete pairing. Both connection choices return. Select the link with the rear buttons and pair a replacement. |
| Replacement paired, Home open | Only the replacement can reconnect. Home starts closed and responds to Home and Exit. |

The [restart store](../home/phone/src/saved.rs) saves the temporary TV
identity and a verifier for one link. It excludes pairing codes, phone
tokens, input commands and open pages. The supervisor retains a fresh
encryption key and the expected record number in memory. The service
checks its encrypted file before opening setup and reserves a new
range of [input versions](remote.md#keeping-input-commands-current)
on every start. Both the file and the key are disposable.

Both commands passed on both links. This added 23 HTTPS requests
and four matching Home frames per link, bringing the default run to
**80 requests and 18 matching Home frames per link**. Three additional
starts used a shortened record, the original owner's outdated record
and a missing record. Each stopped before enrollment without writing
replacement state.

The test covers a service restart with the supervisor alive. The
[next section](#complete-tv-restarts) covers a complete virtual
restart.

### Complete TV restarts

A power cut also loses the supervisor's wrapping key and the TV's
Bluetooth bonds. In this step the [lab supervisor](../home/tv_restart.py)
writes the key, the last generation it saw and whether a phone is
paired to its own private storage after every change. The TV's bonds
go to a separate file that is synced on every update. The
phone service never opens either file. After each cut the supervisor
starts with only what is on disk. The virtual radio drops every link
and is rebuilt at the same address. The phone and accessories are
separate devices and keep their own bonds. Phones A and B below are
two app identities. In the Bluetooth run they share one virtual phone
radio, so the refusal of A tests its app permission and not its bond.

The service saves the next generation before the supervisor can
record it. A cut in that window leaves the record one generation
ahead. The [restart store](../home/phone/src/saved.rs) therefore
accepts the recorded generation or exactly the next one and reports
which it found. Older records, records further ahead and other keys
or links are still refused.

| Boot | Checks |
| --- | --- |
| First | Pair phone A, read HDMI-1, remove A with the lab monitor, pair phone B and open Home. On Bluetooth the TV stores four bonds: B's link and three accessories. |
| Second, from storage | Each accessory resumes encryption from its bond and delivers two reports. Phone B resumes its link and its permission with no setup screen and the same TV certificate. A is refused. The earlier HDMI request is blocked and the source and version stay unchanged. The supervisor deliberately loses this boot's generation. |
| Third, from storage | The service recovers the unrecorded save and reports one generation more than usual. The supervisor records it. B opens and exits Home. A is still refused. |
| Replay | Putting back the record saved while A was paired stops the service before setup and leaves the file unchanged. |

Both links passed on the host and ARM. The step adds 18 requests
and three matching Home frames per link. With the TV's bonds kept
only in memory, the second boot failed because the TV had no keys
for the accessories. This covers lab storage on one account and an
ordinary disconnection. It does not cover a Bluetooth supervision
timeout, a physical radio, protected key storage on the TV, a power
cut during a storage write or an owner interface for the shipped
product.

## What the M60-D1 evidence shows

**Saved hardware observations.** The internal Broadcom USB device has
two Bluetooth interfaces and a Wi-Fi interface. During ordinary use
only Wi-Fi had a driver attached. An earlier observation with Bluetooth
startup enabled showed a driver on both Bluetooth interfaces. Binding
alone does not demonstrate working discovery, pairing or app input.

**Saved software.** A read-only comparison of two existing eMMC captures
and a later file mirror confirmed both disabled startup paths. The boot
configuration declares the Broadcom and BLE services but comments out
their Wi-Fi-triggered starts. A separate proximity service entry is
disabled and nonresident. Nineteen system files and thirteen members of
a separate voice remote package matched the archived copies.

| Layer | Finding | Consequence for Lumo |
| --- | --- | --- |
| Installed driver | The Broadcom module matches both Bluetooth interfaces and exposes a vendor character-device path. The generic module references standard Linux HCI registration but its advertised USB aliases did not match this device. | A usable standard Bluetooth controller interface still needs to be demonstrated. Preserve Wi-Fi on the shared device. |
| Installed software | The UI imports 14 Bluetooth functions through a client library. Three service variants implement the same ten discovery, pairing and device-management calls. The installed system includes `hcitest` and `hcidump`. | The UI has a control path on disk. The symbols alone cannot establish the active service, device limit or supported profiles. |
| Packaged voice remote | A separate package contains BlueZ, `bluetoothctl`, `btmon`, `btapi_test` and input tools. Its SX7 startup branch selects a Realtek module. Its test tool uses a different library from the installed UI. | The package's module has no advertised match for the observed Broadcom interfaces. Finding this image does not supply a working driver or phone service. |

No vendor software was executed for the inventory. The observed alias
matches describe module metadata only. They cannot establish that any
profile works or that a different binding is safe.

## What remains

1. Model the observed controller interface in the emulator. Confirm
   event delivery, concurrent links and uninterrupted Wi-Fi before
   treating four simulated peers as a hardware target.
2. Keep remote enrollment exclusive to Lumo. Owner removal now survives
   a [complete virtual TV restart](#complete-tv-restarts) with separate
   lab storage. Choose protected key storage for the TV. Confirm
   that accessories lose focus on app exit, standby and input changes.
3. Add Android Bluetooth support in [Lumo Remote](https://github.com/Dragonswithin/lumo-remote)
   when the TV transport is ready. Retain the current API and avoid
   background polling. Measure phone power use on the actual client
   before claiming a battery improvement.

The physical radio, boot settings and installed services were left
unchanged. The public lab requires no TV, Bluetooth hardware or vendor
files.
