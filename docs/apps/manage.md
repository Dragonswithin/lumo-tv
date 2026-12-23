# manage — SmartCast manager (frozen Django control plane)

`manage` is the program that actually serves the TV's control REST API.
It is a frozen **Python 2.7 / Django 1.7.x** application (Django REST
framework, flup FastCGI, django-corsheaders) with `AWSIoTPythonSDK`
(DeviceShadow, Thing Jobs), `boto3`, `sentry_sdk`, `pychromecast`,
`zeroconf`, `google`, `yaml`, `requests`, `urllib3` and `cryptography`
bundled. The embedded module table lists 294 django modules, 125
botocore, 86 requests, 66 cryptography, 33 rest_framework, 29
AWSIoTPythonSDK, 28 boto3, 26 urllib3, 26 sentry_sdk and smaller counts
of the rest. The Django line is pinned by the binary's own markers:
`MIDDLEWARE_CLASSES` settings (removed in Django 1.10),
`django.core.urlresolvers` imports (moved in Django 2.0) and embedded
error strings linking `docs.djangoproject.com/en/1.7/...`; Django 2.x
also does not run on Python 2.7 at all.

## Binary format: embedded marshal code objects

The bundle is not a PyInstaller archive. It embeds **standard CPython
2.7 marshal code objects** concatenated in a `.data` section (file
offset 0x215000, ~16.4 MB): 1113 distinct modules, separated by 0–3
zero padding bytes. Each stream is a complete top-level code object, so
a valid `.pyc` is just the 2.7 magic (`03 f3 0d 0a`) plus a zero
timestamp in front of the raw bytes. All 1113 load cleanly under xdis,
and the 252 Vizio `SCPL_FREEZE_SRC` modules decompile with uncompyle6
(235 clean, 15 partial, 2 errors — one of which is a vendored public
library). That recovers **42,414 lines** of Vizio control-plane source,
kept in the private research repo.

## What the manager does

The [Lumo Home guest comparison](../changes/home.md) replaces this
program in one disconnected image. The stock launcher also expects a
startup callback and ongoing health replies from its manager. A working
key request alone is insufficient to keep the service running.

At every start the original also writes [two files for the browser](browser-stacks.md#remote-keys).
They decide whether volume and mute come back from there. No request
asks for them, so a replacement that only answers requests loses these
keys.

The [input read test](../changes/home.md#native-input-control)
used the guest web server, Lumo's manager and the TV platform in
one boot. It read power and HDMI-1 before and after the Home session.
Three additional local reads were refused. A successful test with
one paired fixture cannot establish compatibility for those callers.
In a separate [switching test](../changes/home.md#direct-hdmi-switching),
the manager changed inputs twice without issuing an infrared input
key. Each selection agreed with both the new list and the on-screen title.

The TV's HTTPS front end passes requests to the application through
FastCGI. Device state, source selection, Settings and remote keys use
different operations. In the [Exit comparison](../remote.md#exit-on-the-m60-d1),
the TV acknowledged two different key codes. Only the native Exit
code closed the menu. Check the resulting screen as well as the reply.

The manager includes support for device configuration, notifications,
casting, discovery and error reporting. A library being present does
not establish that a feature ran during an observation. Keep account
material, reporting destinations and device configuration private.

## Control-plane architecture (recovered)

The routing table recovered from `urls.py` shows one Django REST
Framework view per device concern. Every handler is an `APIView` with
the same authentication class and follows the same shape: validate the
URI against a resource tree, dispatch through a proxy to the native
layer, reply with headers the front end expects.

| Route family | Handler | Concern |
| --- | --- | --- |
| `menu_native/`, `menu_grouped/` | MenuNative, MenuGrouped | Settings menu reads/writes |
| `key_command/` | KeyCommand | Remote key injection (`KEYLIST`) |
| `state/`, `system/`, `uli/`, `pin/` | State, System, ULI, SystemPIN | Device state and system properties. `state/device/deviceinfo` needs no pairing and includes VIZIO's number for the TV and its advertising number. |
| `pairing/`, `bluetooth/`, `bluetooth_headphone/` | Pairing, Bluetooth views | Phones that pair with a PIN, the sign-in of the TV's own programs, Bluetooth sessions |
| `homekit/`, `airplay/` | Semaphore | Casting gates |
| `app/`, `event/`, `factory/`, `autocal/`, `oobe/` | App, Event, Factory, AutoCal, OOBE | App launch, events, factory paths, first-run |
| `audio/`, `voice/`, `conjure/`, `inscape/`, `dlm/`, `cm/`, `config/`, `locker/` | per-domain views | Audio tree, voice, browser, analytics, DLM, config |
| `scpl/*` | dev tools | Binary install, API test, logs, profiler, health, websocket |

Authentication (`V2SCPAuthentication`) enforces a token unless the URI
is in an exemption set; it also reads `VIZIO-VOICE-SOURCE` and
`VIZIO-SMARTCAST-SOURCE` request headers to identify the caller. CORS
is wide open (`Access-Control-Allow-Origin: *`), and the settings carry
`ENFORCE_AUTH_TOKEN` / `REQUIRES_LOCALHOST_TOKEN` knobs that a
development configuration turns off. The proxy layer picks a real
backend (`ProxyDSL`) or a mock (`ProxyTest`) from settings, and keeps a
small do-not-log list so WiFi passwords, AirPlay passwords and remote
logging never reach the request log — deliberate secret handling worth
noting, and a reminder that anything the manager logs is sensitive.

## How it answers a phone

Measured in the disconnected guest with the original manager. [Lumo's
answers](../phone-api.md) were compared with these.

**Settings.** The manager has the names, ranges and choices. The values belong
to the TV's main program, [`sysapp`](sysapp.md). Every entry has a number, the
32-bit FNV-1a hash of its path, its value and whether it can be used. A change
must repeat the number that the phone has seen. The manager reaches the values
through a library of the TV, and three things about it matter to any
replacement:

- **Its reset call damages memory** that the TV's programs share. After one
  reset and two more changes the manager ends, and a restarted one ends too
  until the TV restarts.
- **It prints its own messages to standard output,** with the values in them. A
  helper program must not use that as its channel.
- **A failed read can still carry the TV's reason,** such as a color table that
  is blocked at the moment. That reason is what the phone gets.

**Keys.** The manager checks each key against its table and hands the list to
`sysapp`. It leaves out keys that it does not know.

**Apps.** A phone names an app by a kind and a number. The manager then

1. replaces apps that have moved to another kind, such as those of the TV's
   older browser,
2. looks up the web address in VIZIO's list, a file that it downloads,
3. checks that the terms for apps have been accepted and otherwise opens
   VIZIO's home screen, still reporting success,
4. pauses the recognition of the picture for apps and starts it again for HDMI,
5. hands the app to `sysapp`, which opens it and changes the input.

It adds start parameters for Netflix and YouTube only on certain chips. The one
in the M60-D1 is not among them.

**Pairing.** The manager makes the PIN and hands it to the TV, which draws the window.
It takes one phone at a time for two minutes and allows three wrong PINs. The list of up
to 30 phones is a file with their names and keys in plain text. A phone that asks to
pair again loses its old key with that request, not only after the new PIN.

**The TV's own programs** use the same interface from the TV's own address. They sign in
with a word that the manager leaves in a file at each start, and share one key. The
[network announcement](mdns-app.md) is one of them.

**What the TV hands over.** The TV asks its manager for a sign of life every ten seconds.
It also tells it about each change of input, app and power. Two things it leaves to the
manager completely: what the Home key of the TV's own remote opens, and apps that were
not started by a phone, such as those behind the remote's app buttons.

## Why the manager changed

Two loops checked for work every 10 ms on the reference firmware.
The event worker now waits for an event or shutdown. The socket
listener can wake for traffic or queued work and retains a timeout.
In matched HDMI-1 observations the manager's share of all four CPU
cores fell from 1.913% to 0.950% to 0.451% across the two changes.
The [earlier measurement and build guide](../../guides/m60-d1-follow-up/README.md)
explains the stages and limitations. The December 20 launcher and
Settings comparisons kept the modified manager in place.
