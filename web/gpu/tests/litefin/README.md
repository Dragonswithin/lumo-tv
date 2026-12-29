# Offline Litefin tests

Use a disposable, offline guest with an empty Web app store. This fixture
uses Litefin's real app ID because the [motion observer](../../../runtime/motion.js)
and Back handling recognize that ID. Keep it out of releases and off the
TV. **Never replace an installed Litefin package or profile with this test.**
**External network access is forbidden for every fixture.** Use only
the synthetic Guest profile. Never supply credentials or a real server.
Only `--loopback` uses HTTPS, entirely inside a disconnected guest.

## Prepare the package

Use Python 3.11 or newer, bsdtar and a local copy of
`Litefin-2.12.0-webOS-Modern.ipk` from the [reviewed trial](../../../trials.py).
Run the following from the checkout in the same private
`project_step.py` session as the guest check. The builder never downloads
or installs anything.

```sh
python3 -IB web/gpu/tests/litefin/build.py \
    "$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk" "$TMPDIR/litefin.lwa"
python3 -IB web/gpu/tests/litefin/build.py --tv \
    "$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk" "$TMPDIR/litefin-tv.lwa"
python3 -IB web/gpu/tests/litefin/build.py --tv --play \
    "$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk" "$TMPDIR/litefin-play.lwa"
python3 -IB web/gpu/tests/litefin/build.py --tv --play --direct \
    "$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk" "$TMPDIR/litefin-direct.lwa"
python3 -IB web/gpu/tests/litefin/build.py --tv --play --direct --loopback \
    "$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk" "$TMPDIR/litefin-loopback.lwa"
bash web/gpu/tests/gst/cues.sh "$TMPDIR/clip.mp4"
```

The builder checks the publisher archive and the complete original Lumo
package before inserting a local data source and content policy in
`index.html`. By default every other publisher asset stays byte-identical.
`--tv` calls the same `tv_layout`, `defer_preloads` and `adapt_library`
functions as [the TV trial](../../../trials.py). These apply the TV styles,
cover cache, edge scrolling, deferred loading and codec probe adjustment.
The two motion variants have 174 files and the **Litefin Motion Lab** title.
Use separate copies of the same clean guest for comparisons.

| Mode | Bytes | SHA-256 |
| --- | ---: | --- |
| Default | 11,476,292 | `2b3df8922f18e939882ca5c0af3c6443aa46d8ee3b202335554d033510442a4a` |
| `--tv` | 11,491,047 | `8ad628eec1fc49ad06cd1fe6df9a6adadbc8c98e747f50583b223eb486ee04d5` |
| `--tv --play` | 11,659,901 | `3a739380b108e1a231af269373d5dbfc55abb5db92bd6e15a83ea70c2f2eda21` |
| `--tv --play --cold` | 11,659,954 | `1271da2f6276c779b4e82920b575d97cfbe1e17818a1604ffe737898a9fe7e1c` |
| `--tv --play --direct` | 11,659,116 | `21d3573bed6206afd7ee618ea5d41bc6359d4e2eb0e5d0bb3af17adf03599727` |
| `--tv --play --direct --cold` | 11,659,169 | `e9a14cfebb7e4b7f1db04337611a163d7034b0788db8891c340db815befd1dd1` |
| `--tv --play --direct --two-titles` | 11,659,353 | `26c67b9a76b53165d047b19b049a29478373812b15e569d68e5efab1a5fa8c63` |

Add `--cold` to a single-title playback mode for a delayed startup. Only the mock's
first PlaybackInfo response waits 2.5 seconds. The video, player,
controls and timestamps are identical.

Use `--two-titles` with local direct playback for the
[switch and resume check](../../../../docs/changes/web-graphics.md#switching-titles-with-page-animation).
Only the generated data provider changes. Sample 07 and Sample 08
each have their own source and session IDs and share the numbered clip.
The test can distinguish which position the player requests and shows.
It cannot distinguish the titles from a movie frame alone.

The app has no network or saved-login permission. The session marker
`offline` selects the client's existing profile flow in ephemeral storage.
All data comes from [the fixture](offline.js), with 18 generated posters,
one library and a synthetic guest. Unknown fetches and WebSockets fail.
The app selects native, instant scrolling through its own preferences.
Where the browser omits video support, its codec probe returns an empty
answer. Neither motion variant includes a playable movie.

For [login restoration](../../../../docs/changes/web.md#reopening-litefin-without-a-server-cache)
use a fresh profile. Do not prefill the server version or guest login as
the motion package does. In a temporary fixture, also map the guest's
`/Users/{id}/Items/Latest` and `/Users/{id}/Items/Resume` to the same
data as `/Items/Latest` and `/UserItems/Resume`. The client can request
either family until the public server information arrives.

## Guest playback

`--tv --play` builds **Litefin Playback Lab** using the cached host
encoder required by [cues.sh](../gst/cues.sh). The extra file is the
same pinned 12-second 320 × 180 H.264 and AAC clip. The [offline
responses](playback.js) normally give only Sample 01 a media source. A matching
direct-play profile gets a local MP4 blob through `PlaybackInfo`.
No account, server, remux or transcoding is involved. Litefin owns
the player, entry into playback, media element and controls.

Add `--direct` to have Litefin pass `lumo-app://app-litefin/clip.mp4`
to the media element. The page restricts media to `'self'`. WebKit's
local asset handler reads the same 163,987-byte clip. The JSON mock
never prefetches it. Compare `platform-clock-litefin-direct` with
`platform-clock-litefin-ui` in the [private guest build](../gst/trial.sh).
Check the [range handler](../../../media/range/asset.h) for actual byte
requests. WebKit can satisfy a seek from buffered data, and this
offline route cannot test HTTP or TLS.

Add `--loopback` to the direct build to omit the movie from the package.
The guest fixture serves the separately generated `clip.mp4` with SHA-256
`d7c8ec84780e2dbc6eed4698378438f1d061df88db41d9588ef21d4e54ab43d5`.
Only the media element can request `https://127.0.0.1:18443/clip.mp4`.
The ordinary loopback page restricts `media-src` to that path and keeps
`connect-src 'self'`. Adding `--playback-info` in this mode permits
one [synthetic request route](../../../media/loopback/README.md#playbackinfo-before-the-movie).
Run `python3 -BI web/gpu/tests/litefin/check-info.py` in private scratch
with the pinned archive at `$TMPDIR/Litefin-2.12.0-webOS-Modern.ipk`.
It checks every flag combination, the unchanged client modules, seek
offsets and cancellation.
The package grants no online permission and the builder starts no server.

Use only the private guest viewer authorized for this exact fixture.
From **Motion**, press Down to **Sample 01**, OK for details, then OK
on **Play**. Wait for the details page and focus between presses.
Let the numbered frames and alternating side flashes finish. Litefin
returns to **Details**. Press Back to restore **Sample 01** on the shelf.
Check pause and seek on separate visits. The package cannot enable
audio output on its own. The [private clock build](../../../media/README.md)
checks audio at the guest's virtual outputs.

For a host check, run `python3 -IB web/gpu/tests/litefin/test.py "$ipk"`
inside the same foreground wrapper with Node.js. It checks
all eight packages and runs Litefin's own Web profile and stream URL
helpers with inert storage, platform settings and a local file reader.
It checks the blob contents, the direct URL for play and resume and
the single simulated delay on each cold variant. It verifies the six
package hashes above and compares both loopback packages byte for byte
with their matching direct builds after removing the MP4 and changing
only the mock URL and media policy.
This check never starts a browser or verifies playback.

## Remote checks

Use the ordinary motion-capable viewer for the two motion variants.
Start each row from a fresh visit with **Motion** focused under
**My Media**. Let focus settle between
presses. These are the expected controls from a 1920 × 1080 host check.

| Check | Press | Expected result |
| --- | --- | --- |
| Shelf and details | Down, five Rights, OK, Back, two Lefts | Sample 01 → Sample 06 → details → Sample 06 → Sample 04 |
| TV layout edge | Down, eight Rights, OK, Back | Focus moves through Sample 06 while the shelf stays still. The sixth Right moves the shelf onto Sample 07. OK opens Sample 09 and Back restores it. |
| Repeated moves | Down, eleven Rights, eleven Lefts | Every press selects the adjacent title. Sample 12 is the turning point and Sample 01 is the endpoint. |
| Library grid | OK, Down, Right, OK, Back | The Motion library scrolls vertically. Details opens for the focused movie. Back restores the grid. |
| Exit | Exit | The TV closes the visit. |

For the CPU control and GPU candidate use the same package, input,
viewport and keys. Compare selected titles, completed layer exchanges,
motion flips and cancellations. A focus change can leave the row still.
The observer accepts scrolls for 400 ms. A confirmed Details route
can use up to five seconds from the key, with at most 1.5 seconds from
the confirmed change to its qualifying paint. Check the flip counters
separately from navigation and motion hints. Host observations alone
cannot establish a guest or panel flip.

In the private [movie modes](../gst/README.md), use Down, OK and OK
to start the first sample. With playback running and controls hidden,
Left around five seconds should return to zero. The publisher handles
the pause during scrubbing and the subsequent seek. With player controls
visible, arrows may move focus instead. In a fresh visit, pause with OK,
then press Back while controls are visible. The movie picture should
remain, with the controls hidden. Back again should return to Details.
Exit must still close the visit. The one-play audio build revokes sound
on any additional key. Use the separate seek build to check a restart.

For the browser comparison use `autoplug-litefin-ui-seek`,
`platform-litefin-ui-seek` and `external-litefin-ui-seek` in separate
guests. Measure Left to the first flush and to the first new segment,
check the visible jump to zero and compare audio through the end.
Use the same player and controls for all three. Hiding the entire
player is a diagnostic for painting cost and cannot qualify as a
working control surface. The [platform notes](../../../../docs/changes/web-platforms.md)
explain the differences between these builds.

The [isolated observer](../gst/player.js) reports only enumerated media
events and player visibility. It never forwards the title, source URL
or text of an error. `node web/gpu/tests/litefin/observer.mjs` exercises
that boundary without an app archive or WebKit.
