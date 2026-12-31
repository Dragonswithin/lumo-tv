# Bluetooth LE input and phone transport

This optional child of Base connects to keyboards, mice, controllers
and remotes. It uses the kernel's USB interface and a userspace LE
central. It can also carry one phone connection. It has no IP port,
command shell or independent UI.
The lab uses synthetic devices on an isolated controller.

## What crosses the boundary

Base owns the on/off choice, the TV screen and USB device selection.
With both choices off there should be no child and no USB claim. At startup
Base passes a private stream on descriptor 0, a preclaimed USB interface
0 on descriptor 3 and a private working directory. Run under a dedicated
non-root user with no network, a private writable directory and read access
to the kernel's random source. Switching both off closes the service. The USB
interface belongs to that session only.

Every start first stops scanning and cancels an outstanding connection.
The worker keeps only numeric live handles on a private volatile mount,
separate from bond storage. It disconnects those handles after a restart,
drops data on unknown connections and removes handles on disconnect. If
the child dies abnormally, Base launches one sandboxed cleanup process,
even if the owner has just switched the service off. It never restarts a
failed cleanup. An empty marker survives the loss of Base itself. The
next Base checks for it even when Bluetooth is off, without accessing
the USB interface when the marker is absent. Only a clean worker exit
removes this marker. The next normal start repeats the controller checks.

The reader keeps sixteen 16-byte event reads and four 512-byte ACL
reads queued on the claimed USB interface. It submits a replacement
before handling each completion and delivers each endpoint in order.
With no partial record or missing completion the reader sleeps until
data or shutdown. A private eventfd created before the sandbox
wakes the reader at shutdown to cancel and reap outstanding requests.
Only descriptor 3 can submit, cancel or reap USB requests.

The interrupt read size is fixed at 16 bytes. The exit report splits
length mismatches by expected and actual piece size and by the time
since the previous piece reached the reader (under 2 ms or longer).

A one-byte interrupt transfer at an event boundary cannot contain an
event header. The reader drops just that byte and counts whether the
previous event ended on a full 16-byte packet. The two totals let a
search show how often this follows a full packet and how often it
happens elsewhere. A one-byte tail within a report stays part of it.
The 512-byte bulk endpoint keeps its own framing. With a 27-byte LE
payload and a four-byte header, this radio never fills that endpoint.

The worker accepts empty USB transfers between or within packets on
both endpoints. It backs off on an empty read, and fails after a full
second of consecutive empty reads. Following an interrupted partial
packet it looks for a new header only at a transfer boundary. A count
of discarded partial records is separate from unrecognized events.

For an interrupted event, the next transfer should contain 16 bytes
or the remaining length, whichever is smaller. A matching transfer is
always data. At a different length a complete, validated event can
pass through immediately while the original waits for its next part.
When the controller accepts a new connection request after scanning
has ended, the reader drops any unfinished advertising report. This
keeps the connection event separate even if its first 16 bytes would
otherwise fit that report.
Bulk ACL transfers use their own framing. On either pipe, 100 ms
without progress discards an unfinished record or skips a missing
completion. Already queued reads are processed before this check.

Search reports the active listening share until the controller confirms
Stop. The worker repeats a missing scan setting, enable, disable or
connection cancellation once after two seconds, using the same pending
command. A refusal of an enable never counts as success. Command
Disallowed on disable or cancellation means the operation has ended.
The worker never repeats a connection request this way.
A newly selected device gets up to three attempts within 15 seconds.
Each attempt waits at most five seconds for a link. The 250 ms pause
between attempts is part of the same 15 seconds. A failed connection
completion or a Create command disallowed just after scanning allows
another attempt. On timeout the worker first cancels the pending
request. A different device cannot take its place.

If the link of a new pairing is lost before the device is secured, the
worker looks for the same address for ten seconds and tries once more
before the TV reports a failure. It doesn't after digits were shown or
the pairing was refused. Each failed new pairing gives Base one log line
with the step, the reason and the controller's code, and nothing that
names the device.

At exit a private pipe carries a fixed record to Base. The log names
the failure site, last command, controller status and retry count. Events
and ACL each have counts of complete records, empty transfers, discarded
fragments and skipped records. Other totals distinguish interleaved
events, wrong lengths and idle expirations on the two pipes. Up to
eight links retain the last interval,
latency, supervision timeout, elapsed seconds and disconnect reason.
Panic reports use a fixed source file list and a line number. No
packet, device identifier, key or worker text enters the log.

If an interrupt continuation has the wrong length, a second line counts
the first eight distinct combinations. Each group gives the event code,
LE subevent, advertising report count, announced and received byte
totals, tail match and frequency. Numbers are decimal. Unused fields
are zero. Both totals include the two-byte event header. Received bytes
include the unexpected piece. A tail match of 1 means that a short
piece has exactly the announced length modulo 16. Further combinations
still contribute to the overall wrong-length count.

The connections line counts successful writes of LE Create Connection
(`200d`) and LE Create Connection Cancel (`200e`), including a repeated
cancel and the initial cleanup. It gives the last outgoing Connection
Complete status in hex and the milliseconds from that attempt's write,
including failures. A command acknowledgement alone leaves the completion
unchanged. An incoming phone connection does not use the outgoing timer.
The last Create command status also gives the number of command credits.
Zero means the host must wait for more credits before sending even a
cancel. The count of zero-credit replies covers the entire worker run.

The input wire format is [line's private socket](../line/src/radio.rs).
The menu must show pairing digits on the local screen only, clear them
as soon as requested or if the service ends, and never mirror this stream
to logs, the phone, a web page or an assistant. Dropping a connection
cancels the device's live input. Each app decides whether it accepts
controller reports.

A 30-second search lists at most eight HID devices. Only a person starting
Search requests scan responses, for 90 ms every 120 ms. A name that
arrives later updates the same row. Starting another search clears all
earlier results. After enabling input, losing a connection or selecting
Reconnect, passive listening takes 30 ms every 120 ms for 30 seconds,
then 10.625 ms every 640 ms. A person selects a device before the first
connection. The service checks the encrypted link and the HID report map
before saving a new device. It reads each
report ID from the corresponding Report Reference and uses the map for
its fields. Battery information is optional.
A field or application collection the service doesn't understand only
loses itself, and so does a report that can't be read or subscribed to.
A device is refused when the map's bits can't be counted, a limit is
passed or nothing usable is left. The pairing log line says which.

Each HID connection starts at 15 ms with zero latency and a four-second
supervision timeout. After reading the report map the TV asks once for
11.25–15 ms for a pointer or controller, or 15–30 ms for a keyboard.
A preference from the device during setup takes precedence. The TV
chooses the shortest interval shared by the request and 11.25–50 ms.
It allows up to 44 skipped events. The timeout must exceed twice the
selected interval multiplied by one more than the latency. The idle
worker sends no interval probes.

A peripheral can also act as an attribute client. From the start of
each input link the worker answers discovery with one Generic Access
service and a read-only device name, `Lumo TV`. It continues receiving
reports during discovery.

Three devices may be remembered and connected together. The service
retains a private, static random LE address in `identity` and the library's
bond information in `bond-0` through `bond-2`. Each file is private to
the service user. Use the Remove action to delete a bond. Absence never
removes one. Each device gets at most three automatic reconnect attempts
in a sliding minute, including across a service restart during that boot.
Two consecutive explicit lost-bond or authentication errors stop
automatic attempts. A timeout leaves the device asleep. Remove and pair
again to replace a rejected bond. Changing the name only changes the
local label. Clear it to use the device name again.

The optional `remote` mode inherits a [second private
stream](../line/src/transport.rs) on descriptor 4. Base supplies the
two switches and the panel state. With input off or the panel asleep
the worker disconnects input devices and stops scanning. The phone
can still contact the TV. Turning off the phone transport stops that
link and its advertisement. Starting with just input enabled leaves
advertising alone, except when a volatile marker requires cleanup.

The phone sees only LE flags and the Lumo service UUID. The private
static address is stable. Legacy advertising runs every 100 ms for
30 seconds after enabling it or changing panel state. It then runs every
250 ms while awake and once a second in Quick Start standby.
Discovery normally scans and advertises concurrently. A controller that
refuses the second enable with Command Disallowed switches to alternating
discovery for this worker run. Scanning then takes 400 ms turns, with
400 ms of fast or awake advertising, or 1,200 ms of slow advertising, between them. Existing
connections remain active throughout. No reset is needed.

One additional LE link accepts one credit-based L2CAP channel at a time
on PSM 129. A fresh channel number keeps late writes off the next channel.
The 245-byte receive MTU fits the existing packet pool. Each private
stream frame carries at most 512 bytes, split at the peer's limits.
The listener stays registered between channels. Allow eight seconds for
the first channel and for a replacement after an authenticated visit.
Phone Control sends a recognition bit with its private replies to Base.
An unrecognized channel ends its link. Three such visits in a row cause
a two-second pause. The controller must confirm disconnection before
the slot becomes available again. Allow the negotiated supervision
timeout plus one second for that confirmation. Input devices continue
working through the wait. On each new phone link the TV requests
15–30 ms with zero latency and four seconds for supervision. The
phone has the last word and the TV does not repeat the request.

The phone service terminates TLS from the first byte. The worker has no
access to its certificates or application messages. The LE transport
itself is unencrypted, does not bond and has an empty ATT table so a phone
can complete its automatic MTU and discovery requests. Never use this
channel without TLS. The [pairing refusal](remote-pairing.patch) runs only
in this worker's peripheral role. Incoming pairing requests get the
standard Pairing Not Supported response without entering the HID pairing
state machine or accessing an input device bond.

The separate `listen` mode requests a single ten-second passive scan.
It does not load the normal host stack, touch bond storage or open
connections. Its only result is an aggregate advertisement count.

## Dependencies and isolated checks

[Cargo.lock](Cargo.lock) pins [TrouBLE 0.8.0](https://github.com/embassy-rs/trouble)
and [bt-hci 0.10.1](https://github.com/embassy-rs/bt-hci).
Both offer MIT or Apache-2.0. See the [Embassy notice](LICENSE-Embassy).

Use `make fetch-bluetooth` to fetch just these locked sources. In an
offline update of a compatible TV, use `make build-part-update PART=bluetooth
BLUETOOTH_ACTION=add HUB_BASE=ARCHIVE OUT=NEW_FOLDER`. Choose `update` for
an installed program or `remove` for removal. Remove saved devices from
the menu first if their bonds should also be forgotten. Adding or updating
the optional program also works with `PART=base-hub-network`. Without a
Bluetooth action, that build keeps the installed extras as they are.

For each build, run `python3 -BI bluetooth/prepare.py VERIFIED_VENDOR PRIVATE_VENDOR`
with Cargo's verified, versioned package directories. Point this package's
offline Cargo source replacement at the private directory. Preparation
verifies the upstream version and file digest and patches a disposable copy.
The shared source directory stays unchanged.

- [controller-privacy.patch](controller-privacy.patch) makes controller
  privacy commands conditional on support and actual need.
- [linux-start.patch](linux-start.patch) supplies entropy from the Linux
  kernel, omits controller reset and requires an explicit local address.
  The transport also refuses a hardware address read, firmware commands
  and reset.
- [host-matching.patch](host-matching.patch) keeps peer matching on
  the host for this 4.1 radio. The E5 controller also omits one
  resolving-list command. In that model a list removal (0x2028)
  received no completion and the next connection timed out. The service
  never sends controller list commands.
- [legacy-notice.patch](legacy-notice.patch) reports the library's early
  rejection of a legacy-only peripheral through its existing pairing
  failure event. A person must explicitly confirm before a new attempt.
  The refusal and the normal authentication procedure remain unchanged.
- [intervals.patch](intervals.patch) keeps L2CAP response identifiers
  equal to the request's and uses a single controller reply for a link
  layer request. It limits the peripheral-only fallback to that role.
  The transport delivers status and command credits for those replies
  to bt-hci's status-only handlers, dropping the unused returned handle.
- [privacy.rs](tests/privacy.rs) models a 4.1 controller at startup with
  a saved bond and checks both refusal paths. Unit tests also exercise
  bounded parsing and restart limits.
- [usb.rs](tests/usb.rs) feeds both ordered and reversed completions
  through the queued reader. Run `cargo test --test usb -- --ignored
  --exact interleaved_traffic` in the prepared Bluetooth crate for
  12,000 split reports, each with a short event between fragments.
- [virtual.py](tests/virtual.py) drives synthetic peripherals on the
  offline E5 controller. For the host-only test, put E5, the project's
  `home` directory and the locked `sources/phone` on `PYTHONPATH`, build
  the `bridge` example and pass its absolute path to the script. The
  example uses a private datagram pair in place of USB. With `LEGACY=1`
  the script exercises the explicit warning and confirmation flow.
  `BURSTS=1` checks the aggregate delivery of encrypted mouse reports
  arriving in batches of 5 to 32. The worker lets the notification
  listener run every four queued data packets, before the next burst
  can overrun the eight-entry GATT queue. The ARM lab calls
  `run(radio, start)` with its isolated guest launcher.
- [att_peer.py](tests/att_peer.py) checks service discovery initiated by
  the mouse after encryption and again during a burst of notifications.
  The simulated peer disconnects if its request times out.
- [intervals.py](tests/intervals.py) takes the same host arguments.
  It checks the initial and adapted mouse settings, both request
  procedures and the latency and timeout boundaries.

- [remote.py](tests/remote.py) uses the same host invocation with a
  virtual phone and a temporary local TLS certificate. It checks three
  encrypted HID devices alongside one unpaired phone, ATT and pairing
  replies, repeated TLS channels, stale writes, an idle minute, standby,
  advertising interval changes and clean shutdown. Append `--scan-first`
  or `--advertise-first` to exercise the two discovery refusals and the
  four links after switching to alternating discovery. No real radio is used.
  Use `--limits` for idle links, unrecognized channels and beacon timing,
  and `--reopen` for 200 immediate channel changes on the same link.
  Use `--preferences` for a phone that refuses to change its timing.
  Use `--departures` to check a 125 Hz mouse while six phone disconnect
  confirmations are delayed by five or twenty seconds each.

## Proposed upstream change

**Avoid requiring LE controller privacy for a host that did not request it**

With the security feature enabled, a controller predating LE controller
privacy returns Unknown HCI Command for Set Resolvable Private Address
Timeout (0x202e). Restoring saved bonds can also trigger Set Address
Resolution Enable (0x202d) during resolving-list synchronisation.

Set the timeout only when the host enables local privacy. If local privacy
is off and disabling address resolution returns Unknown HCI Command, skip
the controller list update. The existing host-side peer matching remains
available. Continue to report all other controller errors and propagate
failures when the caller enabled privacy. The regression test exercises
unsupported commands, explicit privacy and hardware failure separately.
