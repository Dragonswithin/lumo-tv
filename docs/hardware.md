# The TV's hardware and what Lumo uses of it

This page lists the parts of the VIZIO M60-D1 that matter for Lumo TV: what each
part can do, whether Lumo uses it and what is still open. Use it to plan later
work, so that no useful part is forgotten. It names no internal calls or
addresses of the chips. Updated December 29, 2026. See the [release issue register](issues.md).

**Measured** means that it ran on a real M60-D1. **Not tried** means that the
chip's own software has it, but Lumo has never used it on a TV.

## The parts

| Part | What it can do | Lumo today | Open, or a limit |
| --- | --- | --- | --- |
| Processor, four Cortex-A9 cores at 800 MHz | Runs Linux and all programs | In use | [More speed](roadmap.md#running-the-processor-faster) is for later. It is about 73 °C warm with an HDMI picture and no movie (measured once) |
| Vector units in each core | Work on several numbers at once | Only in the Cast video code | Two build options turn them on for the menu and Hub. The gain is not measured |
| Memory | 2.5 GB, of which programs get about 1.2 GB | In use | The locked start fixes the shares |
| Graphics chip, Mali-400 with four pixel cores | Draws and blends pages | Cast pages and Web content. The regular Settings menu uses the CPU | One pass over a full 1080p page takes about 7 ms (measured), and one refresh at 60 Hz has 16.7 ms |
| Four picture layers above the video, 1920×1080 | Show the menu, Hub and pages | Two in use | The [Settings slide](changes/menu-rows.md#keeping-the-first-chooser-separate-from-settings) moves a layer by changing its first row. No layer has more than 8 bits per color, so tiles and text cannot be HDR |
| Motion processor and 120 Hz panel | Smooth motion, low latency, zones of lamps | In use | |
| Picture processor | Color, contrast, noise, sharpness, picture sizes | In use | Tables for exact colors after a measurement (not tried) |
| HDR | HDR10 and HLG | The owner filmed both at 4K60 over Cast | Verify each HDMI route independently, including HDMI-5 signaling and panel output |
| Dolby Vision | Internal playback and HDMI are separate paths | [Internal 4K24 and 30 filmed](changes/movie-completion.md#both-halves-at-24-and-30-fps), 30 fps ceiling in Base and Cast | First-use memory guard burst. Initial brightness and post-seek flash. End at 30 and colors unconfirmed. Split or frozen picture above 30 internally. Preserve HDMI. |
| Sound processor | Equalizer, leveling, limiter, mixing and decoding | [Optical stereo from AAC over Cast](changes/film-sound.md#real-tv-with-an-optical-soundbar) heard on the M60-D1. The [second count after a backward seek](changes/film-sound.md#the-first-word-after-seeking) included the full word. Check the [cold 24 fps timing step](changes/film-sound.md#cold-24-and-25-fps-with-the-converter-estimate). | Validate speakers, analog, ARC, channels, format changes and lip sync. Plus to Dolby Digital conversion remains off. |
| HDMI 1 to 4 | Up to 4K at 60 | [HDMI-1 reported 2160p60 SDR](#inputs-standby-and-network-on-the-reference-tv) | HDMI-2 through 4 had no source signal. Test a live source on each. |
| HDMI-5 | 1080p at 120, 4K at 60 | 1080p120 SDR with low latency after Quick Start | Check HDR signaling and the panel together |
| Network cable | 100 Mbit/s | In use | A movie above about 90 Mbit/s does not fit through it |
| Wi-Fi | Wireless networking | [Associated on the TV](#inputs-standby-and-network-on-the-reference-tv) with Ethernet still preferred | Wi-Fi alone, reconnects and protected management frames on hardware remain open |
| Bluetooth | Same radio as Wi-Fi | [Virtual phone setup](bluetooth.md#first-use-and-replacement-on-bare-base) only | No physical pairing tests |
| USB | Drives | Updates | Movies and photos from a drive |
| Analog video input | Old players and consoles | No | Not studied |
| Light sensor, buttons, infrared, HDMI control | | In use | |

## Inputs, standby and network on the reference TV

On December 29, with `6c2cc6636c3c`, all five input requests
showed the requested selection on the first read, 430–433 ms
after the command. At 6.8 s HDMI-1 reported 2160p60 SDR and
HDMI-5 reported 1080p120 SDR. The three hidden inputs had no
signal and stayed hidden. These are signal reports. HDR, color
and connector behavior with other sources remain open.

From HDMI-5 in Quick Start the TV reported standby in 472 ms and
wake in 485 ms. The signal returned within 1,829 ms with low
latency on. The TV returned to its starting standby state.
The soundbar was on optical. No CEC audio system was listed.
No listening test was made. The paired bar had no ARC input.

With Ethernet still preferred, a paired read to the TV's Wi-Fi
address returned HDMI-5 in 113 ms. The radio received nine packets
and sent none in that interval. Replies may have left by Ethernet.
Keep a separate path for remote control before testing Wi-Fi alone.

After the restart on `d64ff51d8f74`, the phone API reported automatic
time in the configured Pacific zone. The calendar and whole second
agreed with the host within one second including the request duration.
That checks the result at startup. The time source and drift over a
longer interval are unverified.

### First picture after starting on HDMI-5

On December 29 the M60-D1 with `b8738c5a531c` started on
HDMI-5 at 1080p120 SDR, low latency on. The memory guard count
was zero. Earlier first visits to Cast often raised this count
by one. This time we selected HDMI-1 first.

| Input in order | Signal or event | Guard count after settling |
| --- | --- | ---: |
| HDMI-5 | After restart | 0 |
| HDMI-1 | 2160p60 SDR | 1 |
| HDMI-5 | 1080p120 SDR | 1 |
| Cast | First 640 × 360 black picture | 1 |
| HDMI-5 | 1080p120 SDR | 1 |

No movie was sent. The first change occurred before any Cast
visit or internal film. On the Cast visit the log confirmed the
[black picture](../base/src/media/blank.rs) at 1.428 s and the
end of cover at 2.172 s from the pre-request time. The log had
no corresponding driver error. The count gives no address or
client. No panel observation or listening check.

[HDMI-5 goes directly to the converter](../base/src/input.rs).
Both HDMI-1 and Cast here took their pictures from the main
processor using the [4K link](../base/src/link.rs).

On `d64ff51d8f74` the first change from HDMI-5 was to HDMI-2, an
empty socket on the main chip. After seven seconds there was no
signal and the count was zero. HDMI-1 then reported 2160p60 SDR
and the count rose to one. Returning to HDMI-5 kept it there. The
three hidden ports stayed hidden. This narrows the search to what
changes with a signal. Selecting a socket on the main chip alone
was insufficient. Check where the guard count changes relative
to recognition of the signal and the end of cover. Keep this event
separate from the [Dolby Vision burst](changes/movie-completion.md#both-halves-at-24-and-30-fps).

On `0b869a9e010c`, HDMI-1 was the first selection after starting
on HDMI-5. Sample the interrupt counter and uptime only through
the first increase. Read the existing messages afterwards. No
internal video or settings change.

| Event | Seconds since input selection |
| --- | ---: |
| No picture reported | 0.975 |
| Counter rose from 0 to 1 | 3.08–3.14 |
| First HDMI-1 4K60 report | 3.588 |

The count changed about 0.45–0.51 s before the stable signal report.
For HDMI, [the picture worker](../base/src/picture.rs) reports the
signal after sending the uncover command. The initial recognition
and the panel's first visible picture have no separate timestamps
here. The log gave no driver error. HDMI-5 and low latency returned
without a second increase. Leave the guard
settings alone.

### First recognition on the main chip

Use [Arrival](../base/src/arrival.rs) to keep the first observation
that returned a picture and the beginning of the current continuous
format. Log the two ages after uncover, with no extra calls to the
processor. A brief loss can make the first age longer. The guest
on `bb682e393827` reported both as 356 ms for a virtual 4K60 signal.

On that build the reference TV started on HDMI-5 at 1080p120 SDR
with low latency on. Select HDMI-1 first. Stop reading the counter
at its first change and inspect the messages afterwards.

| Event | Seconds since input selection |
| --- | ---: |
| No picture reported | 0.987 |
| Count rose from 0 to 1 | 3.02–3.08 |
| First recognized picture and start of the continuous format | 3.210 |
| Uncover returned and 2160p60 SDR was reported | 3.635 |

The increase came about **130–190 ms before Base first recognized
the signal**. Both ages were 425 ms. The interval includes the
resolution of the sampled uptime. There is a short, unmeasured
delay from computing the ages to writing the message. The return
to HDMI-5 kept the count at one.

This event preceded the link request for the new format, picture
setup and uncover in [Picture::follow](../base/src/picture.rs).
On `2c7267c6f9cb` a second comparison timed the query itself.
The preceding request returned within 1 ms. The request which
recognized HDMI-1 took 156 ms. The count changed **during that
request**, about 12–72 ms after its start and 84–144 ms before it
returned. These estimates include the sample interval and clock
resolution. The delay to the log is still unknown.

The driver recorded no cause. There is no known visible effect.
Leave the cause open and retain the existing protection. Revisit
only if there is evidence of a picture problem. This single count
is separate from the much larger burst during internal Dolby Vision.

## The video decoder

The chip decodes movies by itself. That leaves the processor free, and it is the
only way to smooth video above 720p on this TV. The rate is what the decoder
reached without waiting for the clock.

| Movie | Rate | On the screen |
| --- | --- | --- |
| H.264, 1080p | About 85 pictures per second | Clean at 1080p60, filmed on December 27 |
| Licensed H.264 over Cast | [Video only](changes/cast.md#first-licensed-test-film) reached 39.350 s. [With protected AAC muted](changes/cast.md#first-licensed-test-with-an-aac-track) reached 25.133 s | 969 shown and zero omitted at the first stop. 615 shown and five omitted at the second. No panel witness or subscriber playback. |
| H.264, 720×1280 upright | Exceeds the hardware row limit | [Cast software fallback](changes/cast-portrait.md#the-same-pictures-at-a-height-the-decoder-accepts) drew 229 distinct frames of 240. Scaled to 606×1080, the hardware path counted 240/240. Verify aspect ratio and motion on the panel. |
| HEVC with 8 bits, 1080p | 424 | Clean at 1080p60, filmed on December 27 |
| HEVC with 10 bits, 1080p, with and without HDR10 | Kept up with 60 | Clean at 1080p60 with [two switches](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard), filmed on December 27. Scrambled without them |
| HEVC with 8 bits, 4K | 117 | Not shown yet |
| HEVC with 10 bits, 4K | 94.7 pictures/s in the decoder test. 9,000 of 9,000 at 60 in 150 seconds | HDR10 and HLG filmed at 60 over Cast. Opening stillness remains. |
| VP9 with 8 bits, 1080p | Kept up with 60 | Not shown yet |
| VP9 with 8 bits, 1440p | 63.9 pictures/s on the decoder alone | Green or gray output on the earlier route. At 60 on `912e792d46c0`, both halves moved to the final picture. [Panel comparison](changes/movie-completion.md#panel-check-on-912e792d46c0) over 24 seconds, 1,440/1,440 counted. |
| VP9 with 8 bits, 4K | 29.8–35.6 pictures/s depending on the film | At 30 the same [panel check](changes/movie-completion.md#panel-check-on-912e792d46c0) reached the final picture, 720/720 counted. Eleven early motion comparisons were inconclusive. |
| VP9 with 10 bits, including HDR | Unsupported by the installed decoding path | Request an alternative representation. |
| VP8 | On the TV a 720p30 film [reached FINISHED](changes/movie-completion.md) with 239 of 240 shown by count | Check the actual picture and last frame |
| MPEG-2, VC-1, MPEG-4 | | Unverified in Lumo |
| JPEG photos | | Not tried |

The chip's own software forgets one default of the VP9 standard. After a picture
that needs no other one, the filter at the edges of the blocks has to begin with
the corrections 1, 0, -1 and -1 for the four kinds of reference. It begins with
0 instead, unless the film names them. YouTube's films do not, so each picture is
a little further from the right one than the one before, by up to 0.8 steps of 255
on average after six seconds. Any player on this chip can repair that without
touching it: name all six values in such a picture, which makes it six bytes
longer. Lumo's player does.

H.264 in 4K is too much for the decoder at 30 pictures per second. 4K at 120
does not work either. The [review](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard)
has the measurements.

## What helps most, in this order

1. **The video decoder for every player**, first Cast, then the apps.
2. **The vector units** for the menu, Hub and the keyboard.
3. **Menu movement** during 4K60 playback. Check opening the page and moving
   the selection independently.
4. **Dolby Vision** on HDMI 1 to 4.
5. **Surround sound** from movies.

Further work includes full-resolution photos on the 4K video plane,
measured color calibration, movies from a USB drive and analog input.
A live preview in Hub would need to share the existing video path.

## What this TV cannot do

* **Picture in picture and two movies at once.** The locked start gives the
  second picture no memory.
* **Recording or encoding video, and 3D.** No memory is set aside for them.
* **Protected streams on our own.** They need the TV's licensed parts.
