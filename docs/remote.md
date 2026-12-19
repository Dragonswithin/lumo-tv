# Lumo Remote connection contract, version 1

This is the protocol of the **open M60-D1 guest**. The lab uses an
isolated LAN and two software Bluetooth radios. Neither is reachable
from a physical phone. No Android app or physical TV has been verified
against this build. See the [virtual phone](../lab/phone.py) and
[virtual radio](../lab/radio.py) for the exercised client.

## First screen

On the TV, Volume + and Volume − move between Wi-Fi and Bluetooth.
Input opens the highlighted method. Pressing Input again returns to
the choices and invalidates the PIN. A phone cannot select a method
for the owner. Infrared is optional after pairing.

## Bluetooth LE

**Bluetooth phone pairing is exclusive to Lumo TV.** The client should
offer this method only for Lumo firmware. Do not fall back to advertising
a stock proximity packet or probe a stock VIZIO set.

The TV is the peripheral and L2CAP server. The phone scans as a central.
Use the service **data** field in the advertisement. A name or address
alone cannot identify the TV. The friendly name in the optional scan
response is `Lumo TV`.

| Field | Value |
| --- | --- |
| AD type | `0x21`, Service Data with a 128-bit UUID |
| Service UUID | `11ff7c4e-f298-4797-8ef8-142ae9576cd3` |
| UUID on the air | `d3 6c 57 e9 2a 14 f8 8e 97 47 98 f2 4e 7c ff 11` |
| Payload byte 0 | `01`, protocol version |
| Payload bytes 1 and 2 | Dynamic LE PSM, unsigned little-endian, `0x0080` through `0x00ff` |

For example, service data `01 80 00` means version 1 and PSM 128.
The entire AD structure in that example is `14 21 d3 6c 57 e9 2a 14 f8 8e 97 47 98 f2 4e 7c ff 11 01 80 00`.
Reject an unexpected length, version or PSM. Discover the PSM again
on reconnect. A filter limited to the service UUID list can miss this
advertisement.

On Android the corresponding APIs are
[ScanRecord.getServiceData](https://developer.android.com/reference/android/bluetooth/le/ScanRecord#getServiceData(android.os.ParcelUuid))
and [BluetoothDevice.createInsecureL2capChannel](https://developer.android.com/reference/android/bluetooth/BluetoothDevice#createInsecureL2capChannel(int)).
The proposed client opens an unbonded LE credit-based channel, connects,
then uses TLS over the bidirectional stream. No GATT characteristics,
system pairing code, Wi-Fi credentials, stock proximity service or
IP route are involved. This is an application pairing protocol. The
lab does not establish over-the-air security or physical compatibility.

Create one channel per HTTP request. The underlying LE connection may
stay up. Respect negotiated transport sizes and join partial reads.
The guest's receive MTU is 672 bytes. The guest advertises while Bluetooth
setup is selected and keeps the service available for the paired phone.

## Wi-Fi

A phone on the same network would use TCP port `7345`. The isolated
test guest uses `10.0.2.15` on its wired virtual LAN. The lab helper
passes a connected stream to the virtual phone. No host port is exposed.
This exercises the network API without an access point or Wi-Fi driver.

## Shared TLS and HTTP

Use TLS on both transports, server name `lumo.local`, then HTTP/1.1
with `Host: lumo.local` and `Connection: close`. Each PUT has a JSON
object and a decimal Content-Length. The maximum header and body sizes
are 4096 bytes each. Read the whole response and let the server close.
Check `STATUS.RESULT` in the JSON, including for an HTTP 200 response.

1. During an owner-initiated pairing, read `GET /state/device/deviceinfo`.
   Expect `ITEMS[0].VALUE.NAME` equal to `Lumo TV` and `SETTINGS_ROOT`
   equal to `tv_settings` in the same object. Pin the first certificate
   before any pairing or authenticated request. Reject changes.
2. Send `PUT /pairing/start` with `DEVICE_ID` and `DEVICE_NAME` as
   non-empty strings, each at most 128 UTF-8 bytes. Keep the same identity
   throughout. Save `ITEM.CHALLENGE_TYPE` (integer 1) and
   `ITEM.PAIRING_REQ_TOKEN` (integer). The PIN appears only on the TV.
3. Send `PUT /pairing/pair` with the same identity, both returned
   fields at the top level and `RESPONSE_VALUE` as a four-digit **string**
   including leading zeros. The challenge lasts 90 seconds. Three
   incorrect PINs end it and pause new requests for 90 seconds.
   To abandon a pending request, send `PUT /pairing/cancel` with the
   identity. An expired or cancelled request cannot be reused.
4. On `SUCCESS`, use `ITEM.AUTH_TOKEN` as the `AUTH` header, only
   to this TV over the paired transport. Keep the token out of logs,
   screenshots and diagnostics. A new successful pairing replaces the
   previous phone. The guest holds pairing and its TLS identity only in
   RAM. A cold start requires explicit new pairing.

The main results include `SUCCESS`, `BUSY`, `PAIRING_DENIED`, `BLOCKED`,
`MAX_CHALLENGES_EXCEEDED`, `INVALID_AUTH`, `INVALID_PARAMETER`,
`INVALID_HASHVAL` and `NOT_SUPPORTED`. A request received on the other
transport cannot complete a pending pairing or use an existing token.

## Control check

After pairing, send `PUT /key_command/` with the following body to move
one input to the right. Then use the same request with code 2 to select it.

```json
{"KEYLIST":[{"ACTION":"KEYPRESS","CODESET":3,"CODE":7}]}
```

Read `GET /menu_native/dynamic/tv_settings/devices/current_input`.
Starting from a new guest, `ITEMS[0].VALUE` should now be `HDMI-2`.
The [key mapping](../m60/init/tv.rs) and [API implementation](../m60/init/remote.rs)
define the supported subset. The selected input is application state.
There is no live HDMI video in this test.
