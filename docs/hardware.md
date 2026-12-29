# The TV's hardware and what Lumo uses of it

This page lists the parts of the VIZIO M60-D1 that matter for Lumo TV: what each
part can do, whether Lumo uses it and what is still open. Use it to plan later
work, so that no useful part is forgotten. It names no internal calls or
addresses of the chips. Updated December 28, 2026. See the [release issue register](issues.md).

**Measured** means that it ran on a real M60-D1. **Not tried** means that the
chip's own software has it, but Lumo has never used it on a TV.

## The parts

| Part | What it can do | Lumo today | Open, or a limit |
| --- | --- | --- | --- |
| Processor, four Cortex-A9 cores at 800 MHz | Runs Linux and all programs | In use | [More speed](roadmap.md#running-the-processor-faster) is for later. It is about 73 °C warm with an HDMI picture and no movie (measured once) |
| Vector units in each core | Work on several numbers at once | Only in the Cast video code | Two build options turn them on for the menu and Hub. The gain is not measured |
| Memory | 2.5 GB, of which programs get about 1.2 GB | In use | The locked start fixes the shares |
| Graphics chip, Mali-400 with four pixel cores | Draws and blends pages | Cast pages, Web, some movements of the menu | One pass over a full 1080p page takes about 7 ms (measured), and one refresh at 60 Hz has 16.7 ms |
| Four picture layers above the video, 1920×1080 | Show the menu, Hub and pages | Two in use | A whole layer can slide without a new drawing (not tried). No layer has more than 8 bits per color, so tiles and text cannot be HDR |
| Motion processor and 120 Hz panel | Smooth motion, low latency, zones of lamps | In use | |
| Picture processor | Color, contrast, noise, sharpness, picture sizes | In use | Tables for exact colors after a measurement (not tried) |
| HDR | HDR10 and HLG | The owner filmed both at 4K60 over Cast | Verify each HDMI route independently, including HDMI-5 signaling and panel output |
| Dolby Vision | Internal playback and HDMI are separate paths | [Internal 4K24 and 30 filmed](changes/movie-completion.md#both-halves-at-24-and-30-fps), 30 fps ceiling in Base and Cast | First-use memory guard burst. Initial brightness and post-seek flash. End at 30 and colors unconfirmed. Split or frozen picture above 30 internally. Preserve HDMI. |
| Sound processor | Equalizer, leveling, limiter, mixing and decoding | [Optical stereo from AAC over Cast](changes/film-sound.md#real-tv-with-an-optical-soundbar) heard on the M60-D1. The [second count after a backward seek](changes/film-sound.md#the-first-word-after-seeking) included the full word. Check the [cold 24 fps timing step](changes/film-sound.md#cold-24-and-25-fps-with-the-converter-estimate). | Validate speakers, analog, ARC, channels, format changes and lip sync. Plus to Dolby Digital conversion remains off. |
| HDMI 1 to 4 | Up to 4K at 60 | In use | |
| HDMI-5 | 1080p at 120, 4K at 60 | In use | HDR is being looked at |
| Network cable | 100 Mbit/s | In use | A movie above about 90 Mbit/s does not fit through it |
| Wi-Fi | | In the emulator | Not tried on a TV with Lumo |
| Bluetooth | Same radio as Wi-Fi | No | [Planned](roadmap.md#bluetooth) |
| USB | Drives | Updates | Movies and photos from a drive |
| Analog video input | Old players and consoles | No | Not studied |
| Light sensor, buttons, infrared, HDMI control | | In use | |

## The video decoder

The chip decodes movies by itself. That leaves the processor free, and it is the
only way to smooth video above 720p on this TV. The rate is what the decoder
reached without waiting for the clock.

| Movie | Rate | On the screen |
| --- | --- | --- |
| H.264, 1080p | About 85 pictures per second | Clean at 1080p60, filmed on December 27 |
| H.264, 720×1280 upright | Exceeds the hardware row limit | [Cast software fallback](changes/cast-portrait.md) drew 201 distinct frames of 240 with controls. Web still needs conversion. |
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
3. **Sliding whole layers**, so that a page change needs one drawing and not one
   for each refresh.
4. **Dolby Vision** on HDMI 1 to 4.
5. **Surround sound** from movies.

After that: photos in real 4K on the video plane, the running input as a small
live picture in Hub, exact colors after a measurement, movies from a USB drive
and the analog input.

## What this TV cannot do

* **Picture in picture and two movies at once.** The locked start gives the
  second picture no memory.
* **Recording or encoding video, and 3D.** No memory is set aside for them.
* **Protected streams on our own.** They need the TV's licensed parts.
