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

## What the manager does

The TV's HTTPS front end passes requests to the application through
FastCGI. Device state, source selection, Settings and remote keys use
different operations. In the [Exit comparison](../remote.md#exit-on-the-m60-d1),
the TV acknowledged two different key codes. Only the native Exit
code closed the menu. Check the resulting screen as well as the reply.

The manager includes support for device configuration, notifications,
casting, discovery and error reporting. A library being present does
not establish that a feature ran during an observation. Keep account
material, reporting destinations and device configuration private.

## Why the manager changed

Two loops checked for work every 10 ms on the reference firmware.
The event worker now waits for an event or shutdown. The socket
listener can wake for traffic or queued work and retains a timeout.
In matched HDMI-1 observations the manager's share of all four CPU
cores fell from 1.913% to 0.950% to 0.451% across the two changes.
The [earlier measurement and build guide](../../guides/m60-d1-follow-up/README.md)
explains the stages and limitations. The December 20 launcher and
Settings comparisons kept the modified manager in place.
