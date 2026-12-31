# Bluetooth on Lumo TV

**A virtual phone, keyboard, mouse and Xbox-style gamepad work together
in the lab. The physical M60-D1 has no verified Lumo Bluetooth path.**
The Android app still uses its existing network API. The owner asked for
Bluetooth on December 27, 2026, so this page also says
[what the TV has](#what-the-m60-d1-evidence-shows), what each use needs and
[the smallest first step](#the-first-step-on-a-tv).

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

![First pairing screen of the earlier Lumo Home, with Wi-Fi and Bluetooth](lumo-setup.png)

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

### First use and replacement on bare Base

The [first-start page](phone-api.md#pairing-a-phone) uses Base's
own menu and the running Phone Control and Network programs. On
hardware the Bluetooth row explains its limit. **No physical
Bluetooth connection is offered.** The separate virtual link still
uses the two choices and display receipt in Home.

Run `make check-first-phone` after fetching the Base and virtual
phone dependencies. This [isolated test](../phone/tests/first_phone.py)
uses the Base state machine with a private display, network and
rear keys. It runs the actual Phone Control service with its own
disposable identity. No physical Wi-Fi or Bluetooth device participates.

1. Begin on HDMI-1 at volume 20. Use the rear buttons, reject
   Bluetooth on the page Add a Phone,
   dismiss a code and confirm that it fails. Pair over the test
   network with a new code. Use the phone to leave.
2. Using only the rear buttons, open Phones and cancel a removal.
   The phone can still read the current app. Repeat, confirm Remove
   and check that the phone now receives a pairing requirement.
3. Hand setup to the virtual display. The TV advertises the Lumo
   service and the replacement phone connects. The virtual adapter
   refuses a request before Bluetooth is selected. Changing the
   selected link withdraws the code. A new code pairs successfully.
   Reconnect over an encrypted channel, open Menu and exit with the
   new key. Check the former key again and close both ends of the link.

On December 28 the replacement used 12 encrypted virtual LE channels.
Both handsets saw the same TV certificate. The old key still failed.
The selected input and volume did not change. The adapter bridges TLS
records in a private network namespace. It supplies no Bluetooth
driver or pairing permission to a physical TV. Physical rear-button
timing and a real Wi-Fi association remain to be checked.

### With a code on the TV

**No release has this.** It is behind the Cargo feature `bluetooth-setup`
of Base and Phone Control, which is off. A phone and a TV that have no
network pair with a QR code: **Menu → System → Phones → Add a Phone**
shows it at once. A new TV begins with that page and shows the code
after **Show Code**, because only a key press may do that. The contract, `docs/bluetooth-setup.md` of
Lumo Remote, says what the code holds and what each side sends.

| Part | What it does |
| --- | --- |
| [Base](../base/src/tv/setup.rs) | Has the page, [draws the code](../base/src/qr.rs), asks the question and keeps the time. Turns Bluetooth on for as long as this takes. |
| [Phone Control](../phone/src/setup.rs) | Has the secret, [checks the proof](../phone/src/setup/proof.rs) of a phone and makes its key. |
| Bluetooth worker | Carries the bytes, as for a paired phone. Nothing in it knows about the setup. |

- The secret, the number and a new key are only in memory until the
  phone finishes. Then the key is saved, then Control Without Wi-Fi, and
  only after both the phone hears that it is paired. In any other case
  the switch is as before.
- A new key that no phone has used is **Not finished** in Phones.
  It goes away after 24 hours of running time. An earlier key of the same
  phone works until the new one has been used.
- Only a fresh press of a button on the TV or in Lumo Remote shows a code
  or allows a phone. An assistant, a keyboard and a held key cannot.
- The page is not in the state that other programs read. The log has
  steps, reasons and seconds, and never a code, number, key or name.
- `tools/base.sh` and the [release inventory](../start/release.py) refuse a
  program with this feature. `tools/test_unreleased.py` checks that.

`make test-base` runs the tests with the feature as well. They have the
real Base, the real connection of Phone Control and a phone that does its
own sums, for every way that a setup can go wrong. Two lab tools help
with a real client: [setup_channel](../phone/examples/setup_channel.rs)
shows what a TLS library exports, and
[setup_phone](../phone/examples/setup_phone.rs) is a phone without an app.

On December 30, 2026 this ran once in a closed guest with a virtual radio
and two virtual phones, with only the three buttons on the TV. A barcode
reader got the 60 bytes from the picture of the screen. The guest refused
a wrong proof, a paired phone and a phone that was not allowed. It paired
a phone whose link was lost after Allow, and that phone then changed the
volume over Bluetooth. It also ended the setup when the Bluetooth worker
or Phone Control was killed. The log had none of the secrets, addresses,
numbers or new keys. **Not proven:** a real radio, a camera in front of a
real screen, and Lumo Remote itself.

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

**Read on December 27, 2026 from saved files, public documents and earlier
observations. Nothing was tried on a TV for it.** "Certain" stands in a file or
a data sheet. "Seen" happened on a real M60-D1. "A guess" is our reading.

### The radio

| What | Answer | How sure |
| --- | --- | --- |
| Radio | One [Broadcom BCM43569](https://media.digikey.com/pdf/Data%20Sheets/Cypress%20PDFs/BCM43569_RevI_Jul1%2C2016.pdf) on USB serves Wi-Fi and Bluetooth. | Seen |
| Bluetooth | Version 4.1 with both kinds. Classic is for most headphones and older devices. Low Energy is for newer keyboards, remote controls and phones. | Certain |
| Devices at once | Up to seven with classic links. The number for Low Energy is open. | Certain |
| LE Audio, the newer way for sound | Not possible, it needs version 5.2. | Certain |
| Firmware | Two. Lumo sends Wi-Fi's to the radio at every start. Bluetooth's is stored in the radio, and Lumo never changes it. | Certain |
| Together with Wi-Fi | The radio is made for both. All Bluetooth data passes through Wi-Fi's firmware, so a fault there hits both. What Bluetooth costs Wi-Fi was never measured. | Certain |
| Linux's own Bluetooth | It is on the TV, in the locked part. It is from 2013 and lacks later security repairs and functions, so Lumo should leave it off. | Certain |
| Keys and gamepads for apps | Linux takes them from a program of ours, without its own Bluetooth. | Certain |

### How the original used it

The original used Low Energy for the first setup. The phone sent a sign, and
the TV connected when the phone was close. VIZIO's tablet could also send
keys this way. Sound for headphones was built in but hidden. Later versions
no longer start any of it, and on this TV's version it is switched off in two
places. VIZIO's reason is unknown. A separate package for a voice remote is
also on the TV, but [its driver](apps/bluetooth-remote.md) does not know this
radio. (Certain)

On December 17 and 18, 2026 the original's programs ran on the real TV for a
few sessions, next to Wi-Fi's driver and without an error. No phone ever
connected. **A small program of our own received the test signal of a phone
once.** The owner ended that work on December 19. (Seen)

### What each use needs

The sizes are guesses in lines of our own code. For comparison, `lumo-net` does
the network cable and Wi-Fi with 12,600.

| Use | What Lumo has to build | Size |
| --- | --- | --- |
| Ground for every use | The way to the radio, Low Energy links, pairing, stored keys, and a page in the menu to add and remove devices | 3,000 to 5,000 |
| Keyboard, mouse, remote control, newer Xbox gamepad | Reading what the device can send, and giving it to the app in front. The [lab's receiver](../home/src/accessories.rs) is a start. | 1,000 more |
| Lumo Remote on a phone | The TV has to show itself, and the phone's requests travel through one encrypted channel. The app needs the same. | 1,500 more, and the app |
| Older keyboards, PlayStation and Nintendo gamepads | Classic links with their own pairing | 3,000 more |
| Headphones and speakers | The sound protocols, an encoder, the sound of HDMI, and a picture that waits | 4,000 more after the classic links, and work on Cast and the base |

**Getting the sound.** What Cast and the apps play is already plain sound in
Lumo's own programs before it goes to the speakers. The sound of HDMI has to be
taken back from the sound processor. The original did that with a function of
the chip (certain). The chip can also encode SBC, the usual sound for
headphones. No program ever used that, so the processor would do it.

**In step with the picture.** Headphones play later than speakers, usually by 100
to 300 ms (a guess). [PipeWire](https://gitlab.freedesktop.org/pipewire/pipewire/-/blob/master/spa/plugins/bluez5/bluez5-dbus.c)
counts with 125 ms when headphones do not tell it. People notice sound that is
about [125 ms late](https://www.itu.int/rec/R-REC-BT.1359). Lumo can show its own
movies later by the same time. For HDMI no way was found to hold the picture
back, so voices and lips would not fit there.

### Which software

| Choice | License | Fits? |
| --- | --- | --- |
| [BlueZ](https://github.com/bluez/bluez), the usual one for Linux | GPL and LGPL | **No.** It works through Linux's own Bluetooth, and current versions need a newer Linux for keyboards and gamepads. |
| [BTstack](https://github.com/bluekitchen/btstack) | Only for personal use | **No.** That does not go together with the GPL. |
| [TrouBLE](https://github.com/embassy-rs/trouble), in Rust | MIT or Apache 2.0 | **Possible** for Low Energy. The owner decides about a new dependency. |
| Our own | GPL | **Yes** for the way to the radio, the same that `lumo-net` uses to send Wi-Fi's firmware, and for classic links, where nothing free fits. |

## The first step on a TV

On December 29, 2026 the owner approved this [first wired check](roadmap.md#bluetooth).
All other work stays in the emulator.

1. **Look only.** Linux's own list shows whether the radio runs, and whether its
   Bluetooth part is there and free. No command goes to the radio.
2. **Ask seven questions, once.** A small program of ours asks the Bluetooth part
   for its version, the commands it knows, what it can do and how much data it
   takes, the last two also for Low Energy, and which roles it can have at the
   same time. Then it lets go. Nothing is sent or received on the air, nothing
   pairs, no driver is loaded, nothing is stored and no address is read. The
   program runs in the emulator first. On the TV the network cable is plugged
   in, and Wi-Fi is checked before and after.

## What remains

1. Start with keyboards, mice, remote controls and newer gamepads over
   Bluetooth LE. Headphones and a direct phone connection come later.
2. Give the emulator's radio several Low Energy links, and classic ones before
   anything is built for them. Today it has one Low Energy link. Confirm event
   delivery and uninterrupted Wi-Fi before treating four simulated peers as a
   hardware target.
3. Keep remote enrollment exclusive to Lumo. Owner removal now survives
   a [complete virtual TV restart](#complete-tv-restarts) with separate
   lab storage. Choose protected key storage for the TV. Confirm
   that accessories lose focus on app exit, standby and input changes.
4. Add Android Bluetooth support in [Lumo Remote](https://github.com/Dragonswithin/lumo-remote)
   when the TV transport is ready. Retain the current API and avoid
   background polling. Measure phone power use on the actual client
   before claiming a battery improvement.
5. Measure what a connected device costs Wi-Fi and Cast.

The physical radio, boot settings and installed services were left
unchanged. The public lab requires no TV, Bluetooth hardware or vendor
files.
