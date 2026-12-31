# Lumo Web Engine on the M60-D1

**December 26, 2026 · Reference TV, ARM guest and build checks**

Start at **Inputs → Lumo Hub → Apps**. The first entry is the local
App Store. The next opens a screen check, followed by the installed web
apps. The two online packages here are owner-installed trials. An owner
can [set the server](../../web/README.md#set-a-server-for-each-visit)
in a private package. Sign-in stays separate.

The measurements on this page describe earlier builds. For the
installed viewer 3, see [the silent GPU checks](web-graphics.md#silent-checks-on-the-reference-tv).
The speaker and optical measurements there use a private virtual TV.
The [decoder and sound checks](playback-prerequisites.md) describe the
remaining work before ordinary apps can play media.

![Web apps as cards on Hub's first page, as drawn on December 30, 2026](../lumo-web.png)

## Reference TV

The installed version opens Watch from Inputs. The phone's Home command
also reached Watch. After one OK in Apps, the first frame readback took
about 9.6 seconds in Immich Lite and 11.9 seconds in Litefin. These are
single observations including command and polling time. That frame may
be a splash screen. In Screen check, Right and OK took about four seconds
each to produce the next frame.

Back returned to Apps. Exit restored the previous HDMI selection.
No web workers remained after each controlled visit. These were software
readbacks. The initial check ended before choosing a server. It used
no camera, listening test or household account.

### Real TV rendering and media checks

**December 26, 2026.** The starting Web Engine uses WPE WebKit 2.54.6
and Mesa software rendering. The reference system was running
`717a603cd186`, with HDMI-5 selected. The tests below used that TV.
Temporary components ran in memory and were removed after each check.
No renderer, app, driver or account change was installed by these tests.
The [plan](../web-engine-plan.md) separates the next comparisons.

| Check | Observed on the set | Still unknown |
| --- | --- | --- |
| Installed Litefin, 2.12.0 | First frame in about 11.3 seconds. No new frame within 7 seconds after Right. Changes after Left, Down and Up took 1.76, 4.65 and 2.44 seconds. Returned to HDMI-5. | A splash frame can precede usable focus. A key with no frame change need not have moved focus. |
| Direct WebKit software drawing | A separate viewer run delivered a changed full-size frame in about 0.1 seconds after a direction key. It avoided the software GL compositor and consumed shared buffers directly. | This measured the viewer and its frame pipe. It excluded normal install verification and screen presentation. Repeat with the installed control on an identical scene. |
| Tailored sign-in page | Quick Connect took first focus. Direction and OK reached the TV keyboard. Completing a dummy name moved focus to the password field and the next OK requested masked input. | No account was authenticated. The server offers Quick Connect but returned no public profiles. |
| Session channel | In separate Litefin and Immich Lite visits a test page read the expected synthetic session, changed its token and sent an explicit clear. | The test substituted the page. It proves the isolated handoff only. Check app storage, close and reopen, sign-out and expiry with an authorized account. |
| GPU capability | Offscreen EGL 1.4, Mali-400 MP, OpenGL ES 2.0, maximum texture dimension 4096. The expected pixel came back. All four pixel processor interrupt counts increased. | No WebKit page used this context. The texture limit alone cannot establish usable 4K performance. |
| Web media | A temporary set of GStreamer modules let a local AAC clip reach metadata, loaded data and can-play. An automatic play attempt returned `NotAllowedError`. The pipeline reported no usable audio sink. | No sound, decoded film, hardware clock or media controls were established. Test a remote-initiated play separately. |

The ARM graphics library already present with the optional receiver
failed to load under the newer WebKit runtime. The reason is a missing
marker in its header. On a PC with the same runtime the same error came
back, and a private copy with the marker loaded. The TV's existing loader
succeeded in a separate process. The check used the GPU through EGL and
OpenGL ES, with no display window. The TV had a legacy Mali device and
no DRM render node. The driver advertised neither the Mesa surfaceless
platform nor the tested DMA buffer import and export extensions.

The following is one offscreen microbenchmark after warming up the
texture and shaders. Each pass uploaded the same 1920 × 1080 RGBA texture,
drew a textured rectangle, then read the full image back into memory.
Each column includes completion of that operation. These timings
exclude layout, script, display scanout, key delivery and video decoding.

| Milliseconds | 1 | 2 | 3 | 4 | 5 | 6 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Upload | 17.0 | 16.8 | 16.8 | 17.3 | 16.9 | 16.8 |
| Draw | 19.3 | 15.1 | 15.0 | 14.7 | 15.3 | 15.0 |
| Read RGBA | 104.0 | 102.4 | 104.9 | 101.7 | 102.5 | 101.7 |

The RGBA check passed. A BGRA read did not produce a usable result.
The expensive part of this path was returning a full picture to the CPU.
Measure a directly presented layer before drawing a conclusion about
GPU scrolling speed.

### Where Litefin spent time

On the same TV and local Screen check page, Right, Right, Left, Left
repeated five times produced 20 responses per viewer. The starting
picture and 20 changed pictures had matching sampled pixel fingerprints.
The installed viewer took 1,431.5 ms at the median and 3,099 ms at the
95th percentile. Direct drawing took 89.5 and 101 ms respectively. Times
run from sending the command over the local control connection to a
changed full frame at the test reader. This excludes scanout.

Two separate full verifications of the engine and both packages took
4.67 seconds each over the owner's connection. An empty command on that
connection took about 0.18 seconds. A normal visit verifies the engine
and selected package. Inside the temporary viewer, in a separate
instrumented run, the page's first script ran at 986 ms, the first
picture finished at 3,155 ms and Quick Connect gained focus at 4,932 ms.
The first two fetches returned successfully in 616 and 24 ms. These
are overlapping stages and distinct runs.

With the direct renderer, 30 alternating Down and Up presses had a
median of 3 ms from arrival at the viewer to the app's key handler,
36.5 ms from that event to the paint request, and 39 ms in the frame
pipe. One key waited 788 ms before the handler ran. Compare these
50-press runs with the server, form, renderer and remote sequence held
fixed. The only change between rows was which speculative script loads
were allowed at sign-in. The last row still loads each module on demand.

| Sign-in page | Median | 95th percentile | Longest | Keys received |
| --- | ---: | ---: | ---: | ---: |
| All speculative loads | 87.5 ms | 200 ms | 769 ms | 50 |
| Defer player | 84 ms | 103 ms | 348 ms | 50 |
| Also defer library and details | 85 ms | 97 ms | 108 ms | 50 |

The first run requested the details and library scripts after about
8.45 seconds and the player after 16.74 seconds. Stalls coincided with
these loads. In the last run none of the three scripts loaded while the
form was open. Measure first use of those screens separately.

### Faster sign-in and a complete return visit

The candidate verifies every byte and overlaps the largest files on
three of the TV's four cores. Full owner checks with both packages
took 2.34, 2.36 and 2.30 seconds. The same viewer can send a changed
rectangle after the first complete picture. Over another 50 moves,
the median fell from 87.5 to 58 ms, the 95th percentile was 87 ms and
the median pipe time fell from 31 to 4 ms. The median transfer covered
134,848 pixels out of 2,073,600. A separate instrumented run compared
the reconstructed pictures with the complete WebKit buffers and found
no differences. The base must repaint the entire app if it skipped
an intermediate frame.

Subsequent offscreen checks used the same set on `1e3f1dbb61da`.
The Web Engine and installed apps were unchanged. HDMI-5 stayed
selected. The highlighted Quick Connect button initially sent OK to
the username field. The corrected version sent OK to the focused button
6.58 seconds after the instrumented viewer began. The owner's Jellyfin
server answered the request, the six-digit code appeared 405 ms after
OK and the following poll succeeded. No household account was approved
and the code was never read back.

For an independent end-to-end check, a fresh Jellyfin 12.4 instance on
the computer contained two generated H.264 clips and generated posters.
The TV ran the published Litefin interface with the candidate adjustments,
viewer and session broker. Only this process saw the temporary server
certificate. The server approved the disposable profile through Quick
Connect. Litefin fetched the library, movie list and three thumbnails.
After closing the entire viewer, a fresh launch reused the private
session without a sign-in prompt. The saved record was mode 0600 and
the clear operation removed it. No household media, session or watch
history was needed. All TV test files were held in memory and removed.

The library had its own delay. Even with no artwork and with idle
preloads suppressed, repeated paints took close to four seconds
each. With three thumbnails and the rotating feature disabled, a
horizontal key selected the adjacent card in 8–11 ms, well before
its changed picture arrived. Switching the scroll preference alone
did not resolve that delay. Sign-in timings do not predict library
performance.

### Browsing twelve movies on the TV

All titles and pictures here are generated test material. In the
published home view, moving focus changed a poster's style and
recentering could move every poster. On this TV, the page often
selected the correct card in 8–11 ms and then spent over a second
producing the next picture. Temporarily hiding the entire page, while
keeping navigation active, reduced four changes to 67–74 ms. Removing
idle loads alone did not fix the library.

The TV layout keeps Litefin's own rows, selects the title below the
picture and scrolls at the visible edge. The cover is sized once into
a canvas at its display dimensions. The original image takes over on
replacement, removal or failure. The cache stops at 32 covers or
3,145,728 pixels. That limits the extra 32-bit pixels to 12 MiB. It
does not cap all browser memory.

These are successive tests of one row on the same set. A round is
11 Right followed by 11 Left. Times start when the test sends a key
and stop when it receives the next viewer update, including transport.
The separate focus trace checks that the selected item changed. TV
scanout and phone input latency are outside the measurement.

| Row treatment | Moves | Median | 95th percentile | Longest |
| --- | ---: | ---: | ---: | ---: |
| Title highlight and page at the edge | 22 | 88.5 ms | 1,044 ms | 1,168 ms |
| Also size covers once, first round | 22 | 90 ms | 216 ms | 384 ms |
| Same, second round | 22 | 85.5 ms | 142 ms | 206 ms |

All 44 moves in the last two rows changed focus. The combined median
was 86 ms and the nearest-rank 95th percentile was 206 ms. The trace
showed up to 13 prepared covers and no stale covers. The longest delay
occurred as more cards were loaded. Test larger libraries with more
varied artwork and include the actual Hub display path before treating
these times as remote-to-screen results.

The blank movie page reproduced when the published client queried
`canPlayType` on a video element with no media API. Returning an empty
answer only for a missing probe let the real details view show a
poster, title, year, container and tracks. This advertises no new
codec. In a separate run, Back returned from details to the same
focused movie in 114 ms. The before and after test images matched.
Exit stays with the TV.

After adapting the shared cache for Immich Lite, another 44 horizontal
moves selected the expected cards, including the first and last
movies. The median was 87 ms, the 95th percentile 175 ms and the
longest 201 ms. OK produced a change after 339 ms. Back reached the
previous movie again, but the next picture took 1,142 ms in this run.
Page transitions and first use are separate from steady navigation.

### Immich Lite on the TV

Immich Lite 0.3.2 ran against a disposable Immich 4.0.1 server with
two generated photos. A temporary HTTPS proxy allowed the browser's
origin for this trial. No household database or credentials were used.
The TV requested ordinary entry for email and masked entry for the
password. Both thumbnails appeared. After the viewer closed, the next
visit opened the timeline with the same session. Clearing the private
record and reopening brought back the sign-in form.

The first setup screen took about 3.85 seconds in the original layout
and 1.98 seconds with the TV styles, measured within the viewer. The
timeline used a blurred month badge in the opposite corner of the
screen. Moving between photos redrew the badge even when the month
did not change. These are 20 alternating Right and Left moves per row
without saving screenshots during the measurement.

| Timeline with sized thumbnails | Median | Longest | Pixels per update |
| --- | ---: | ---: | ---: |
| Original date badge and TV selection | 186 ms | 217 ms | 714,560 |
| Opaque date badge without the blur | 86 ms | 90 ms | 672,016 |
| Same badge and one fixed-size focus border | 80 ms | 91 ms | 660,860 |

The last run also opened a photo and returned with Back. Those first
updates took 580 and 112 ms. This checks the interaction with generated
photos. Large albums, original-resolution images and movies need
separate tests.

Both applications were also given an invalid test session on their own
temporary server. Jellyfin returned HTTP 401. Litefin went to sign-in
and cleared the record. Immich Lite initially showed sign-in but kept
the rejected token. Its updated package observes the client's account
check and forgets a rejected token only if it still belongs to the same
server and account session. A second 401 cleared the record. When the
test connection was dropped during a valid session, the record survived
and the next visit loaded both pictures again. The offline forget
command then removed it. Server-side logout and revocation in a real
household account remain outside these tests.

### Release files on the TV

The package comparison used the actual ARM controller, launcher, viewer
and two private TV packages. A private mount namespace held a copy of
the existing engine in RAM. The new controller rejected the old receipt.
The normal refresh operation replaced the launcher and viewer there,
570,764 bytes together. Both packages passed a fresh readback in
2.46 seconds including engine verification. The test left the system
installation and HDMI-5 alone.

Times start at the controller on the set, including its normal checks
of the engine and selected app. An offscreen reader took the place of
the TV's menu renderer. In each app the reader waited for the sign-in
form to settle and sent ten Down and Up pairs. Every key produced a
changed picture. These results cover one launch per app from memory,
with the configured household server and no household sign-in.

| App | First picture | Median key | 95th percentile | Longest key |
| --- | ---: | ---: | ---: | ---: |
| Litefin | 5.777 s | 56 ms | 61 ms | 64 ms |
| Immich Lite | 4.091 s | 33.5 ms | 37 ms | 37 ms |

The first picture can be a splash screen. Litefin continued to send
initial updates until 7.80 seconds. These times exclude the phone, the
Hub process, final composition and panel. The initial installed result
used a different input path and storage. Only the controlled Screen
check comparison above isolates the renderer. Both viewers exited and
no session was saved. The installed inventory verified again after
temporary files were removed.

### How long Hub takes to draw

The last run used the release controller, Web Engine and both packages
with the final login changes. A temporary ARM reader used the release
source for `Message::following`, `View::draw` and the Hub canvas on the
TV. It copied just the changed rows to ordinary memory and compared
each changed pixel with the received picture. It never acquired the
panel or a video layer. All 68 Litefin and 42 Immich Lite pictures
matched, including the initial pictures and later idle updates.

After startup, send 20 pairs of Down and Up in each app. Leave 120 ms
after each reply before sending the next key. Both runs returned a
picture for all 40 keys. Times are milliseconds. The first three
columns are median costs inside the reader. The last three measure
from key dispatch to receipt of the completed draw notification.
Independent medians need not add up.

| Sign-in | Read and assemble | Hub draw | Copy to RAM | Key median | Key 95th percentile | Longest key |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Litefin | 10.37 | 1.48 | 1.36 | 51 | 60 | 70 |
| Immich Lite | 7.39 | 0.97 | 0.80 | 27 | 30 | 33 |

The first complete pictures arrived about 5.96 and 4.37 seconds after
starting the offscreen runs. Reading the first full Litefin picture
took 78.5 ms, drawing it 24.6 ms and copying it 29.5 ms. Later
selection updates involved a median 134,848 pixels. The steady-state
cost of drawing those updates in Hub accounts for little of the delay.
These measurements still exclude phone delivery, the live TV event
queue, synchronization with the display and panel scanout.

### Isolated HTML media test

This test kept the [hardware player](cast.md#on-the-tv) disconnected.
In an offscreen WebKit process, a remote OK started a six-second
generated MP4 with 320 × 180 H.264 at 24 fps and AAC. A temporary
GStreamer output counted decoded 48 kHz stereo samples without opening
a sound device. Both the audio-only and combined clips ran to the end
and supplied 1,150,224 bytes of stereo PCM, including nonzero samples.
No sound reached a speaker.

When the picture was scaled to 480 × 270, sending only the damaged
area took a median 7 ms but the reader saw only 47 picture updates
including startup, with 42 distinct samples. At source size the median
pipe time was 4 ms and the reader saw 86 updates, 77 distinct. The
input had 144 video frames. WebKit's own quality counters read zero
and cannot establish the exact drop count. Pause responded in one
run, but two seek requests produced only one late completed seek.
Keep media disabled in the ordinary viewer. The measurement plugin,
decoders and clips are absent from the release.

### Checking private server settings

An isolated ARM guest opened each configured package twice. The
server address returned after closing the browser. With the network
disconnected, Immich Lite reported the failed check and kept the
sign-in form available. Back and Exit released the workers and
restored the original HDMI test image. Reinstalling the original
packages in the guest restored the initial inventory and file checks.

On the TV, each private package replaced its corresponding trial in
a separate step. Litefin fetched Jellyfin's public server information
and sign-in list over HTTPS. Immich Lite used an owner-managed HTTPS
route on the existing photo server. Its browser preflight returned
204 and the server ping returned 200. Both apps returned to Apps with
Back and the original HDMI input with Exit. The Web Engine, system
programs and network permissions were unchanged. These checks ended
before sign-in. They establish connectivity only.

## Control and change

The control was a copy of the current Lumo-only release without Hub,
a new virtual phone, and a 3840 × 2160, 60 Hz, YCbCr 4:2:2 HDR10 test
signal on HDMI-1. The guest used private test access. It had no route
to the real TV or a viewer's servers. The release builder kept the
existing login, network service, radio files, Cast program and first
program. Only the base, phone service, extra inventory, Hub and Web
Engine controller plus the local catalog were in scope. The package
reader checked the archive. A second build from the source revision
and its saved patch reproduced the archive and the engine byte for byte.

| Step | Observation in the guest |
| --- | --- |
| Apply the prepared support update | The paired phone still worked after restart. A new login read the settled release. Lumo Hub appeared as an input. The runtime was absent. Before and after images of the HDMI test pattern matched exactly. |
| Install just the engine | The controller checked 162 files, 179,152,733 bytes, including WPE WebKit 2.54.6. The screen check opened from Apps. Right and OK each changed the visible image. The TV menu opened over the page. A concurrent disable request failed while the page was open. |
| Leave the page | Back restored Apps. Exit restored the same HDMI pixels. No browser worker remained. |
| Install Immich Lite and then Litefin | Each separate transfer passed the TV's complete file verification. Each app was enabled with network permission and had its own row. |
| Open Immich Lite | The server form drew. OK opened the TV keyboard. Remote text and Done replaced the address with `http://demo.test`. Back returned to Apps. |
| Open Litefin | The server form followed its initial screen. Focus the address, then press OK to type. The field showed `demo.test` after Done. Exit restored the HDMI pattern byte for byte. Both visits released all their workers. |
| Remove the extras | Disabled, re-enabled and removed each app separately, then disabled, re-enabled and removed the engine. Its installed, disabled, app and draft directories were absent. |

The initial cleanup probe used an unavailable shell utility. A repeat
checked for matches with shell expansion, first with the directories
present and then after removal. The test used separate owner commands
outside the viewer. The external updater reinstalled the exact starting
archive. The original version, paired HDMI selection and saved test
pattern returned. Hub left the input list and both new executables were
absent. The reference image still matched its original digest. All
removal and reversal checks ran in disposable guests.

## Packages

Only static assets under the app root were repackaged with
[pack.py](../../web/pack.py) and `--online`. The
[trial importer](../../web/trials.py) reproduced the packages from
local archives and fresh downloads. The shell of another TV
platform and its package scripts do not run. Recheck the published files
before making a new package. The third-party packages stay outside this
repository.

| Publisher release | Asset | SHA-256 of the downloaded IPK |
| --- | --- | --- |
| [Immich Lite v0.3.2](https://github.com/cgbeaulieu/immich-lite/releases/tag/v0.3.2) | `com.cgbeaulieu.immichlite.ipk` | `24ae6c6864be94c95dcf75442422bcb4ebd05d8352ad8617ad2863f7f65e5b5e` |
| [Litefin v2.12.0](https://github.com/MoazSalem/litefin/releases/tag/v2.12.0) | `Litefin-2.12.0-webOS-Modern.ipk` | `8a2adcc4a39e09964f47709e52cd500c57987370548c9eb7d4982d1f4de1662e` |

The following fingerprints are for packages without a server preset.

| Web package | Files | Transfer bytes | SHA-256 with network permission |
| --- | ---: | ---: | --- |
| `immich-lite` | 22 | 163,138 | `6f5226ccf42a3b104e8926d2344201b657e7d9391932462c804f669e8765b439` |
| `litefin` | 155 | 11,463,700 | `cd2e2d4352d388fc99fd0f7eca1fe3b948d49b43dc1655d1f8512b8bf28d8b35` |

## Runtime and network

The unchanged kernel could not start WebKit's normal nested sandbox.
The warning is still possible. Lumo creates three separate environments
before running the view and the actual rendering and network workers.
They have different unprivileged identities, mount and PID namespaces,
filtered system calls and no inherited TV devices. The renderer and
view stay offline. The online network worker can initiate connections,
including to the LAN. There is no per-host allowlist yet. The
[launcher](../../web/runtime/launch.c) requires the isolation steps to
succeed. A page cannot fall back to an unrestricted browser.

An isolated test service answered HTTP and HTTPS with a test trust
root. An untrusted certificate failed. Test credentials and test roots
are absent from the release. These checks establish a working transport
in the guest. App permissions, cross-origin policy, service versions,
server time and certificate trust still matter on a real connection.

### Server setup with the published apps

In a second isolated guest, two HTTP fixtures ran inside the simulated
LAN. Neither could reach the internet. Both allowed the app origin
`lumo-app://bundle` and handled preflight requests. No certificate
exceptions or test services went into the TV package.

- Litefin read `/System/Info/Public` and `/Users/Public` from the
  simulated server and displayed Sign In. The user list was empty.
- Immich Lite accepted a fictional email and masked test password
  through the remote. It sent an OPTIONS preflight and a POST to
  `/api/auth/login`. The fixture deliberately returned HTTP 401.
  Immich Lite displayed an error and kept the form available.

This test covers the initial connection and a rejected login. The
following comparison uses independent server implementations.

### Browsing on isolated servers

The guest ran the installed TV build and the same two packages. The
network had no default route to the outside. A disposable copy of
each server started with new storage. A five-second test pattern
supplied the clip and a still image. The tests used the virtual phone
and checked the displayed page after each action. No household
databases, sessions, addresses, photos or video were used.

**Litefin and [Jellyfin 12.4](https://github.com/jellyfin/jellyfin/releases/tag/v12.4).**
The server accepted the app origin with its default settings. Litefin
displayed a single public test profile. Selecting it established a
session for that non-administrator account, which had no password on
this disconnected network. The library appeared more than 12 seconds
after selection. Opening it displayed the generated title and thumbnail.
Selecting the clip led to an empty details page that still showed a
placeholder after a minute. Back closed the visit and restored Apps.
This did not exercise a password, Quick Connect, streaming or decoding.

**Immich Lite and [Immich 4.0.1](https://github.com/immich-app/immich/releases/tag/v4.0.1).**
On the server's default port, the app reported a connection error.
The browser asked for permission to make the cross-origin login
request. The server returned 404 for the OPTIONS preflight. The
browser never sent the POST. This differs from the 401 test above,
where the fixture accepted the preflight and rejected the credentials.
The [server maintainers](https://github.com/immich-app/immich/discussions/19175)
delegate these permissions to a trusted reverse proxy.

For a second attempt, a temporary reverse proxy on the same isolated
server allowed the test browser origin `lumo-app://bundle`. The only
change in the remote form was the port. The preflight succeeded and
the login POST returned 201. The app read the test profile and timeline,
then displayed the generated thumbnail. OK opened the photo across the
screen. Down displayed its filename and dimensions. The server supplied
a 46,304-byte preview. The test did not establish original-resolution
viewing, HDR, slideshows or video.

This disposable HTTP comparison used only the guest network. Browser
origin checks stayed enabled. No household account took part.
The origin is shared by installed web packages.
Allowing that origin cannot identify Immich Lite alone.

Back from the photo details closed the visit and returned to Apps.
Reopening Immich Lite showed a fresh sign-in form. Reopening Litefin
showed Connect to Server. Neither resumed its library. This tests local
state only. It does not demonstrate revocation of server-side sessions.
Exit restored the guest's original 4K60 HDR10 HDMI image. No browser
worker remained and the guest reference was unchanged.

## Fonts without a scan

**December 30, 2026 · one ARM guest, not on the TV**

Fontconfig in the installed engine reads the font folder and both font files
again on every start. The next engine brings a finished index for them and
DejaVu Sans Mono for `monospace`. The other 167 files of the engine, the
library among them, are the same bytes. In the system only `lumo-web` and
the version differ.

| | Installed `ccfba74798db` | Next `21c1e3e382d2` |
| --- | --- | --- |
| Font files opened to build the index | 6 | 0 |
| Reads the entries of the font folder | yes | no |
| First picture, first start | 4.0 s | 4.0 s |
| First picture, second start | 1.7 s | 1.8 s |
| First picture, clock 90 days ahead | 1.5 s | 1.6 s |
| Memory of the visit | 96.5 MiB | 96.5 MiB |

The first two rows are a system call trace of the engine's own ARM Fontconfig
on this computer. It still opens the folder once, to ask for the type of the
file system. A folder time that is one second off brings the scan back, with
nine opens for three faces. The guest recorded only opens and joins equal ones
in a row, so its counts are lower limits. They fit in all three starts with the
new engine: one folder open, then the index, and never the third face. Drawing
still opened the two faces of the page, at least six times.

The other rows are one start each of [Screen check](../../web/page/index.html)
after a complete read of the engine, in one guest on a busy computer. They show
no gain in time. They are not times of the TV. All six pictures were the same.
Memory is the proportional share of the visit's processes, without the GPU.

The change sends 353 kB and took 9 s in the guest. No page with `monospace`,
no film and no online app was opened.

## The next engine

**December 30, 2026 · three ARM guests, not on the TV**

One engine carries everything that was waiting: the [library](../../web/gpu/tests/wpe-build/README.md#the-library-on-the-tv)
with the Dolby Vision limit and the start change that the desktop browser needs,
the [launcher](../../web/runtime/launch.c) that reports how the view ended when a
helper ends first, and the [fonts](#fonts-without-a-scan). The other 165 files
are the same bytes as in `ccfba74798db`. The old launcher source still gives the
launcher on the TV byte for byte.

| | Installed `ccfba74798db` | Next `564b79e5e363` |
| --- | --- | --- |
| Three starts in turns, first picture | 0.86 to 1.02 s | 0.88 to 1.00 s |
| The same, processor time | 1.06 to 1.22 s | 1.01 to 1.23 s |
| Scrolling in turns, processor time per picture | 50 and 68 ms | 57 and 67 ms |
| Memory of the visit | 96.5 MiB, recorded | 96.4 MiB |
| Twenty starts from the base | not run | all 20, 1.4 to 1.7 s |
| `monospace` | the ordinary font | a fixed-width font |
| Dolby Vision profile 5, if the TV offers it | every level, also 60 fps | levels 01 to 07, up to 30 fps |

**No difference in time.** The first three rows are from one guest in which the
engines took turns, without the first start of each. Two rounds of the same engine
differ more than the two engines do. An earlier guest on a busy computer had shown
48 ms per frame before and 77 ms after the update, and 2.6 s as the median of twenty
starts. Both came from the load.

**Dolby Vision.** The probe told the engine that the TV can do it, as the base
does after its player has found out. For profile 5, `isTypeSupported` and
`canPlayType` accepted levels 01, 06 and 07 and refused 08, 09 and 10. These two and
`mediaCapabilities` accepted 24 and 30 fps and refused 60. The installed engine
accepted all of it. Profile 8 is not limited. No film was played.

**The network process** never held up a start. A lookup of the system bus leaves a
thread behind for some seconds, and the network process had none at the first picture
of the twenty starts. In an earlier guest the page's process had one in six of nine
visits, so the check can see it. The start change is for the desktop's stored session.
Here it shows no effect, as expected.

**It stays like this: an app without the film socket.** If the base cannot open its socket for
films, it starts the app without it, and the app should only play no films. Then
`web/runtime/view.c` turns media off in WebKit, and a page has no video element at all.
A page that calls `canPlayType` without looking first stops with an error, at once. The
test page did just that and drew no answer, which looked like waiting. Nothing waits:
WebKit answers these questions itself, and only starting a film uses the socket. The
engine on the TV has the same setting. Two changes of the launcher did not help, because
they set GStreamer's plugins and not this switch. With the plugins there and media still
off, a guest again showed no video element. Both changes were taken back, so the launcher
is again the one in this engine.

This only happens when the base has already failed to open its socket. Turning media on
without it would let pages reach WebKit's film code for nothing.

The change sends 60 MB and took 16 s in the guest. It needs 95 MB free. The guest
has no picture chips of the TV, so these are not times of the TV.

## What the pixel counts mean

A single 1920 × 1080 BGRA frame uses 8,294,400 bytes. A 3840 × 2160
frame uses 33,177,600. An offscreen 4K trial exceeded the original
12 MiB file limit and then the 64 MiB shared-memory allowance. With
40 MiB per file and 192 MiB shared memory it produced three frames.
This proves offscreen rendering only. The release uses the TV's
1920 × 1080 menu path. The guest still reported the 4K HDR10 input
during the test. Its saved comparison images are scaled captures.

Test decoder output, audio, protected media and HDR transitions
independently before calling either app a player. Browser frames
delivered by the TV software cannot establish the final panel image
or sound at the speakers.

## Remote response in the next build

On the ARM guest the software compositor could report completion
several seconds after a key had already changed page content. The
new [view code](../../web/runtime/view.c) schedules a coalesced image
request after dispatching a real key and still observes compositor
callbacks for later changes. A static page needs no polling timer.

In a single guest with the same simulated HDMI-1 signal, select
**Screen check** and use Right, Left, Right, OK, OK. Compare the
initial screen and every resulting image. Measure wall time from
sending each key through the virtual phone to a fresh displayed
frame. The helper includes a 0.52 s pause before the first status
read, so it cannot resolve very short delays. These are single
observations under emulation.

| Guest | Right | Left | Right | OK | OK | Median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Initial release | 5.73 s | 5.57 s | 2.62 s | 2.26 s | 4.52 s | 4.52 s |
| Scheduled after input | 0.78 s | 0.79 s | 0.78 s | 0.78 s | 0.78 s | 0.78 s |
| Updated network service, original viewer | 7.64 s | 4.28 s | 1.82 s | 2.04 s | 4.77 s | 4.28 s |
| Same network service, scheduled after input | 0.81 s | 0.80 s | 0.80 s | 0.77 s | 0.79 s | 0.80 s |

Both pairs matched on all six images. The guests restored identical
HDMI pixels and left no web workers. The change improves the local
screen check after startup. It does not eliminate startup verification,
establish hardware timing or enable media playback.

The support archive changed the controller and release identifier.
The matching update sent one 16,672-byte viewer executable. The
controller rejected the mismatched engine until the new file was in
place. A full readback checked the new engine and both online apps.
Neither their permissions nor any other runtime files changed.

The real apps still need separate measurements. A run with fixed
delays advanced before the Immich Lite form was ready and never reached
the login request. The repeat waited for the focus outline and the
contents of each field. Some focus changes took another 7–8 seconds
after the key helper returned. Litefin requested its user list and
Immich Lite displayed the deliberate rejection. The timing improvement
in Screen check cannot predict how quickly a particular app will respond.

With an independent copy of the same Jellyfin library, measure from
the remote action to the visible test pattern. The first check missed
the library because it expected a brighter thumbnail. A screenshot
showed the selected tile was dimmed. The repeat used that tile's
color range and checked both resulting pictures. Litefin took 20.79 s
to show the library after choosing the profile and 19.55 s to show
the clip tile after opening the library. Both times include sampling
at half-second intervals. These are guest measurements.

On the clip's details page, captures at 5, 15, 30, 45 and 65 seconds
showed the same empty placeholder. Only the clock changed. The faster
viewer did not resolve that problem. This comparison cannot identify
the reason or predict a result for other server versions or libraries.

In the guest, independent owner commands removed the two apps and
runtime. The updater then put back the prior release. After reinstalling
the original engine and both packages, their verified files, enabled
state, permissions and HDMI test pattern matched the starting state.
The guest reference was unchanged. The faster viewer remains a
separate candidate on the development computer.


### Back from a photo

Immich Lite 0.3.2 used to receive Back while it showed a photo.
A second Back in its album would have gone to Lumo. The observer now
recognizes the transitions from a photo to a collection and then to
the section. Each transition sends the TV another true value. Changes
to images or text on the same page do not renew it. The side menu
and top level send false. Exit stays with the TV throughout.

In a network-isolated headless Chromium test the published app opened
the second album, moved right to photo 23 and displayed
it. Three Back key events restored focus to thumbnail 23, restored
the second album, then opened the side menu. The observer sent
true, true, false. Sign out there made the logout request, cleared
the browser token and returned to setup. The test used generated
images and a simulated API. Check actual server revocation, remote
delivery and focus on the TV separately.


### Reopening a photo library

With the same pinned app and temporary profiles, the development
login observer restored a synthetic account to a fresh tab. The
fixture supplied a server URL but did not create its own login.
A simulated connection failure and HTTP 503 both left the token
and showed an error. A later successful visit loaded the timeline.
HTTP 403 on the account check alone also kept the sign-in. HTTP
401 on that check cleared it. With all requests rejected by 401 the
app showed setup.

Sign out with the server still unreachable sent a logout request
and cleared the login in storage and in the isolated observer.
After connectivity returned, a new profile showed setup and loaded
no photos. This cannot revoke the token on an unreachable server.

The host check used a Chromium pipe without network access. It
served the offline fixture under a synthetic HTTP origin, adapted
only the observer's protocol check to that scheme and delivered
messages to a test collector. It did not exercise WebKit, the native
message channel or stored files on the TV.


### Reopening Litefin without a server cache

Litefin 2.12.0 received the active user, device, access token and
server address in a new browser context. No cached server information
or second profile was available. An unreachable server showed Try
Again and retained the session. HTTP 503 also retained the session.
HTTP 401 on the user read returned to sign-in and emitted one clear.

There is a race between public server information and populating
the home screen. The first mock run had no movies. Until the client
knows the server version it can request both Resume and Latest
under the user's path. The disposable fixture needed those two
routes in addition to the newer paths. The pinned motion package
seeds a server version and is unchanged.

With a fresh Jellyfin 12.4.0, the user-specific Resume and the
ordinary Latest succeeded. Both generated titles appeared. Down
selected the first title. These are host checks in a closed network
namespace with a temporary account. Chromium used a loopback HTTP
origin for both sites and an isolated login observer with the matching
test origin. This leaves WebKit permissions, cross-origin requests
and the TV's network path for separate checks.


### Back after seeking in Litefin

On the [isolated Jellyfin server](#reopening-litefin-without-a-server-cache)
the second title opened from the home row. OK started a video-only
H.264 file. Back stopped playback with an HTTP 204 acknowledgment
and returned to details. Another Back restored the second title.

With controls visible, Back only hid them. The old observer saw no
change of route. This spent the one Back available to the movie
and the next press would have closed the visit. The development
observer also checks whether the player page shows its controls.
One Back goes to each level. Focus and progress changes do not
rearm the escape press on an unchanged screen.

In a seven-minute generated film, four Right presses sought to 40 s.
Back hid the controls at 40.93 s with a fresh Back available.
The next two presses reached details and home. A fresh browser
context with only the same test login showed Continue Watching.
OK on that title and Resume restarted the player. Its first sampled
time was 40.957 s and rose to 41.43 s. Jellyfin stored 41.44 s
after the second stop. This checks signs of playback and persistence
in the host browser. Check the actual remote, panel, subtitles,
sound and timing on the M60-D1 separately.


### Back from a Litefin track menu

On `6285a18` the subtitle menu closed, but the player controls
stayed up and the [observer](../../web/runtime/navigation.js)
reported nothing. The same happened with the track choices on the
title page. [Base](../../base/src/tv/hub/web.rs) spends one Back
press on a screen inside the app. It would have closed Litefin on
the next press.

In the December 29 development source the observer also recognizes
the title's track menu, the open player menu, its settings list
and its information dialog. Closed menus can stay in the document.
Only visible ones count. The playback speed action distinguishes
the settings list from a list of speeds in the same menu. As
before, only a boolean crosses to the TV. A stalled screen still
has one chance to act on Back.

Litefin 2.12.0 and an isolated Jellyfin 12.4.0 hosted two generated
films with two AAC tracks and two subtitle files each. A headless
browser delivered keys and checked that each Back had a fresh
grant from the observer. From the second title, both pickers came
back to the title. During playback each returned to controls.
Changing the highlighted track gave no extra grant. Back returned
from playback speed to Settings and from Media Info to controls.
Three more presses hid controls, returned to the title and restored
the same card on Home. Home reported false.

The host used a loopback origin and a test channel. The WebKit
message channel and panel remain to check. Reverting the observer
restores the earlier behavior. The same visit to the earlier
build also found that changing sound could release Pause and that
a new subtitle could wait for motion. Track handling is separate.


#### Secondary subtitle choices

The secondary list revealed one more level. In `89f5c63`, Back
returned to the primary list on the same overlay. The observer
did not see a transition. The two lists have identical controls.
Litefin keeps the mode button as focus moves and replaces it when
switching lists. The observer now checks the button's identity
locally, without reading its label.

With the same server and test browser, moving to the secondary
option and highlighting a different language each produced no
additional message. Each Back could then return one level, to
primary subtitles, controls, the film and the title. Revert the
mode button check to restore the earlier result. Check these
steps with the remote on the TV.


#### Chapters, queue and description

In Litefin 2.12.0, chapters, queue and description each have their
own overlay class. On the title page More and the description also
use separate dialogs. The observer now remembers the last visible
dialog locally. Closing it exposes the previous level and permits
another Back. The TV still receives one boolean per transition.
The observer reads no text or focus label.

The host checked these classes against the packaged JavaScript.
In a headless browser a test document passed 23 checks, including
hidden overlays, movement inside a dialog and the return through
two dialogs on a title. The existing observer checks still passed.
A Web Engine update and remote check on the panel are outstanding.
Restore the previous observer to undo.

### Keeping Pause when switching Litefin audio

Litefin 2.12.0 can ask Jellyfin for a new delivery to play a
different audio track. At 55.6 seconds in the [menu check](#back-from-a-litefin-track-menu),
the new playlist started moving while the viewer was paused.
Passing the current play choice into the audio request stopped
that. After the seek, though, the movie still reported playing
internally. Both OK presses sent another Pause. The wait for
motion restarted the stream after about eight seconds.

The [TV package builder](../../web/trials.py) checks the original
Litefin fingerprint and three unique places in its player. Read
Pause before stopping the old stream. When a paused start lands
and both the controller and video still agree on Pause, send
Litefin its normal pause event. This keeps OK working and cancels
the wait for motion. An ordinary start keeps the original logic.

A subsequent quality change copies those play options. In the earlier
adapter, Play left the stored choice paused. Play now clears that
choice, including when a seek is still in progress. In the packaged
2.12.0 audio, Play and bitrate methods with simulated outputs, the
audio switch kept Pause at 40.5 s on track 4. After Play the quality
request asked to play at that same position on that track. The old
request still asked to pause. This is an adapter check. No new viewer
or TV package was installed for it.

On December 29 a headless browser opened the second of two films
in an isolated Jellyfin 12.4.0 library. Each had English and French
AAC, with different tones. After four skips the viewer paused at
40.504495 seconds. Switching to French changed the requested stream
from 3 in direct MP4 to 4 in HLS. After ten seconds the new picture
was ready at exactly the same time, with no play event. One OK
reached 41.551319 seconds. Switching back to English during play
selected stream 3 again and the clock reached 45.173648 seconds.

A second test used seven-minute titles so Jellyfin would offer
Resume. Switching to HLS and back to direct MP4 while paused kept
40.503989 seconds with no play event. Back returned to Resume.
Jellyfin saved 40.503989 seconds on that film alone and left it
unwatched. The original text cue disappeared on the second change.

The test browser stayed muted. Confirm the actual sound, picture,
held text and controls on the TV. Remove the audio adjustment when
building the TV package to restore the earlier behavior. The plain
package and the offline motion tests are unchanged.


### Changing subtitles on a paused picture in Litefin

During the [audio trial](#keeping-pause-when-switching-litefin-audio)
the held picture lost its caption after returning to direct MP4.
In the [menu trial](#back-from-a-litefin-track-menu), choosing a
different language removed the old cue at 55.6 seconds. The new
text appeared only once playback resumed.

Litefin loads external text in the background. The TV adjustment
uses the existing lookup once when the current track is ready, if
paused and outside a seek. The time comes from the player, which
includes the offset of a converted stream. Litefin still checks
that the reply belongs to the same film and track. There is no
new timer or work on each moving picture.

In a December 29 test the headless browser held 50.503692 seconds
of a generated 24 fps film while the viewer changed English to
French, Off and back to English. The corresponding cue changed,
disappeared and returned without playing. English text stayed on
the paused picture through the French soundtrack in HLS and the
return to English in direct MP4. On resuming, the second English
cue replaced the first across the one-minute mark. The first
sample after the change was 60.296474 seconds.

At 50.480893 seconds in another film, adding French as a
secondary track displayed both lines. Turning that track off
left only English at the same position. No play event occurred.
These observations cover rendered text in a host browser. Check
the actual lines, their placement and timing on the panel. Remove
the text adjustment in the TV package builder to undo this change.


### Navigation while a worker is busy

The Base channel and viewer queue each stopped accepting arrows
after four waiting commands. With both tested separately, Down,
eleven Rights and OK could reach OK after just four moves. These
are the moves needed to select the last film on a twelve-title
row from the row above.

Each queue now accepts that row's twelve moves and reserves four
further places for actions. In independent Rust and C checks the
same sequence arrived in full and in order. A longer flood still
loses movement beyond the bound. Base kept OK, Back and keyboard
replies. The viewer kept OK and Back. The wire and keyboard checks
are unchanged. This proves the queue contents under a simulated
delay. Test visible navigation and key latency under load separately.


### Rotated phone films

A WebKit guest reported portrait dimensions for a tagged landscape
phone video but the film on the hardware path stayed sideways.
In a host test with GStreamer the orientation tag reached the movie
sink ahead of the first H.264 picture. The old sink still delivered
all 25 pictures unchanged at each of 90, 180 and 270 degrees.

The development sink rejects pictures needing a transform as a
decode error. An ordinary seek retains the tag, and a new stream
clears it. The same sink rejected all three generated files before
sending a picture and then sent all 25 from the original file. The
ARM plugin cross-compiled. This prevents the known wrong presentation
when the tag arrives. A phone video with upright pixels and no tag
still has to fit the normal codec limits. Test server conversion
and the actual picture separately.


In a separate host test with Litefin 2.12.0, the first media request
went to the original file. The test supplied an unreadable reply to
that one request. Litefin asked Jellyfin 12.4.0 to convert the picture
and the browser reported 203×360 after rotation. Unlike the first
request, the retry had no AVC codec limits.

For a TV package the development builder now applies the width, height
and frame rate conditions to an explicit AVC conversion request. It
does not authorize a conversion or change the direct-play profile.
The retry playlist URL carried 1920×1080 limits, video copy disabled
and the original 24 fps. The browser advanced at 360×640 on the
rotated movie and reported 608×1080 for the upright 720×1280 file.
These are display dimensions. The [native check](../../player/README.md#films-filmed-upright)
also compared the actual decoded pixels.

The temporary browser and server shared an isolated loopback origin.
A rejected HTTP body is not the TV's GStreamer error. Confirm the
retry with the real viewer, an authorized server, the remote and the
panel. Keep apps without conversion support separate.

### Picture counts from Base

The previous sink said all 50 packets in a silent two-second control
were rendered with zero drops, even when the base supplied no counts.
With a new Base, a new sink now asks for [both counters](../../web/movie/README.md#picture-counts).
The request is per stream. The old Web Engine rejects unsolicited
messages outside its reply set, so Base sends none until asked.

The host GStreamer check used controlled replies to the actual sink.
The first report of one picture with zero drops replaced an unknown
value. Fourteen shown and three omitted gave a total of 17. A seek,
a late response from the previous stream and a new pair of two shown
and one omitted gave 20 in all, four dropped. Duplicated and older
pairs never advanced the totals. The next film started fresh.
An older Base received no request. The clock estimate stayed 50
and the drop field was absent. An ARM build read both 32-bit fields
through the socket, including a high bit set in the upper word.

This checks the sink up to the stats property. WPE caches values at
the end. Compare the page's last reading before and after the end
with Base on the TV. Start a second title with no drops and check for
a stale value. Keep separate evidence of the picture on the panel.

### A key or a sign-in crosses a reload

An OK asks the page which field has focus. Loading another page
during that question used to clear the key queue but leave the
viewer waiting. With the old callback held, the first arrow to the
new document produced zero navigation requests. It now produces one.
Tag the keyboard request and the answer from WebKit with the OK
number. Ignore the old navigation and focus callbacks. If a keyboard
is already visible, consume its text through the newline or take its
cancellation before asking about a new field. Keep the counter through
reloads. A cancelled load after the viewer has shown a page can stay
open. An initial failure or a different error still ends the visit.

The [remote checks](../../web/runtime/test_remote.c) include two
document changes and keys that complete out of order. The
[keyboard checks](../../web/runtime/test_keyboard.js) exercise the
same isolated script as the viewer, including a field losing focus,
being detached or changing type while the keyboard is open.

In a local x86-64 build of the viewer with WPE WebKit 2.54.6, the
network was isolated and the app pages synthetic. The first page
asked for text. Part of the answer arrived before two page changes,
the rest with Right afterward. The second destination painted the
expected color for Right with an empty field. Its password request
then accepted a fresh answer. Another visit stopped a load, cancelled
the previous keyboard and painted the expected color for Left.

The same browser ran the login observer at both app origins with
a disposable account. A replacement of 4097 characters remained on
the page and sent `null` on the profile socket. A later replacement
of 2048 characters sent the complete session. This prevents the old
account from returning when the new one cannot be saved.

The ARM viewer compiled. These are host results. Repeat on the next
accepted Web Engine with a full app before claiming TV behavior.

### Dolby Vision in Litefin

The ordinary HEVC codec answer cannot describe the
[first-use display fault](movie-completion.md#both-halves-at-24-and-30-fps).
In an isolated browser, Litefin 2.12.0 advertised standalone Dolby
Vision. Jellyfin 12.4.0 sent the original 4K profile 5 video for
both 24 and 60 fps. Only a browser error triggered conversion. The
check supplied the TV's HEVC and profile 5 codec answers. The server,
packaged client and media requests ran on the computer.

Removing standalone Dolby Vision alone let Jellyfin send 3840×2160
AVC. The TV needs both the range and H.264 limits in the first
request. Either details page can supply a cached answer that skips
the usual player request. The builder now checks all three places,
keeps compatible base layers and leaves HEVC dimensions alone. For
a selected profile 5 track the automatic request also disallows
video copy. A forced direct mode cannot give permission to transcode.

With video conversion disabled for a test viewer, a playlist
advertising 1920×1080 still contained 3840×2160 HEVC. With copying
disallowed the server offered a progressive HTTP stream instead.
Litefin now checks for an HLS conversion with video copy disabled
before opening a standalone Dolby Vision title. Otherwise it suggests
an HDR10 or SDR version. The viewer reached the message with no media
request. Back focused Play on the original title. A neighboring AVC
film played directly and passed 1.8 seconds on the same account.

With conversion allowed, each film used one request and a playlist
of five fragments. FFprobe identified H.264, 1920×1080 and BT.709.
Both returned to their details pages. The 4K SDR HEVC control had
a direct offer and an HTTP 206 response. That checks selection,
without depending on the host browser to decode HEVC.

Compare these converted HLS fragments against the two renders in
the [native Player test](player-install.md#dolby-vision-through-jellyfin).
Both originals have a gap of four frame intervals from the penultimate
timestamp to the final one. The playlists fill three intervals with
near repeats at the tail. For this comparison only, count a repeat
when successive 96×54 RGB pictures differ by less than 0.1 code
values on average. The three differences were below 0.05 in each
film. All other differences exceeded 2.0.

| Source | HLS timestamps | RGB pictures after grouping repeats | Mean absolute RGB error against Dolby Vision / uncorrected, out of 255 |
| --- | --- | --- | --- |
| 4K24 | 197 | 194 | 19.29 / 41.66 |
| 4K60 | 485 | 482 | 19.01 / 43.89 |

The first copy of the final picture came one frame early. The final
timestamp matched the original exactly. Every grouped picture came
closer to the Dolby Vision render. Color and brightness still differed.
This depends on correct source metadata and a server able to convert
the film. A [missing label](player-install.md#a-missing-dolby-vision-label)
can still defeat a negotiation based on the catalog.

The change is in the TV package builder. It requires a new Litefin
package. No Web Engine, Base, Cast or HDMI change. Check the actual
viewer and panel with a confirmed SDR conversion. Keep internal
profile 5 playback off the TV while the first-use problem remains.

### Checking the AVC listing in Litefin

The TV package builder uses the [same table as Player](../../line/src/cast/h264/limits.json).
If a reported width, height and reference count cannot fit, ask the
server for new video on the first request. Check the selected edition
when the request names one. Preserve explicit direct playback settings
and refuse incompatible answers before opening the media. A known
standalone Dolby Vision stream uses the same request flags.

In a disconnected Jellyfin 12.4 lab on December 29, disabling video
copy alone still produced a direct offer. With direct play, direct
streaming and video copy all disabled, the server returned HLS.
The real catalog reported one reference for both a twelve-reference
source and a four-reference source. The [header checks](web-streaming.md#h264-reference-limits-in-web-engine)
still matter. No listing alone can clear a stream for the decoder.

For the following test, supply the correct count to the packaged
request expressions. The files, server and returned offers are real.
Exercise both details requests and the player request with default
and selected editions. All twelve decisions agreed with the table.

| 1080p source | Server permits conversion | Outcome |
| --- | --- | --- |
| Twelve references | Yes | Two HLS fragments, 79 decoded frames, four references on output |
| Four references | Yes | Original file offered |
| Twelve references | No | HTTP offer refused before requesting media |
| Four references next | No | Original delivered byte for byte |

All fourteen replies passed through the packaged playback check.
This was a host test of the request and reply code. It used no
household login or TV. Removing the table and restoring the previous
automatic flags returns to the earlier behavior.

### Updating Litefin on the existing Web Engine

On December 29 the builder at `1fbf9f2` produced a Litefin TV
package with three changed files out of 155. In a host test
the previous controller refused the two module changes. With `55a7046` they can change together
between [two reviewed pairs](../../web/src/app_update.rs). The
other changes allowed by earlier controllers stay the same.
A mixed pair, an unreviewed module, a different saved server
or a saved or pending sign-in still blocks this update.

The old app installer required a rollback directory even to
send an app after a one-way system update. With `6b30f17`
the [app transfer](../../web/README.md#updating-the-controller-without-moving-the-engine)
can check the starting archive and component manifest. Wrong
starting archives, changed manifests, changed Web receipts and
unrelated program changes all failed before transfer.

The [single-part build](../alone.md#changing-one-part) reproduced
the controller twice. Only `lumo-web` and the system version
changed between `8f89b7892d3d` and `b8738c5a531c`. One closed
guest kept the update and checked all twelve programs and libraries.
Using a test address, it added the earlier configured Litefin
and then installed the new package. Both passed file readback.

The M60-D1 kept the system update, with unchanged Cast identity
and Web Engine. The previous Litefin package rebuilt byte for
byte. We then updated just Litefin, keeping its server and login
policy. The TV confirmed the new package digest and verified
all three Web apps. The paired remote interface listed four
apps, including Litefin and Lumo Player. HDMI-5 stayed at
1080p120 SDR with low latency on. No pending trial.

The app now includes the paused sound and caption changes and
the conversion checks above. Back through track menus still
needs the viewer change. No launch, sign-in, playback or panel
observation during this install. The earlier app can be restored
with the same transfer procedure while signed out.

## Where the start of a web app goes

**December 30, 2026 · two ARM guests, not on the TV**

Each start now leaves one line in the TV's log: the time to the first picture, its four parts and
what the TV read from storage meanwhile. It names no app. The parts come from the moments at which the
kernel saw the processes begin, so the engine stayed as it is.

| Screen check, in ms | Checks | Sandboxes | Viewer | Page | First picture |
| --- | ---: | ---: | ---: | ---: | ---: |
| Opened again at once, twice | 20 | 50 to 60 | 280 to 300 | 535 to 574 | 895 to 944 |
| As after a start of the TV, six times | 3230 to 4230 | 80 to 120 | 380 to 560 | 1356 to 2003 | 5076 to 6613 |
| The same, after Hub was open for 8 s, twice | 20 to 40 | 90 to 130 | 420 to 500 | 1343 to 1351 | 1933 to 1961 |
| The same, OK right after Hub opened, twice | 410 to 690 | 80 | 340 to 390 | 1349 to 1383 | 2229 to 2493 |

"As after a start" means an empty file cache and no mark of an earlier check. The complete check then
reads all 168 MB of the engine. With a mark but an empty file cache, a start read 81 MiB and took 4.1 and
4.4 s. After the files were read ahead it took 2.3 and 2.4 s. The guest's storage and processor are not
those of the TV, so only the shares count. The TV took 3.0 s for Screen check before.

**What changed.** When Hub opens on a TV with web apps, Base runs `lumo-web ready` with the lowest
priority. It makes the check and reads ahead what a start uses, 119 of the 168 MB. That took 3.5 to
3.7 s in the guest, once after each start of the TV, and 1.2 to 1.4 s when only the files had left the memory. No
process stays, and the file cache gives way when something else needs the memory. An app that opens
meanwhile waits for the check that already runs. The check itself is the same as before.

**Still open.** The dynamic loader takes about 40 % of a start with everything in memory, by looking
every 5 ms at what the processes do. The viewer and then the page's process each resolve 25,629 names
and 370,041 addresses of the same libraries, one after the other. The page's process could load them
while the viewer still starts. That would save about 0.2 s of 0.9 s in the guest and needs a new engine.
Both this and the websites of [`opens`](../../web/README.md#install-an-app-from-a-usb-drive) came
with [the next engine](#the-page-process-starts-early-and-an-app-can-open-a-website).
A start right after another visit ended can wait up to 0.8 s for the kernel at its first sandboxes.

## The page process starts early, and an app can open a website

**December 30, 2026 · one ARM guest, not on the TV**

**Early start.** WebKit's own two programs for the page and the network only call one function each of the
library. WebKit names their connection as an argument, so they could not start before the viewer asked for
them. [`worker.c`](../../web/runtime/worker.c) takes their place in the engine. It starts with the visit,
loads the library beside the viewer and then waits for the connection in the same finished sandbox.

| Screen check, median of 8 starts each, in turns | Before | Now |
| --- | ---: | ---: |
| First picture | 944 ms | 838 ms |
| From the start of the viewer | 846 ms | 732 ms |

That is 0.1 s, not the 0.2 s expected above, because three processes now load at the same time. Through
Hub the sample app took 667 and 615 ms, and 806 ms in the package before.

**A website.** The viewer goes to the address that a package `opens`, with the rules in
[the README](../../web/README.md#install-an-app-from-a-usb-drive). The guest had no way out. A made-up website, a
name server and a throwaway certificate authority ran on the computer, and the engine of this one guest
trusted that authority.

| Case | Result |
| --- | --- |
| A page with a frame of another host and a picture that never arrives | Both shown. The keys work although the page never finishes loading |
| Links to another host and to http, a new window | The page stays. The other host is asked, but nothing of its answer appears |
| A link, then a step inside the page, then Back three times | The step, the first page, then Hub. A question of the page before leaving stops nothing |
| Exit on the second page | Hub at once |
| No such name, a certificate of nobody, a redirect to another host | The app's own page after 0.8 to 1.2 s |
| A server that accepts and says nothing | The app's own page after 10.7 s |

Base took Back only from Litefin and Immich Lite. Now the viewer alone decides that, and an older Base
closes the app with the first Back.

**It also brings** the viewer changes from December 29 that waited for an engine: Back inside Litefin's track
and settings menus, no late text or key in the next page, and forgetting the old sign-in when a new one is
too large to save. The viewer on the TV was built before them.

**Nothing at home.** The network process of such a website has a user of its own, 26204, and `lumo-net` lets
that one reach only public addresses and the name servers. In a second guest, with Base, `lumo-net`, `lumo-web`
and the engine in one release, a made-up device at home had a name and a valid certificate:

| Who asks for it | Result |
| --- | --- |
| An app with pages of its own, as the control | The device was asked, as before |
| A website, with a picture, a frame and a script | Only its name was looked up. The website's own host still answered |
| An app that opens the device itself as its website | The app's own page after 10.5 s |

**Not checked.** A real service, a film on such a website and the TV itself.
