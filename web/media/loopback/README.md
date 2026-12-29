# Testing Litefin over HTTPS inside one M60 guest

By default the movie alone comes over HTTPS. A separate
[PlaybackInfo test](#playbackinfo-before-the-movie) also exercises one
metadata POST. The library, title, profile and
poster art still come from the offline mock. The app has no configured
account or network permission. The guest has no network connection to
the host or to another machine. Use this test only with the disposable
card and the [clocked player](../README.md).

## What changes

Compare `platform-clock-litefin-direct` with `platform-clock-litefin-https`.
The [app builder](../../gpu/tests/litefin/build.py) removes the movie from
the app and supplies one fixed loopback URL. Only the media policy and
the mock's direct play path change. All publisher modules stay identical.
JavaScript cannot fetch the file. The player uses its HTML media element.
WebKit checks the certificate and selects the byte range.

The separate `platform-clock-litefin-stream` mode uses the same URL,
app, certificate checks and server. It selects playbin3 and keeps
GStreamer buffering in memory. WebKit can otherwise ask playbin3 to
download to an unavailable temporary directory even when the WebKit
media disk cache is disabled. The [fixture hook](stream.h) observes
only a playbin3 source with the exact generated clip URI. It clears
the source's download flag and leaves its buffering policy unchanged.
It detaches when the source changes URL or leaves the player. It grants
no file or network access. The [host test](test_stream.c) exercises
the hook on inactive elements without any URI handler. The normal
viewer, ordinary test sink and other playback modes exclude this hook.

A [temporary launcher](prepare.py) is generated from reviewed source
inside the test build. It still rejects online packages, profiles and
other app IDs. It opens no resolver file. Before using the normal WebKit
network worker it [creates a new network namespace](launcher.h), brings
up only loopback and mounts one temporary issuer certificate for that
worker. The UI and Web processes still have independent network
namespaces and the original socket restrictions.

The default [test helper](server.rs) serves only `https://127.0.0.1:18443/clip.mp4`.
Its root contains a pinned synthetic file, temporary server certificate
and key, the helper and read-only random devices. It has a separate
unprivileged identity, no supplementary groups and no inherited browser
channels. It checks the pipe, privileges and interfaces before binding.
This guest creates an unaddressed, down `sit0` device. Only its exact
link record is allowed alongside loopback. An address on that device,
a different interface or an active tunnel stops the test.

The helper verifies the clip digest before listening. It accepts GET
and HEAD for one path and one host. It supports a single byte range,
closes each connection and stores no session data. It has an
eight-second connection deadline, 256-connection ceiling and four-minute
lifetime. It dies with the launcher. No serving code, issuer, key or
movie goes into a product download.

## Prepare and check

Use private `project_step.py` scratch throughout. `build.sh --host`
runs the in-memory Rust checks without listening. For ARM, select the
same musl cross environment, vendored sources and generated media tools
as the other Web tests. Run from the root of the public checkout.

```sh
bash web/media/loopback/build.sh --arm
```

The output `$TMPDIR/loop-assets` has only the helper and numbered clip.
Build the [guest trial](../../gpu/tests/gst/README.md) with
`LUMO_VIDEO_LEAD_MS=24` and mode `platform-clock-litefin-https`.
Use the matching controller, the 720p movie window and 1080p publisher
controls. The shared picture variant is optional. Omit the network
service, phone server and Cast from the offline test image.

From the root of the private step with the image source in `os` and
the app at `os/lab/fixture.lwa`, run
`bash "$repo/web/media/loopback/stage.sh" --trusted` before creating
the virtual card. Repeat with a fresh card and `--untrusted`.
The certificate is valid only on the first virtual day of 1970,
matching the guest clock. The second case gives WebKit a different
issuer. No clock setting or trust exception is needed. Only the
temporary leaf key reaches the disposable card. Each issuer key is
removed before boot.

In the trusted case use OK, Back near four seconds, then OK on the
same title. Require the initial whole response, a nonzero 206
response, visible resume within one second, both audio taps,
the last frame and the browser end event. In the rejection case
require a connection attempt and a player error before any picture
or media response. Verify the original input, helper and worker
shutdown and original reference checksum. Delete the guest and its
build inputs. See the [recorded results](../../../docs/changes/web-streaming.md#one-file-over-https).

## One slow response

Use a fresh private step and guest for each build. Keep the launcher,
controller, generated file and trusted issuer procedure the same.
Play through the end without pressing Back. Choose at most one extra
hold argument to `bash web/media/loopback/build.sh --arm`.

| Extra argument | First byte held | First frame held | Video delivered | Audio delivered | Hold |
| --- | ---: | ---: | ---: | ---: | ---: |
| None | — | — | Whole file | Whole file | None |
| `--stall` | 34,668 | 48 | 2.000 s | 2.005333 s | 4 s |
| `--midpoint` | 73,217 | 120 | 5.000 s | 5.013333 s | 6 s |

The table assumes a full GET. Both offsets begin keyframes in the pinned
clip, with silence in the audio at each boundary. The later cut provides
five complete cues and more time to start playback before the pause.
The first GET containing the selected byte flushes the preceding bytes
through TLS before waiting. HEAD and ranges missing that byte leave the
hold available. A failed flush can be retried. Once the wait starts,
an early close ends it and reconnecting cannot trigger a second wait.
The eight-second deadline includes handshake, transfer and wait.

For the later cut, look for `lab https hold start 73217 6000` followed
by `lab https hold end <elapsed-ms> complete`. A `closed`, `timeout` or
`error` result means the hold did not complete. Record the first visible
number, per-track pause and play order, number gaps, final number and
cue offsets at both outputs. If the first visible picture followed the
hold, this tested startup. To establish a mid-movie refill, check that
pictures advanced before the buffered media ran out, paused while the
server was holding data and advanced again after release. Verify the
normal error and exit paths, including a visit in which the movie layer
never opened.

In the private panel harness, run `tools/web_stream_check.py startup`
with `--stall`. Run `midpoint` and `exit` separately with `--midpoint`.
These are modes of the checker, not arguments to Litefin. The checker
compares the server log, both decoder state sequences, the virtual
panel and two audio taps. It requires the original HDMI input and no
remaining Web worker after each visit. The Exit case observes past
the scheduled release. Any nonzero optical sample or movie-route
speaker sample from the settled hold fails. After a confirmed return
to the HDMI delay, the test reports any pre-amplifier residual separately.
It must stay within the quiet peak before the hold, both peaks must be
below one ten-thousandth of full scale and the amplifier must stay muted.
See the [guest measurements](../../../docs/changes/web-streaming.md#repeating-the-interruption-with-the-integrated-guest).

Use `--host` in place of `--arm` with the same optional argument to run
the request and timing tests without a listener. Only the build selects
the delay. The page and requests cannot change it.

## PlaybackInfo before the movie

Keep the ordinary streaming control. In a second private build run
`bash web/media/loopback/build.sh --arm --playback-info --midpoint`
and select `platform-clock-litefin-info` with the same video lead.
Use `--host --playback-info` for the parser checks without a listener.
The handler is built only in the scratch copy of the manifest. It
never changes the phone service.

This mode exercises WebKit's fetch and media transports independently.
The mock still supplies the library and login. For Sample 01 the
adapter verifies the client request and sends a fixed synthetic
[profile](profile.json) with the requested start time to a single
loopback path. It forwards no URL, cookie, login or request headers
from the client. WebKit handles the CORS preflight. The [handler](info.rs)
requires the app origin and exact body structure. It returns a single
[source](source.json) and closes the connection. The media element
then requests the generated clip. All other routes stay local to the
mock. There is no connection to a household server.

On a fresh trusted card, wait for Details, start the movie and press
Back during the muted pause on frame 58. Require the server to see
the socket close before its six-second wait finishes. Stay on Details
past the original deadline. Press OK once and check the fresh range
response, the complete resumed picture sequence and both cue taps.
On a new card with the unrelated issuer verify that a connection is
attempted but the helper receives neither preflight nor POST. No movie
request, sound, layer acquisition or browser worker left after Exit
is allowed. Compare the two [guest results](../../../docs/changes/web-streaming.md#back-during-an-https-hold).
