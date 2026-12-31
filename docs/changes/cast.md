# Chromecast sound and video

**December 27, 2026 · M60-D1 player update**

**The TV kept the [shared picture update](#shared-pictures-on-the-tv).**
With the same silent clips before and after the update, the 720p30
source went from 202 to 247 fresh exchanges of 300. The 720p60
source went from 285 to 370 of 600. The latter still took about
three extra seconds to finish. The owner confirmed clear audio on the earlier
[sound level correction](#sound-level-correction). The
[chip decoder trial](#on-the-tv) restarted the set unexpectedly.
[Rollback](#verified-rollback) preceded the separate software update.
Do not use that release again. Its mistake is
[understood](graphics-review.md#the-chips-decoder-and-the-memory-guard), and the
chip's decoder takes 4K at 60 pictures per second on the TV with a corrected
mapping. A player on it is being built.

## Starting point

At `be79f5e` Lumo can show the receiver's pages. Its library acknowledges
media buffers without playing them. On the owner's installed build the
phone opened YouTube, playback did not start and the owner saw a signed-out
message. The cause of that message is unknown.

The first player passed clear samples and H.264 pictures from the
[receiver library](../../cast/src/media.rs) to the base. The base
controlled the sound processor, the hardware video decoder and the TV's
existing output settings. The browser could neither name a chip function
nor give the base an address. The receiver remains an
[optional extra](../alone.md#chromecast). The new
[software video trial](#software-video-in-the-guest) keeps compressed
pictures away from the base.

## Offline comparison

Use the same bare system and locked firmware in each fresh guest. The
guest includes the current Hub and Web changes. Neither app supplies any
of the test media. There is no network, account, physical phone or TV.
A test launcher starts the owner's local receiver in its offline test mode
with a local page, a stand-in for the signing process and no access to
the TV's credentials. It never passes acceptance of Google's terms.
The virtual phone selects inputs through the base. The page itself
issues play, pause, seek and mute.

1. **Sound.** A local source supplied signed 48 kHz stereo. The left
   output had the 400 Hz tone and the right had 600 Hz. The receiver
   then decoded a separate WebM Opus track to PCM. With a 50 Hz left
   tone instead, the speaker path attenuated it relative to the digital
   path. The base opens the speaker gate only after applying its usual
   protective filter. These measurements come from the emulator’s output buffers.
2. **Picture.** With the sound path in place, feed the decoder H.264
   High at 30 frames per second. Decoded frames alone were insufficient.
   The display still covered them until the decoder and display shared
   their exchange area. Movie mode kept the mixer open across a change
   of resolution. The test checked the mixer, changes in the moving
   pattern and a colored marker in the receiver's layer over it.
3. **Together.** The [test page](../../cast/tests/clip.py) generates its
   own moving picture and tones. With `play --b-frames --cue`, a change
   from 1280 × 720 to 1920 × 1080 and a change from 600 to 900 Hz are
   scheduled together. The left channel stays at 400 Hz. In one run the
   speaker cue preceded the decoder's first new-size picture by 41 ms.
   This compares two software signals. The mixer adopted the new width
   later. A camera and microphone would be needed to measure the physical
   TV's synchronization. The browser reported the end at 5.067 seconds.
4. **Controls.** Tests during development covered pause and resume, seek,
   mute and a second play. A separate audio-only run ended at 5.021 s.
   In a final check with the prepared base and library, the virtual phone
   left Chromecast during the clip. The HDMI chart and both reference tones
   returned. Reselecting Chromecast resumed the picture and sound and the
   clip reached its end. There were no watchdog resets.

With the prepared base and library, the offline test recorded 69
distinct uncovered decoder frames at 720p and 72 at 1080p. The speaker
cue preceded the new-size picture by 61 ms in this run. No speaker
samples were lost. A separate test with the same MP4 as the physical
trial reported 10.005 s at the end, all 300 H.264 frames submitted, and
five 440 Hz beeps followed by five 660 Hz beeps.

The launcher for these offline checks substitutes a local page for the
ordinary operating mode. A separate check used the prepared library as
a read-only mount over the old one in the receiver image. The launcher
and old image are sufficient to restore the old behavior when the mount
is absent. The original card's checksum matched after each comparison.

## Installation and undo

For the first player, the [release builder](../alone.md#building-the-playback-library)
changed just the base, Cast launcher, Lumo receiver library and version.
The check covered modes and links.
The archive reader opened and compared the new package. In a private mount
namespace the external release manager selected and settled each archive
in turn, then reopened and compared the starting tree byte for byte.
The extra library was gone after the return. This exercises the updater
outside the player. It cannot establish recovery on hardware.

The owner approved a single installation and restart. The TV reported
the new version kept, with no second version waiting. All ten executable
and library readbacks matched the archive, including the library in the
running receiver's private filesystem. A new owner login, the paired
remote, both installed web apps and HDMI-5 were available. The USB drive,
receiver image and login configuration were left alone.

The PC retained the preceding release and a reverse receipt for the
ordinary prepared updater. It can change the launcher and the base
together from outside the player. The original library remains in the
unchanged image.

## On the TV

The first test used a generated ten-second 1280 × 720 H.264 clip with
48 kHz stereo AAC. The receiver opened the media app, but the PC firewall
blocked its request. The clip server sent no bytes. The sender stayed at
zero and the player gave no progress reading. HDMI-5 returned.

For the approved retry, a temporary PC rule allowed the TV alone to reach
the clip port. The TV fetched the whole file in one request. The receiver
reported buffering, then playing at 0.0 s. No positive position or end
event reached the sender. The paired remote and a fresh owner login
both stopped answering. The first request to return to HDMI failed.
The second worked. A fresh uptime of 31 seconds confirmed an unexpected
restart. No restart command was sent during playback.

The temporary rule was removed and the PC's input rules matched their
previous state. The release was still kept. HDMI-5 at 1080p, both web
apps, the paired remote, the ten executable and library readbacks and
the new library in the receiver were confirmed again. The kernel log
was from the new boot. It cannot locate the failure in the old boot.
The owner did not see or hear the trial. There is no independent
confirmation of picture or sound.

## Verified rollback

The owner approved a return to the previous version. The external
updater restarted the TV once and reported the previous release kept
in 77 seconds. A fresh login confirmed there was no pending version.
All nine programs matched the previous archive. The extra bridge was
absent. The running receiver saw the original image library byte for
byte. It answered a status request while idle. The paired remote listed
Chromecast and reported HDMI-5 at 1080p. The Web Engine and both apps
remained available. No further clip was sent. The restored version can
show the Cast screen and has no media player.

## Software video in the guest

The control is the screen-only release restored on the TV. Rebuild its
three playback components together in a private copy, keeping the other
programs, settings and receiver image unchanged. The
[release builder](../alone.md#building-the-playback-library) adds the
decoder license and updates the version. The saved source produced the
same archive on a fresh build. The release manager opened and compared
both versions after selecting the update and again after undo. A
separate guest with a fresh login key ran both updates over a closed
virtual cable. The same paired phone, login and HDMI-5 selection
worked at each stage. Nine, ten and nine installed files matched
the control, candidate and restored control, respectively.

The [receiver library](../../cast/src/media/session.rs) sends clear H.264
and 48 kHz stereo over a private socket. A [separate
process](../../cast/src/player.rs) decodes video with the pinned FFmpeg
library. It has no device or network connection. The
[display helper](../../cast/src/screen.rs) combines each picture with
the browser controls on the receiver's existing layer. Two separate
frames starting 96 MiB into display memory leave the menu, receiver
pages and Web's frames alone. During playback the display releases a
frame's shared memory as soon as it has copied the pixels. At the end it
also confirms a successful display exchange. This keeps the receiver
from clearing the final picture when the clock overtakes the decoder.

Only the [base](../../base/src/media.rs) opens the audio path. It waits
for Chromecast to be selected and the display to be ready. The audio
processor supplies the clock for sound. Silent video uses monotonic time.
A pause or a trip to HDMI freezes the position. On return, pending stops
and seeks take precedence over replaying saved audio. Changing the input
releases the sound outputs. The PCM writer checks the firmware's queue
against two known layouts, uses an uncached mapping and orders writes
before publishing the next position. Two seconds without progress while
samples are waiting ends the stream if calls are returning. A blocked
driver call remains a risk. The player also limits how long it waits
for clock replies while playing. An explicit hold suspends that timer.
A seek resets the audio timeline. Untimed packets following pre-roll use
the duration of every decoded sample, including discarded samples.

### What reached the outputs

Each run starts a disposable, disconnected guest with the original
Google receiver, a test launcher and no credentials. The launcher
passes an unaccepted configuration and opens a generated page. The
player, display helper, library and base come from the prepared ARM
archive. The phone stand-in operates the guest through the base.
The test reads the final panel and output samples independently of the
browser's reports.

| Check | Observed in the software player guest |
| --- | --- |
| Ten-second MP4 from the on-set test | The browser reached 10.005 s. A loopback HTTP request transferred all 2,996,301 bytes. Both outputs of the stereo pair carried five 440 Hz beeps followed by five at 660 Hz. The moving pattern remained visible under the browser overlay. |
| 720p to 1080p with B-pictures | A [counter](../../cast/tests/clip.py) in the image identified 127 of 150 distinct pictures in one panel sample run, including 1 and 150. The 900 Hz cue followed the panel transition by 21 ms on the host. |
| Non-square pixels | Both 960×720 and 1440×1080 pictures with 4:3 sample aspect occupied the 16:9 canvas. The same counter positions and final picture were visible. |
| Play, pause, seek and repeat | The panel and speaker gaps during a 14 s pause were 14.14 s and 14.15 s. A separate seek jumped from the first segment into the second. Two consecutive plays each reached the last picture. |
| Remote and audio | Volume up and down changed the amplifier by one half-decibel step each. Mute silenced both channels and a second press restored them. The browser's own mute left video playing. |
| Other input and exit | Leaving during playback for HDMI-5 and returning resumed the clip. Turning Cast off mid-play returned directly to the prior HDMI-5 input. The receiver, display and player processes exited. |
| Cast sender controls | A change from 50% to 40% reduced the level by 6 dB on both channels. Both recovered on return to 50%. Another run showed 26 changing pictures during 1.11 s of sender mute. |
| Longer clip | The 24 s version crossed repeated PCM queue wraps and played 12 beeps of each frequency with no sample loss. |
| Silent video | The numbered clip reached picture 150. A separate one-picture-per-second clip presented all eight slides in order. |

The HTTP test recognizes the moving pattern independently of the browser
overlay. The overlay can appear seconds later. Two sample runs showed the
first picture within 3 ms of the first beep. The Cast endpoint answered
status and volume requests. It explicitly reported the default media
application unavailable in the disconnected guest. The page started the
movie in these runs.

The panel numbers count distinct samples collected by the host. A missing
sample alone cannot distinguish a skipped frame from an interval between
observations. Neither the sample count nor the timing predicts performance
on the physical TV. The guest reported no watchdog reset. The reference
card matched after each check.

## Software playback on the TV

A separately approved update installed the software player. The external
updater restarted the TV once and reported the new release kept with
nothing pending. All ten files matched. The running receiver had the new
library. The paired remote, owner login and both Web apps remained available.

A PC sender launched the original receiver's default media app and sent
one ten-second, 720p30 H.264 and 48 kHz stereo AAC clip. The TV fetched
all 2,996,301 bytes in one request. It briefly buffered again after the
first playing report. The base reported clock positions of 1,002 and
3,018 ms. The sender advanced to 10.005333 s and received `FINISHED`.
There was no restart, reported audio stall or known playback error.
The receiver returned to idle. HDMI-5 at 1080p, both apps, owner access
and the ten files were verified again. The one-port PC rule was removed
and the input chain matched its starting state.

**The owner saw video skip while sound continued and found the sound very
low.** Completing the clip does not establish smooth playback. The test
file peaked at −28.2 dBFS. The receiver reported 50% after playback.
The player's 60 dB scale applies another 30 dB of attenuation at that
setting before the TV's output controls. Neither the external output
level nor individual display times were measured on the set.

## Sound level correction

The first software player was the control. The only playback change was
the [receiver library's default level](../../cast/src/lib.rs) for normal
media, from 0.5 to 1.0. At 1.0 the original samples reach the TV's audio
path without the extra 30 dB cut. Sender volume, mute, output limits and
the app's own volume still apply. The receiver remembers sender changes
between plays while it runs. Restarting the receiver resets the media
level to 1.0.

**Disconnected guest.** With the same file, the peak on each channel
rose from −58.52 to −28.53 dBFS. Lowering the sender level from 1.0 to
0.9 reduced both channels by 6 dB. Both recovered at 1.0. Sender mute
and the remote's volume and mute controls still worked.

**TV replay.** The owner approved the sound update separately. The
updater restarted the TV once as planned. All ten installed files and
the library in the running receiver matched the update. The PC sender
replayed the same ten-second 720p30 clip. A single HTTP GET transferred
all 2,996,301 bytes. The sender received `FINISHED` at 10.005333 s.

The receiver reported a level of 1.0 with mute off before and after the
replay. The TV and sound bar kept their settings. The owner described
the sound as **“Normal and clear”**. HDMI-5 returned at 1080p. Both Web
apps and owner access remained available. The temporary PC rule for the
clip port was removed. The owner later requested a standing PC rule
limited to this TV, which is now in place.

The sound update left the video path unchanged. Its rollback target was
the first software player. The [next trial](#video-timing-on-the-tv)
measured the gaps between successful exchanges of new pictures.

## Video timing in the guest

Use the sound-corrected release as the control. Only the Cast executable
and release version change. The [player](../../cast/src/player.rs) still
uses the measured sound clock for receiver replies. To schedule pictures
between clock readings it smooths small variations, corrects a full refresh
of drift immediately and stops extrapolating after 50 ms. Pause, a held
input or a seek cancels that estimate.

* A [decoder thread](../../cast/src/player/worker.rs) owns the FFmpeg
  context. The player can serve the clock, display, sound and controls
  while waiting for a decode call. It holds at most one additional
  compressed picture or end marker and preserves stream order.
* The decoder writes tightly packed YUV planes directly into the existing
  private frame file. Other layouts use the checked copy path. A receipt
  still protects that file from reuse until the display has read it.
* For square 720p and 1080p studio-range HD the [compositor](../../cast/src/paint.rs)
  converts only the groups needed to repaint changing pixels and controls.
  Small strips keep narrow changes from forcing a full-width conversion.
  Both alternating frames track their own pending changes.
* The player can send the next picture for preparation up to one refresh
  early. An optional monotonic time in the private [frame packet](../../cast/src/pictures.rs)
  lets the display charge the copy and paint against the same budget. It
  requests the exchange half a 60 Hz refresh before the target. A late
  frame goes straight to the driver. The extra preparation time cannot
  make a later frame replace a picture that is still due.

### Measuring delivery

[Totals](../../cast/src/timing.rs) on completion or clear distinguish
decoder output, overwritten or skipped frames, copies sent and exchanges
of fresh pictures. A copy receipt releases memory. An exchange counts a
driver call that returned successfully. Neither can establish exactly
what the owner saw. Pauses count in wall-clock gap measurements.

In the emulator a separate observer counts picture refreshes between
movie-buffer changes. It includes browser control repaints. At 30 fps
on the approximately 60 Hz guest display, most gaps should be two
refreshes. At 24 fps the expected pattern alternates two and three.
For a ten-second 720p30 MP4 the control showed two-refresh gaps in 396
of 598 intervals over two local HTTP runs. The new build showed 286 of
300 in one such run and 291 of 300 while a sender adjusted volume.
Both delivered 300 decoded pictures, 300 copies and 300 fresh exchanges,
and both returned to HDMI with the ten tones and no lost audio samples.

Timing depends on host load. A busy run over the simulated cable delivered
all file bytes and decoded all 300 pictures, but the player skipped 40
to keep up with sound. A second play of a numbered clip in the same
guest can have different results. The general scaler for non-square
pixels also costs more time. Keep the panel, mixer, player and speaker
measurements separate when comparing versions.

The external updater installed the candidate in a headless guest and
restored the preceding release. All ten files matched the corresponding
archive after each change. The same paired remote, login and HDMI-5
worked after the update and its inverse.

### Continuing through a change of resolution

The [append test](../../cast/tests/clip.py) plays a generated eight-second
clip with H.264 High video and stereo Opus at 48 kHz. The [test page](../../cast/tests/clip.html)
starts the 720p segment, waits until the media clock passes a second and
then appends the 1080p segment at four seconds. Both parts carry 120
numbered pictures. The first phone trial had stopped around six seconds,
so this test requires visible movement past that point and the final
number on the panel. The audio changes pitch at the first 1080p picture.

In a guest with the timing update, the second segment was appended at
1.14 s. The player decoded all 240 pictures. It exchanged 202, and the
panel sampler saw 192 distinct numbers, including 38 past six seconds
and the last picture. Both tone pairs were detected with no dropped
speaker samples. The page ended at the higher resolution and the guest
returned to HDMI. This demonstrates local Media Source playback with
the requested formats. It cannot establish the behavior of a phone
sender, account session or online service.

## Video timing on the TV

The normal updater installed the [guest-tested timing change](#video-timing-in-the-guest)
over the sound-corrected release. It restarted the TV once as planned
and confirmed the update after 77.4 s. Only the Cast executable and
release version changed. The preceding sound-corrected release is the
rollback target.

The TV fetched the same generated ten-second 720p30 MP4 from the PC in
one HTTP GET of 2,996,301 bytes. After a brief return to buffering near
the start, the sender's last positive position was 9.424 s. The next
status was `IDLE` with reason `FINISHED`. The base reported media clock
positions of 1,009 and 3,028 ms. No playback error, long audio call or
unexpected restart was reported.

**The player decoded 300 pictures and sent 93.** The display completed
93 exchanges of new pictures. The player discarded 121 obsolete pictures
as it queued decoder output. It skipped another 86 when several were
due together. No picture replaced another with the same timestamp or
was dropped for lack of queue space.

| Measured on the TV | Mean (µs) | Maximum (µs) |
| --- | ---: | ---: |
| Decode | 19,627 | 155,571 |
| Send to the display helper | 4,968 | 15,119 |
| Receive in the display helper | 15,705 | 33,944 |
| Paint | 83,271 | 292,435 |
| Driver exchange | 8,598 | 16,514 |
| Gap between fresh exchanges | 106,344 | 316,681 |
| Absolute difference between consecutive gaps | 17,038 | 83,805 |

Of the 92 gaps, 62 exceeded 50 ms. At 30 pictures per second a new
picture is due every 33.3 ms. Painting alone took about 2.5 times
that long on average, the longest measured stage. These are elapsed
times. Work in different processes can overlap. The counters show
which exchanges completed. They cannot establish when the panel
showed each picture. This run had no in-room assessment.
This CPU renderer was the control for the [GPU trial](#cast-graphics-on-the-tv).

HDMI-5 returned at 1080p. The update was kept with nothing pending.
All ten files and the running receiver library matched the release.
The paired remote, owner login and both Web apps remained available.
The receiver was idle at 1.0 with mute off. The standing PC rule was
unchanged and the clip server had stopped listening.

## Widescreen scaling in the emulator

A separate experiment addresses 960×720 and 1440×1080 pictures whose
sample aspect is 4:3. Each should fill a 16:9 display. The previous
scaler converted and wrote a complete 1920×1080 frame every time.
The [change tracker](../../cast/src/paint/changes.rs) now maps each
32×2 block of input samples to the output pixels that actually use it.
At 1440 columns, three adjacent 32-column blocks cover 43, 42 and
43 columns on the screen.

For studio-range BT.709, the [ARM converter](../../m60/media/color.c)
expands each selected span from its right edge, so unread source
pixels are never overwritten. It repeats each pixel twice at 960
columns. At 1440 columns each three pixels become four by repeating
the middle pixel. The existing scaling rules apply to other aspect
ratios. The general converter still covers full range and SD color.

The ARM tests compared every pixel in a band with the pixel selected
independently from an unscaled reference. They also checked narrow
changes, display buffer reuse and placement of browser controls. The
new scaler is separate from the timing update and has only run in
tests. In a guest the general scaler exchanged 69 of 150 fresh pictures
in one run. With the new scaler, 144 reached exchange and the observer
saw 139 numbers, including the first and last. Both runs lost zero
speaker samples. Host loads differed. The TV still needs its own
observation of playback quality.

## Smaller streaming pictures

The general scaler converts a pair of
source pixels once, sharing their chroma. It enlarges that converted
row using a column map for the current picture size and aspect ratio.
Changes to either chroma plane, luma row or browser controls still
reach both alternating display buffers. Erasing a control restores the
black border even if it is only one row tall.

The `small` case of the [local clip](../../cast/tests/clip.py) starts at
640×360 and continues at 854×480, each with 75 pictures at 30 Hz. A
headless ARM comparison of the same decoded data matched all 150
pictures pixel for pixel. With two warmup frames per size, the
comparison and redraw used about 45% and 39% of the previous CPU
time respectively, writing to memory. The M60 emulator exchanged all
150 pictures in one quiet run with both tones and no missing speaker
samples. Its panel sampler saw 145 distinct numbers. The timing
update for the TV is separate from this experiment.

## Waiting for video at startup

A first video-only fragment can be shorter than the decoder's reference
window. In a direct [receiver test](../../cast/src/media/tests.rs), a
clock query during that wait could make the next packet fail. The
[session](../../cast/src/media/session.rs) now distinguishes incomplete
input from an overdue reply. A blocked send, running clock, sound,
sixth video packet or final drain still starts the normal deadline.
Disconnection and decoder errors remain terminal. A delayed fragment
in the guest browser played on both versions. This is a separate
library change with no physical trial.

## Cast graphics on the TV

The [graphics launcher](cast-presentation.md#starting-graphics-with-the-receiver)
starts the compositor with the receiver. The GPU converts, scales and
blends the video with the receiver's controls. H.264 decoding stays in
software. Only the launcher and version changed. The rollback target is
the [preceding CPU renderer](#video-timing-on-the-tv). The separate
scaler and startup experiments above were outside this update.

The normal update took 76.5 s and included one planned restart. The TV
kept the release. Separate ten-second warnings preceded the restart and
the interruption of HDMI-5. Both graphics processes were running while
the receiver was idle. One HTTP GET transferred all 2,996,301 bytes of
the same generated ten-second 720p30 MP4. Playback briefly returned to
buffering at startup. The sender's last positive position was 9.370572 s
before `FINISHED`. No long audio calls, playback errors or resets were
reported.

**Delivery.** The player decoded all 300 pictures and sent 151. The GPU
drew 151 with zero repeats. All 151 reached a fresh display exchange.
The player discarded 107 obsolete pictures and skipped 42 when several
were due together. There were no replacements or queue capacity drops.
The display helper uploaded 110,991,360 bytes across 20 updates to the
receiver's controls. On 64 occasions preparation of a picture began
before the previous exchange finished.

| Measured on the TV | Mean (µs) | Maximum (µs) |
| --- | ---: | ---: |
| Decode | 18,963 | 129,002 |
| Send to the display helper | 6,888 | 30,549 |
| Receive in the display helper | 6,029 | 39,261 |
| Paint | 56,088 | 339,955 |
| Display exchange | 8,685 | 22,031 |
| Gap between fresh exchanges | 64,669 | 350,035 |
| Absolute difference between consecutive gaps | 64,663 | 299,943 |

Mean paint time fell from 83.271 to 56.088 ms. A 30 fps source provides
33.3 ms per picture. Gaps over 50 ms fell from 62 of 92 to 46 of 150,
but the longest gap grew from 316.681 to 350.035 ms. The two runs
delivered about 9.3 and 15.1 fresh movie pictures per second of source
material. These counters measure Cast movie throughput. Menu speed,
panel refreshes and the experience in the room were unobserved.

HDMI-5 returned at 1080p. All ten files and the running receiver library
matched. Owner access, remote pairing and both enabled Web apps were
intact. The receiver was idle at 1.0 with mute off. The saved PC rule
remained in place and the clip server had stopped listening.

### First 720p60 check

A separate ten-second source with 600 numbered pictures reached the
TV in one complete HTTP transfer. Playback stopped with a pipeline
error after a last reported position of 6.34 s. The software decoder
produced 333 pictures. Only 39 reached display exchange and 36 of 38
gaps exceeded 50 ms. Twenty receiver updates sent 116,720,640 bytes.
The phone recording yielded too few readable markers and no reliable
tone matches for an independent panel or sound measurement. It was
discarded. The TV stayed up and returned to HDMI-5. The error did not
identify the failed stage.

## Reading controls outside the presentation thread

Starting with the CPU menu timing release, only the Cast launcher and
version changed. The [worker and blend](cast-presentation.md#updating-the-receivers-controls-during-a-movie)
keep one browser page in flight. The read and scan can overlap video.
The display helper still sends each changed tile and waits for its
upload before drawing with it. The player reports its reason for
stopping, peak queue depth and worst delay relative to the base clock.
The update can be undone by selecting the saved CPU menu release.

The paired guest kept, then removed, the change. All ten files matched
after each selection. HTTP playback, the large shade, pause, a seek,
switching away and ending the receiver all passed. In the 60 fps
guest trial 469 of 600 pictures reached the mixer. All ten cues were
detected and the speaker sampler lost no samples.

**TV comparison.** After one planned restart both graphics processes
were present at idle. The same ten-second 720p30 MP4 finished. All 300
pictures decoded, 31 were obsolete and 74 were combined with later
pictures. The GPU drew 195 with no repeats. All 195 completed fresh
exchanges. The original file and sender were unchanged, but the
receiver updated its controls 24 times in this trial and 20 previously.

| Measured on TV at 720p30 | Early GPU | Worker |
| --- | ---: | ---: |
| Fresh exchanges of 300 | 151 | 195 |
| Mean time to prepare a picture (ms) | 56.088 | 39.378 |
| Longest gap (ms) | 350.035 | 183.465 |
| Gaps over 50 ms | 46 / 150 | 72 / 194 |
| Mean absolute gap change (ms) | 64.663 | 27.778 |
| Control upload bytes | 110,991,360 | 134,799,360 |

Every page read ran on the worker. Mean read and scan took 85.278
and 33.708 ms respectively. The presenter spent 39.005 ms sending
each tile and 31.002 ms waiting for its receipt. The 31.073 ms driver
upload overlaps that work. Mean draw took 30.096 ms. Most of a 30 fps
picture's 33.3 ms budget is already spent on the draw alone.

**60 fps.** Repeating the first 600-picture test with the same bytes
reached 7.658 s, then the sender reported a decode error. The decoder
itself reported no fault. The base returned a failure after a sound
packet could not fit in its queue for two seconds. By 3.010 s the base
had accepted a total of 82,944 stereo pairs (1.728 s at 48 kHz).
This counter measures cumulative input. The decoder fell as far as
2.713 s behind the clock. It produced 310 pictures. The GPU exchanged
122 fresh pictures and two redraws. A slow video packet can delay sound
on the shared connection. The cause of the eventual queue stall needs
a separate check.

Both tests used one complete HTTP transfer, separate advance warnings,
and no recording. HDMI-5 returned at 1080p. The receiver was idle with
volume 1.0, unmuted. All ten files matched, both Web apps remained
enabled and the PC server was closed. The TV kept the release with
nothing pending.

## Keeping audio flowing under decoder load

**Change.** The browser bridge and the player share a connection for
compressed video, sound and control messages. A full decoder mailbox
could stop the player from reading any of them. The player now grants
space for six compressed pictures to start, then keeps no more than
one decoding and one waiting as the decoded queue fills. The bridge
holds extra video back while continuing to forward sound. Decoded
pictures still have room for reordering and drain. The update changes
the launcher and receiver library together. It keeps the installed base,
Web software and license. The previous pair is the undo.

**Comparison in the guest.** A test worker took at least 23 ms per
packet and 207 ms every sixtieth. The controls build reproduced the
sound queue deadline at 6.836 s. By the three-second observation it
had accepted 643 ms less sound than elapsed. With video credits it
had accepted 336 ms more, played all ten cues and finished at
10.005333 s. Video still fell 7.058 s behind. The delay was confined
to the disposable worker. An ordinary run exchanged 546 of 600 fresh
pictures. A separate paired guest installed and reversed the actual
release and verified ten files, login and the remote each time.

**On the TV.** The 720p60 file completed for the first time. The
sender spent another 4.3 s buffering at the end while late pictures
drained. At the three-second sample the base had accepted about
295 ms more sound than elapsed. The previous run was 1.282 s behind.
The counter measures input to the audio path. No recording was made.

| Ten-second source | 720p60 | 720p30 |
| --- | ---: | ---: |
| Decoded / fresh exchanges | 600 / 278 | 300 / 193 |
| Obsolete / coalesced | 322 / 0 | 33 / 74 |
| Peak decoder lag (ms) | 4,623 | 138 |
| Mean decode (ms) | 21.94 | 19.03 |
| Mean picture send / receive (ms) | 6.60 / 9.12 | 6.93 / 7.36 |
| Mean draw (ms) | 31.62 | 30.37 |
| Mean / longest fresh gap (ms) | 51.28 / 166.62 | 50.58 / 166.55 |

The 30 fps control stayed near its previous 195 fresh exchanges.
The 60 fps sample spans about 14.2 s between the first and last
fresh exchanges. Both average about 20 fresh pictures per second.
A successful finish alone cannot establish smooth motion or sync.
The TV kept the change after one restart. It returned to HDMI-5 after
both clips with owner access, remote and both Web apps intact.

## Shared pictures on the TV

**December 27, 2026.** The control included the new Web viewer and
Settings menu. The only change to a running program was the Cast
launcher. Its [shared picture file](cast-presentation.md#releasing-a-picture-after-the-renderer-reads-it)
lets the GPU process read the decoded planes directly. The receiver
library, decoder policy, base, Web and menu stayed the same. A paired
guest verified the package and its exact reverse before the TV update.

The PC sent the same two ten-second movies before and after the
update. Each had one video track and no audio track. Removing the
sound retained every compressed picture and timestamp. These movies
use elapsed time. Compare each with its own silent control because
the previous sound tests also used an audio clock and a PCM queue.

| 720p source | Transfer | Fresh / source | Fresh per second | Gaps over 50 ms | Worst gap | Peak decoder lag |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 60 fps | Previous | 285 / 600 | 19.86 | 104 | 267 ms | 4,410 ms |
| 60 fps | Shared | 370 / 600 | 28.17 | 62 | 160 ms | 3,066 ms |
| 30 fps | Previous | 202 / 300 | 20.20 | 80 | 200 ms | 0 ms |
| 30 fps | Shared | 247 / 300 | 24.85 | 53 | 166 ms | 0 ms |

Each row represents one play. The rate is the reciprocal of the mean
interval between successful exchanges of new pictures. Repainting
controls over an old picture adds no fresh exchange. On the 60 fps
source the first to last exchange took 14.30 s before and 13.10 s
after. Both 30 fps runs spanned about 9.9 s. The player decoded all
the pictures in each run. Peak lag compares the media clock with the
timestamp of an arriving decoded picture. The 30 fps player still
lost pictures between decoding and display.

| Mean elapsed time (ms) | 60 previous | 60 shared | 30 previous | 30 shared |
| --- | ---: | ---: | ---: | ---: |
| Decode job | 21.31 | 19.19 | 19.91 | 16.91 |
| Send picture | 6.79 | 5.33 | 6.62 | 4.87 |
| Receive picture | 7.99 | 10.88 | 7.18 | 9.30 |
| Paint | 39.47 | 21.81 | 39.71 | 24.37 |
| Display exchange | 10.78 | 10.15 | 10.34 | 8.19 |

The plane uploads moved from paint into receive. They took an
average 9.69 ms at 60 fps and 8.07 ms at 30 fps on the new build.
The stages overlap. Counting the uploads a second time or comparing
draw alone would misstate the effect. On the 30 fps replay the
renderer also received 181.7 MB of controls across 30 page updates.
At 60 fps the average decode job alone exceeded one 16.67 ms source
interval. Measure these costs separately in subsequent trials.

All four transfers completed with zero stereo frames queued at the
one- and three-second checks. The TV kept the update after one planned
restart. The same paired controller restored HDMI-5 at 1080p120 SDR.
A fresh login, all ten program and library files, the live receiver
library, Web runtime and both app digests matched. The Cast receiver
was idle and the clip server closed. No camera or microphone was used.
Physical panel cadence, sound and lip sync remain unmeasured.

## Offline trials after the video queue change

The [shared picture trial](cast-presentation.md#releasing-a-picture-after-the-renderer-reads-it)
removes intermediate copies from the video path. Its release and
rollback passed an isolated paired update in both directions. Keep it
separate from the [partial control uploads](cast-presentation.md#replacing-just-the-changed-rows-of-a-control-page)
and the [decoder catch-up trial](cast-presentation.md#when-decoding-falls-behind-sound).
Only the shared picture transfer has run on the TV in this comparison.

### A page left waiting after a draw fails

The browser may have passed a completed page to the screen helper
when drawing the previous movie frame fails. If the helper retires
the page reader, it must still answer the browser. The screen loop
now checks for a pending exit or visibility message without blocking
on a reader that no longer exists. A host test forces the failure
with an invalid graphics slot and no further messages. The previous
loop stalled. The corrected loop returned the page receipt.

An isolated launcher update and its reverse passed with the paired
guest. The normal path passed play, pause, seek, leaving the input,
stop and two repetitions of the moving tint. For that last check a
single corner gave inconsistent counts under the startup overlay.
A second check across the width of the picture identified all nine
changes and all 150 numbered pictures in both repetitions. The test
now requires that full sequence. This update is separate from the
shared picture trial and has not been installed.

### A pause while late pictures are arriving

Once the player has submitted a picture, pausing must keep it still
even when the decoder returns more pictures behind the frozen clock.
Allow the first picture at a paused start or after a seek. Keep later
pictures in the bounded queue until playback resumes.

The old player failed two host tests for this case. With the pause
change alone on the shared transfer build, an isolated guest held the
picture for 14.03 seconds. The speaker gap was 13.91 seconds. Seeking,
leaving the input, stopping Cast, replay and the virtual remote worked.

### Finishing the last picture

The receiver waits for two things at the end of a movie. The clock
must reach the end of the last picture's display interval and the
screen must answer the final exchange. A stream of identical clock
reports can otherwise leave the receiver waiting forever. Allow four
seconds without progress towards the end, then four seconds for a
missing exchange. Pause and a hidden input suspend those waits.
An audio-only stream has no picture deadline.

Changing only the receiver bridge passed an isolated paired upgrade
and its undo. The guest returned from silent video, audio alone,
sparse video, a seek, pause, an input change, stopping during play,
replay, a clock wrap and the ten-second HTTP clip. The last two
delivered all 720 and 300 pictures respectively to the screen helper.
These tests used the software decoder and virtual audio.

The same clock can stop one step earlier. A queue of future pictures
can hold up the final packet before the receiver sends the end marker.
A second bridge trial extended the check to that wait. Host tests
covered a missing first clock, repeated clock values and a new pause.
The paired guest verified the update and reversal. Silent and sparse
videos, pause, seek, play, stop and replay passed. The paused picture
held for 13.97 seconds with a 14.01 second gap at the simulated speaker.

### Measuring the work of a 720p movie

The [decoded picture trial](cast-presentation.md#a-decoded-picture-the-renderer-can-read-directly)
eliminates the last CPU packing pass for eligible 720p frames. It
uses more shared memory. This is a separate offline experiment on
the full-size display surface.

The [two-size comparison](cast-presentation.md#the-size-of-the-render-target)
asks how much of the graphics work is needed for a 720p source.
A separate [load test](cast-presentation.md#slow-display-and-decoder-together)
measures how far picture timing falls behind sound. The
[upload timing test](cast-presentation.md#how-much-time-is-left-to-draw)
separates the time spent reading the new pixels from drawing them.
These comparisons use disposable guests. The TV comparison used
the original full-size render target.

## What pages hear about the screen

**December 27, 2026 · M60 guest. On the TV since `2bc8219717f0`.** Google's receiver
asks a library of its own for the size and the colors of the screen. Google ships
an empty one, so the receiver counted with a screen of 0 × 0. A page can ask
`cast.__platform__.canDisplayType` before it chooses a stream, and with a size
in the question the answer was always no.

* **Starting state.** Release `82129d558b67`. Its receiver part is that of
  `e01f2d497adc`, which served as the control in most runs.
* **Difference.** [`av_settings.rs`](../../cast/src/av_settings.rs) answers in
  the same library that plays the sound. The launcher also mounts that library
  over Google's empty file. Only `bin/lumo-cast`, `bin/libcast_lumo.so` and the
  version differ. It says 1920 × 1080, no HDR curve, no HDCP and plain stereo,
  which is what the TV has shown so far. The size and the colors go up there,
  together with the codecs in [`media.rs`](../../cast/src/media.rs).
* **It never acts.** The receiver can order the input, standby and wake-up
  through this interface. Every order gets a no, because the base owns them.

| A page asks for | Control | New |
| --- | --- | --- |
| H.264 without a size | yes | yes |
| H.264 720p, 1080p, 1080p30 and 1080p60 | no | yes |
| 1080p with 61 pictures per second, 1440p, 2160p | no | no |
| 1080p with PQ, with HLG or with HDCP 2.2, HEVC | no | no |

**Phones notice one thing.** The receiver used to call Cast's volume that of the
TV. It is a reduction of Cast's own samples, and the receiver says so now. Its
own step for that kind is 5 % per press of a volume key, before 2 %.

**The place of a movie.** The receiver scales it with the screen, so the library
always heard 0 × 0. Now it hears the true rectangle, but nothing uses it yet: in
both builds a movie in a small part of a page shows at full size behind a hole.

**Outcome.** 19 checks passed: play, stop, leaving the input, seek, replay,
pause, a muted, silent, sparse, small and widescreen movie, a moving background,
sound alone, an appended part, a movie file, one over HTTP with the phone's
volume, the phone's mute, the TV's remote and the waiting page. So did the
update and its undo. The PC was busy, and eight checks needed a repetition. The
one for the remote fails now and then in both builds, because the speakers are
still muted when it begins (new 2 of 3 passed, control 1 of 5). The one with
colored shades over a movie failed three of three times in both. The receiver
first answered a phone after 4.0 to 6.0 s, before 5.0 to 10.0 s (three starts).

**Undo.** Install the preceding release. Its launcher leaves Google's file alone.

## What apps keep on the TV

**December 27, 2026 · M60 guest and TV.** An app that somebody casts can store
settings or a sign-in in the browser. The receiver's storage is in memory only, so each start of
the receiver gave every app an empty one.

* **Starting state.** The sources after release `56e0606d1fe9`. With its programs, a page
  that had stored a value found nothing after a restart.
* **Difference.** [`pages.rs`](../../cast/src/pages.rs) copies the local storage of all pages
  into `/data/lumo-cast/pages` and gives it back before the next start. The receiver writes a
  change after 5 to 47 s, but at once when it is asked to end. So `lumo-cast` gives it up to
  2 s for its end, and the base waits for its programs before it turns the power off.
* **The owner's choice.** **Remember App Data** begins with On. The
  [base](../../base/src/parts.rs) deletes the copy as soon as somebody turns it or **Google
  Chromecast** off, and for an extra that is taken away. Before, such an extra left its folder
  behind.
* **Limits.** One copy at most every five minutes and one at the end, 16 MB at most, and only
  if 32 MB stay free. YouTube stores the speed of the line about every 40 s during a video.

**YouTube does not stay signed in.** Its page for Cast never stores the account, so nothing on
the TV can keep it. What it does keep are the number of its screen, the measured speed of the
line and that it has shown its notice about being signed out. On the PC a video began in the
same size with and without that speed, so it is open whether it helps on the TV.

| What a page finds | Result |
| --- | --- |
| after Eco Mode, with a change one second before | the change |
| after a restart of the TV | the change |
| after a hard end of the receiver or of `lumo-cast` | the last copy, or a newer value |
| after the power went during a write, 14 times | the last copy or the new one, never a half one |
| after either switch was off, even for less than a second | nothing |
| after the network was off | not tried with a page, but the copy stays |
| with half a file, an empty one or wrong bits in it | nothing, and it can store again |
| with 20 MB or nothing free in the storage of the TV | the last copy, and new ones once there is space |
| 10 MB from one page, stored a second before Eco Mode | all of it |
| 20 MB from two pages, which is more than the limit | nothing, with one line in the log, and it can store again |

**Outcome.** All of this passed with Google's receiver and a page of our own. The guest found
three faults on the way. After `extra cast remove` the image came back if the power went within
seconds. That command now waits for the card. A switch that was off for less than five seconds
deleted nothing, because the base looked at its last wish only. Now it ends the program at once
and deletes. And after several faults in a row, it counted that end as one more and waited up to
a minute. The TV was off after 1.5 to 2.2 s, before 1.5 to 2.3 s, nine times each. The emulator
reports its power once per second, so a smaller difference would not show.

**On the TV** with release `158d69edbd7f` and later, by names, sizes and times only: 9 s after the
first YouTube video had ended there was a copy of 2.6 KB. The next one came more than five minutes
later, and one more when an update restarted the TV. The new receiver began with the same three
files, each as long as in that copy.

**Not seen.** An app with a real sign-in, a page on the TV that reads its value again, and what the
flash chip itself does when the power goes. An app that keeps its sign-in in a database or a cookie
still forgets it.

**Undo.** Turn **Remember App Data** off, so that the copy is deleted, then install the
preceding release. That one would leave the copy where it is and never read it.

## After a film that fails

**December 27, 2026 · M60 guest and TV. No change of Lumo.** After a film with a player error, the
next one or two casts of our test runs were lost as well. The question was whether Lumo or the
page of the player loses them.

* **It was our test sender.** The receiver reports each player error twice. The sender took the
  second report for the next film and stopped that one. It now waits until the new film has a
  session of its own. An older release also refused every later film with the same video code. That
  has been repaired since `e57b8521ab18`.
* **What a phone sees.** Error 102, then a player without a film. The page stays open for five more
  minutes, and a new film plays in it. Nothing starts the failed film again by itself, only a queue
  goes on with its next film.

| After the error | Guest, film ended in its middle | TV, `742de03fd53b`, 8K film refused |
| --- | --- | --- |
| the next film at once | plays, 3 of 3 | plays after 2.4 s |
| the next film some seconds later | plays | plays after 3.0 s |
| the next film from 240 ms before to 400 ms after the end | plays, 17 of 17 | not tried |
| the same failure again and again, then a good film | ten times, then it plays | twice, then it plays after 2.7 s |
| a queue | its next film plays | its next film plays after 3.0 s |
| DASH, or a new page | plays | not tried |

On the TV a film took the same 3.0 s without an error before it. The 8K film is a sound file with
7680 × 4320 dots, which is more than the decoder takes. The player refuses it before the chip gets
anything of it.

One film has also broken off by itself on the TV, with release `36a81c7e7a79`: an upright H.264
film, which is too high for the decoder. The next film was visible 1.3 s after the error, and all
240 of its pictures were shown.

**Not seen.** What an app with its own page does after such an error. This was Google's usual page.

## Remaining limits

The offline page uses clear H.264 and decoded stereo. Seeking starts a
fresh timeline. Protected streams and variable playback speeds are out
of scope for this player. A PC sender and a clear local clip cannot establish YouTube
sign-in, phone playback or encrypted playback.

## Settings and the parent of the receiver

The Cast component of `a6404f418535` looked up the receiver's
settings and opened that name again. Development reads a single
opened file of at most 256 KiB. It rejects a link, a pipe, a short
or changing file and any incomplete identity. It replaces the last
valid identity only after a complete write to a private file and
an atomic rename. A failed save is eligible for retry after five
seconds, even if the receiver has made no further changes.

The isolated ARM check used the exact launcher from `e3db24a5ee8b`
in trial mode. The temporary card had a local stand-in, no account,
and no Google receiver. The terms flag stayed off. A directory
temporarily occupied the staging name. The saved file appeared
3.4 guest seconds after clearing that obstruction. It held precisely
the three synthetic identity fields, with mode 0600. A second
start found the first marker and replaced it. The original
launcher read the new marker after the external rollback to
`a6404f418535`. The TV kept the update at
16:09 UTC on December 28.

Once the receiver starts, its namespace parent has only to pass
on the stop signal and reap children. It can do both under the
receiver account. The kernel clears the parent-death signal during
an account change. The launcher restores that signal, then checks
a pipe in case the supervisor died in that interval. The supervisor
has no visible PID inside the namespace.
Only the supervisor has a writer. The receiver does not
inherit the read end.

In trial `da453b02d206`, the synthetic receiver observed UID and
GID 1000 in its namespace parent, no supplementary groups and
empty effective, permitted and inheritable capability sets. All
four descendants exited on a normal stop. They also exited after
the outside supervisor was killed in the isolated guest. The
external rollback to `e3db24a5ee8b` restored the root parent,
HDMI-5, the same SSH key and the paired virtual phone. Keep
forced exits in the lab.

## Keeping the launcher's files private

A login may leave a device or pipe open when starting Cast. The
launcher now marks every file above standard error close-on-exec
before starting any children. Each helper still receives its own
connections. The renderer still receives its lease.

On `00d2c3286dea` the ARM guest passed a spare open file
to the launcher. The launcher alone kept it. All four descendants
were free of it, and the receiver kept all seven intended
descriptors. The external rollback to `da453b02d206` gave the same
test file to all five processes. SSH, phone pairing and HDMI-5
worked on both versions. This simulates a login in the lab.
No such leak was observed from Base on the TV.

## On the TV on December 28

The TV kept each of the three updates above. With
`e3db24a5ee8b` the saved file had owner-only permissions,
the receiver started and no save failures appeared. The check
missed a comparison across this restart. It did compare the
announcement across the next two updates. The identity stayed
the same. Only public announcements were compared.

On `da453b02d206` the namespace parent ran as UID and GID
1000 with no extra groups or effective, permitted or inheritable
capabilities. Two of ten Cast processes still ran as root, down
from three. The outside supervisor and the graphics launcher
still need review.

A silent film finished through the real receiver after each of
the last two updates. The TV kept `00d2c3286dea` with an
external inverse to `da453b02d206`. Each update preserved
SSH access and the enabled Web Engine. HDMI-5 returned at
1080p120 SDR with low latency on. The memory guard still counted
one interrupt on each first empty Cast screen. These are device
readings. Nobody observed picture quality or listened to sound.

## Graphics supervision after startup

Cast prepares an isolated filesystem for its renderer. The static
[launcher](../../web/gpu/boot.c) needs its initial rights to do
the mounts. After entering the new root it drops its additional
groups and root UID before forking. Both processes keep the file
descriptor limit of 96, no core dumps and no new privileges.

Only the renderer keeps group 0 to open the GPU. The supervisor
keeps its two directory locks and waits for one child. Its
effective UID matches the child so it can cancel a stalled visit.
Its real and saved UIDs are reserved for the supervisor. The
renderer cannot signal it. Each checks its parent after rearming
the parent-death signal. The renderer closes both directory
descriptors before loading the driver.

The [isolated host check](../../web/gpu/test-supervisor.c) saw
zero effective, permitted and inheritable capabilities on both
sides. It checked the signal permission in the reverse direction,
a mismatched parent, a normal exit, cancellation while the child
was stopped and sudden loss of the launcher's parent. No children
or locked directories remained. This launcher is shared source
with Web Engine. An update of Cast alone leaves the installed
Web Engine unchanged.

The M60-D1 kept `e426b4ce4e45`. Only one of ten Cast processes
still ran as root, the outside supervisor. The group and capability
checks matched the guest. The first empty page raised the memory
guard from zero to one. A silent upright film reached 215 distinct
pictures of 240 and reported FINISHED. Handback to HDMI-5,
1080p120 SDR, preserved low latency and mute. The tested inverse
restores the programs of `f1c67cfe5df1`.

## Returning to the previous input

`18f13623a27a` includes a single return path for an unavailable
receiver and a failed film. Later tests found exceptions for a
manual input and wake. A start can clear a failure while a new app
loads. After an automatic return from a failed film, the same app
can request another one. Repeated failures increase the delay. A
cast that woke an otherwise unused TV hands the sleep request to
the power controller. The sleep, lock and repeated failure cases
were tested on the host.

The isolated guest had a placeholder for the unavailable receiver
and a virtual phone. It went from HDMI-5 to Cast and back with a
notice in 6.31 guest seconds. A test client consumed the end of the
script before the inverse ran. After closing that client's standard
input, the separate inverse restored all 11 checked programs and
libraries to `f7fe216d3e6b`. Login and pairing worked both ways.

On the M60-D1 the receiver stayed running. Leave automatic
selection on and remove both soundtracks. A 2160 × 3840 HEVC
movie reached Base, which refused the size before opening the
decoder. The sender got an error 0.90 s after LOAD. HDMI-5 was
selected about 9.9 s after observing the error and the local focus
read reported a notice. Wait for the PC signal before asking the
same page for a silent 720p30 AVC movie. Cast returned on its own
0.88 s after releasing that request. The sender reported PLAYING
after 0.58 s, another 1.51 s of buffering near the start and FINISHED
after 17.31 s. The TV counted all 450 pictures. No panel observation.
The original HDMI-5 at 1080p120 SDR, low latency and mute returned.

A 7680 × 4320 movie stops earlier. The receiver's media backend
rejects either side above 4096 before sending a shape. This time
Base had no failure to act on. No automatic return in the next
25 s. That first test sender also mistook an empty IDLE for a
failure. Wait for the error before timing a return.

### When the receiver turns down a picture

On `d2c51fd40942` the backend can tell the player and Base about
a local refusal. A failure must name the active stream. Forward it
once and ignore any late stop or failure for that stream. An AVC
picture that can still use software gets that chance first. The
isolated ARM check ran the packaged player and library with a
worker built from the matching Base sources. It reported the
refusal once, then a normal start and stop for another movie.
The external inverse returned all 11 checked files to
`18f13623a27a`. Pairing and a fresh login worked both ways.

On the TV, send the same silent 7680 × 4320 HEVC file as before.
The sender reported PLAYING for an instant, then ERROR 0.92 s
after LOAD. No frame from that film reached the decoder. HDMI-5
was selected 9.95 s after the first observation of the error. The
notice flag was set. After verifying the signal, send the same
720p30 AVC movie as before in the same session. Cast came back
automatically in 1.29 s. The sender reported PLAYING 0.54 s
after LOAD, buffered for another 1.50 s at the start, then
reported FINISHED after 17.25 s. The TV counted 450/450 shown.

The guard rose from zero to one on the empty page before the
sender connected. No further change. HDMI-5 at 1080p120 SDR,
low latency, picture processing, speakers off and soundbar mute
were verified on return. The screen and the message were not
observed. Network failures, locks and wake still need TV checks.

## Which Cast failures should change the input

Base `f83d9e7c7ee9` distinguishes a saved receiver number from a
running app. The number is available to paired phones before the
app starts. Only receiver activity can end the wait. Allow an idle
receiver twelve seconds to restart after a settings change. The
first reply previously took up to ten seconds. Repeated exits
before an app opens cannot extend the first deadline.

The worker can still be on HDMI while the TV accepts a second
movie. For the current stream a failure supersedes Start even
during this switch. The TV decides whether it is visiting Cast.
A failed movie leaves a manually selected Cast input in place.
After a cast wakes the TV, the app can try another title. The
ordinary sleep timer applies once the app closes. Failure of the
receiver itself still allows an exit. The host covered both orders
of the stream events, stale errors, retries, wake, locks and
manual choices. An unavailable receiver in the guest returned to
HDMI-5 with a notice in 6.45 s. The external inverse restored
`b07ca8829d2a` and all eleven checked files.

On the TV the app can refuse a load before any PLAYING report.
With a silent HEVC HLS playlist at 7680×4320 it returned LOAD_FAILED
after 1.33 s. At 2160×3840 the same error took 3.27 s with or
without a master playlist. No automatic return in the next 28 s
in any of these cases. These events did not establish a failed
stream reaching Base. The sender stopped before another request.

With an eight-second 3840×2160 first segment the same 2160×3840
segment followed a declared HLS discontinuity. The processor
reported the new size and the decoder stopped. Base counted
337 submitted, 246 decoded, 245 shown. A later attempt refused
the size before opening. The sender saw four requests for the
second segment and an error 24.60 s from LOAD. No automatic
return within another 29 s. The test restored HDMI-5 at 1080p120
SDR, processing, low latency and mute. No panel observation.

The TV checks did not establish the second-failure and manual
choice results seen on the host. A new app or stream start is
observable by Base. An incoming LOAD on the same page can still
be invisible until its stream starts.

The [incoming size check](movie-completion.md#checking-the-first-packet-at-a-different-size)
on `e1abc12bd984` kept the unsupported packets out of the decoder.
On each try the receiver started a single 640×360 picture, then
retried near the end of the supported segment. The second retry
was still buffering at 6.952 s a minute after LOAD, with Cast
selected and no notice in the focus report. A new title in the
same app played to completion. A media Start can come from the
page itself. It cannot identify a deliberate request from a phone.

## A failed Cast title and Back

In `d429e9fe61ab` a failed movie on an automatic visit offers
Back immediately. Back still works after the notice disappears.
The earlier ten-second timer could interrupt the next movie.
The app can start loading it before Base hears anything.
Waiting for the app to close avoids that race without sampling
its network traffic. A successful Start or a new app removes
the offer. If the sender closes the app, the ordinary return
to the previous input still runs. A phone starting a new title
on that page after Back cannot undo that choice.

An open menu gets Back first. The old input and Hub still have
their lock checks. When the viewer chose Cast manually, a failed
movie offers a retry and stays there. A cast that woke the TV can
retry before ordinary sleep. A failed receiver still has its own
deadline. This applies only to movie failures reported to Base.
An app that turns down a LOAD internally may never report one.

The installed-source test reproduced an unwanted return on a
request at 8.5 s taking 3 s to load. The replacement and the
ARM test on the isolated guest kept Cast through that interval.
The new guest package returned to `995ac55aab36` through the
external updater.

On the TV from HDMI-5, an 8K HEVC refusal took 0.77 s.
The sender requested a supported movie 8.64 s after the error.
At 11.21 s Cast was still selected. The file request had arrived
and the server had sent no data. At 12.44 s the server released
the response. The 720p movie finished, 450/450 by count. The
notice flag was clear. After another refusal in 0.39 s the flag
was set. Back selected HDMI-5 within 1.63 s before sender Stop.

In a separate visit we closed the app after a refusal in 0.82 s.
HDMI-5 was selected within 5.57 s of Stop without a key press.
Both visits used generated silent movies. HDMI-5 at 1080p120
SDR, low latency, processing and the original sound settings
were verified afterwards. Selection times include the wait for
a status reply. The focus flag cannot identify the words on
the panel.

## A film that never begins

A film could stay black for as long as nobody touched the TV. The
app was waiting for its server, and nothing had failed. Now the TV
says after 30 s that the video is not loading. If it had changed to
Chromecast by itself, the sentence offers Back, and Back works as it
does after a failed title. If somebody chose Chromecast, or the cast
turned the TV on, it says to try again or choose another input. The
film is left alone. Its first picture removes the sentence and the
offer, and each new try has 30 s of its own.

The slowest film that did begin on the TV took
[24.43 s](cast-streaming.md) from the phone's request. The 30 s start
a little later, when the receiver opens its player.

Base counts only a film whose pictures the receiver has announced.
Music has no such message, and photos have no film at all, so neither
gets the sentence. These two cases stay silent as well:

- The app turns a video down before it opens its player.
- A film stops after its first picture.

One guest start on December 30, 2026 used Base with this change on
`def49b8095b7`, and a made-up receiver that sent no picture or sound.

| Made-up cast | Result |
| --- | --- |
| Music, 40 s | No sentence |
| Film from HDMI-5 | Sentence at 30.8 s, gone within 15 s, Chromecast stayed |
| Back after that | HDMI-5 with its 1080p120 picture in 3.6 s |
| Film with Chromecast chosen by hand | Other sentence at 30.4 s, Back changed nothing |

The times include up to a second for each look into the guest. The
film that begins late was checked on the host only. No real cast has
shown the sentence, and it is not on the TV yet.

## Audio after closely spaced jumps

A file can start the sound at a key picture several seconds before
the requested time. The receiver waits for each of those packets even
when the player discards all its samples. The earlier 100 ms test for
late audio could leave the first new packet waiting forever. The
handoff narrowed it to 10 ms and kept the previous protection for a
packet still being decoded when the receiver stops.

Two additional cases failed with the narrower test. Jumping to 3 s
before the first samples had arrived could mistake a new packet at
zero for an old one. Jumping twice with no samples in between could
also lose the time of a packet from before both jumps. Keep a pending
timestamp only from a real delivery. An empty decoder result consumes
that outstanding delivery too. A stopped stream receives no completion.

In the isolated protocol test, the first jump accepts preroll at zero.
The next two jumps to 6 s and 1 s discard the late sound at 3.020 s
and deliver the first sound at 1 s. Empty packets before and after a
restart both leave the new samples free to follow. The tests use
synthetic samples. If new preroll exactly coincides with the expected
old packet, timestamps alone cannot identify the stream. Keep that
case open for a short forward seek on a real receiver. Check audible
continuity and completion separately.

## Finishing after a receiver error

An error checking a child or copying a changed name server list
used to skip the last save of the receiver's local page storage.
Retain the error, ask the receiver to stop, wait for its last writer
and finish the same opt-in save as for a normal exit. A failed wait
does not save a possibly inconsistent copy. The launcher still reports
the original failure after reaping its helpers.

In an isolated test with a supervisor error, a synthetic last edit
survived with storage enabled. It disappeared with storage disabled.
Neither case included cookies. A transient failure to read an existing
copy disables writes for the visit, so it cannot replace that copy.

## ARM check of Cast audio after seeking

Trial `ac6a257751e1` replaces only the Cast library and launcher from
the [picture trial](menu-rows.md#picture-tips-for-the-current-input)
and updates the release number. In one isolated guest, a synthetic
sender used the actual library and player over private sockets.
It asked for 0, 3, 6, 1, 5, 7 and 9 seconds, stopping between them.
No samples came before the first jump or at 6 s. Each of the other
five positions supplied a different 20 ms block of stereo PCM at
48 kHz. The read end checked the stream number, time, length and
every byte. All seven starts and stops and the five expected blocks
arrived in order. Neither preroll nor an old packet reached output.
Empty decoder results arrived both during a stop and after a start.

All 12 program and library digests matched. The reference image
stayed unchanged. The receiver sources and both Cast binaries are
paired with the checked Base in the Web builder. A mixed library
and launcher or an earlier Base is rejected. No sound device,
panel or real sender was part of this trial. Check short forward and
successive jumps, then audible completion, on the TV.

## A delayed Start after the receiver exits

Base previously treated the media worker's Start as another sign
that the receiver was running. On a manually selected Chromecast
input this could cancel the return after an exit. A movie start
now clears only the movie error. Only the receiver's own activity
can signal a restart.

In the [host check](../../base/src/tv/casting/tests.rs) a delayed
Start arrived four seconds after the receiver ended. Base selected
HDMI at the original five-second deadline. When a receiver opened
its own idle app in time, the input stayed on Chromecast. A slow
movie retry in a running app still stayed there. Revert the change
to the movie-start handler to restore the earlier behavior.

## First licensed test film

On December 29 the reference M60-D1 started the optional receiver
with its own licensed components. The owner approved a device
certificate request for Google's public test. No proprietary
component is distributed with Lumo. Offline tests used a stand-in
and an empty program for the refusal case. Never send the signed
component or the owner's receiver image for this test to a guest.

The TV kept `c692b4831a3e` after one normal update from
`08c2aaaacdfc`. On first entry the empty Cast page produced one
guard interrupt before any sender connected. The sender stayed
off until the count was stable and the original input restored.
There was no corresponding driver error.

On the next visit the receiver loaded the public H.264 version
of *Tears of Steel* by the Blender Foundation. Only the video
representations remained in the playlist. The first PLAYING report
arrived at 3.40 s. Buffering resumed at 3.98 s and playback at 4.41 s.
The picture processor reported 1280 × 570 then 1920 × 856. The last
reported position was 39.350 s in a timed 40 s trial. The clock
advanced at 0.990 of wall time. At stop the TV had counted 969
pictures shown and zero omitted. Some later pictures were still
queued. There was no stop on the licensed side or new guard interrupt.

This verifies the playback clock and picture delivery on the set.
The sender stopped the trial before the end of the movie. Nobody
confirmed the appearance of the panel. Never record protected video
or audio, including the public test. No sound, paid service, account
or change to output protection was part of the trial. HDMI-5 returned
at 1080p120 SDR. The [fixed fallback](../handoff.md) remains available.
Keep the previous receiver image separately on the owner's system.

## When the helper exits

If the licensed helper exited before reading a request, Base could
wait forever for a batch that would never start. That could leave
even Player and Web without the hardware decoder. In `e002484`
Base cancels stale orders and waits for either completion of the
submitted batch or a full socket hangup. The helper makes the call
synchronously and holds the socket through the call.

The host tests use [real socket pairs](../../base/src/media/sealed.rs)
and a simulated queue. A final close released the decoder whether or
not the helper had read the request. An empty message, an unreadable
answer, a write half-close or another open copy of the descriptor
kept it busy. A later hangup or completion allowed reuse. No timer
can give the queue back. A forced exit has only lab evidence.

The ARM build passed five socket tests in the isolated guest.
On December 29 the TV kept `0b708a46137f` after a normal update
from `c692b4831a3e`. Only Base and the Cast launcher changed. The
receiver announced the same identity, its helper was running and
HDMI-5 returned at 1080p120 SDR. We did not interrupt the licensed
helper on the TV.

## Keeping protected sound out of the plain decoder

The optional Cast library now supplies the receiver's
[AudioDecryptor](../../cast/src/media/decryptor.rs) interface.
The receiver brings the packet back to the audio decoder without
its protection metadata. Lumo checks the same address, size and
presentation time in both calls on the media thread. It keeps the
description needed by the TV's licensed decoder. No application
opens a key or asks for clear audio in its own memory.

A failed attempt used to consume the saved description. A second
attempt with the same bytes then succeeded as plain samples in a
host test. The receiver now gets an error on both attempts. Once
a protected frame arrives, subsequent frames in that stream need
an explicit match even for a transition to clear audio. Missing,
duplicate and unsupported frames fail before reaching the queue.
An empty decoder callback never asks for a sample pointer. If the
pictures use software, a licence expiry for the sound can still
reach the receiver.

[Base](../../base/src/media/movie/protected_sound.rs) writes the
compressed frame behind the point visible to the sound processor.
Its order shares the picture queue of orders. A frame and the
clear frames behind it wait for completion. Publication checks the
start of each packet so an out-of-order completion cannot expose a
gap. A finished order retains its place until Base takes the piece.
A cancellation can still refer to that place after the chip moves on.

Changing input can close the sound decoder with pictures still
active. It cancels only sound. The next sound waits if the helper
may still be writing. Opening pictures keeps waiting sound of that
film. At Stop, Base also retires orders for audio-only titles and
software video. Previously a late expiry in this case could reach
the next title.

The host tests use synthetic packets. In a simulated 79.2 seconds
of audio, 2,250 protected frames each waited their turn and 225
clear frames went through with the last completed frame of each
group. Both queues wrapped. A malformed answer held both queues
until a full hangup. A separate test checks the first AAC packet
with its silent lead and the final padding.

Package `c4b5ddbd0bcd` from `910cbea` changed Base, Cast and
the receiver library together. Two builds matched. In one closed
ARM guest, 11 Base queue checks, 11 receiver callback checks and a
launcher test for key expiry during software playback passed.
The guest exercised both wraps and cancellation with simulated
packets. It used no proprietary receiver image, signed protection
program, licence or audio output. All 12 installed files matched
and the reference card was unchanged.

These checks cannot establish real decoding, lip sync or how the
AAC decoder handles a sudden transition to short frames. Keep this
feature unverified until measured on the licensed path. Never
capture its picture or sound. The change requires Base, the
receiver library and launcher together. Keep the existing fallback.

## First licensed test with an AAC track

On December 29 the TV accepted `c4b5ddbd0bcd`. The lab sender
then exercised that Base on a closed guest with synthetic sound
and pictures. It used generated test tones and no licensed material.
With 800 ms of AAC and 1,000 ms of video ahead, the first 613,515
stereo frames on the virtual optical output matched the control
exactly through all twelve tones. The lab's shorter default of
350 ms cut some tones short. At 800 ms, after a simulated key delay,
the first returning optical tone lost about 32 ms. Raising the lead
to 2,500 ms still lost about 14 ms. The simulated speakers retained
the full tone in both runs. Keep the usual lead.

AAC, AC-3 and E-AC-3 all reported expiry and continued to 12 s.
No burst of scrambled sound was detected. Initial Dolby tones were
short even on the clear controls. Switching to HDMI and back with
both tracks locked completed the 20 s film. Ending the simulated
helper failed the film. A clear one immediately played to the
requested five seconds. The lab sender now reports idle at startup
and starts a separate delay for each injected fault.

On the TV, one approved visit to Google's licensed public test film
used AVC and protected AAC. Before loading, the receiver reported
volume zero, TV speakers were off and the soundbar was muted.
Only counters were read. The playhead reached 25.133 s. Its slope
was 1.001 over 23.8 s with zero reported clock waits. Queued stereo
frames rose from 77,824 at 1,052 ms to 167,936 at 3,001 ms.
The last display report counted 615 shown and five omitted.
The earlier video-only test counted 969 shown and none omitted.
Whether the new omissions coincided with a resolution change or a
decoder delay remains unknown. The two runs had different lengths.

This verifies progress of the licensed sound queue. Picture appearance,
listening quality, lip sync and subscriber playback still need their
own evidence. No recording. Both visits stopped on a timer.
HDMI-5, the previous receiver level and the muted outputs were
verified after the test. No change to the output protection policy.

## Matching Web to Cast with licensed audio

The Web builder knew the earlier launcher and library used for
[Cast seeks](#arm-check-of-cast-audio-after-seeking). It refused
`92df3b35e5df` even for a controller-only update. The receiver
had changed when Cast gained [licensed audio](#first-licensed-test-with-an-aac-track).

Use the exact launcher, library and license notice from that
receiver. Pair them with each qualified Base binary separately.
A controller-only build checks that pairing in the starting
archive and reads the installed Web Engine receipt. Rebuilding
Base also checks the matching receiver and media worker sources.

On December 29 both checks accepted the saved archives for
`bf8762814b4a`, `92df3b35e5df` and `41dabb806673` with their
matching sources. Each receipt matched. Controller preparation
found the existing Web Engine for the last build. Mixed receivers,
a missing notice and other Base versions failed. In particular,
the private timing build `b23a9ba462ec` has the same media source
but a different binary and is outside this set. Changing the Cast
code, AVC limits or Base media code separately failed the source
check. No engine installed. Removing these entries restores the
earlier refusal.

The [combined Player update](player-install.md#installed-with-the-previous-menu-writer)
`8f89b7892d3d` retained the same receiver. The shared AVC table
reader changed. Bind the new Base digest to its own media source
fingerprint. The saved package passed both checks and matched the
existing engine. Using the new source with the previous Base
failed. No engine update was needed.
