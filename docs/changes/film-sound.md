# Movie and music timing

The guest and the [physical TV](#real-tv-with-an-optical-soundbar)
have different measurements here. Speaker, ARC and analog listening
tests remain open. The guest times use its own clock.

## Disconnected ARM guest

The guest ran at half speed with the ARM receiver worker
from `912e792d46c0`. The launcher used a local test page. There were no
accounts, network services, microphones or speakers in this test.

The test page plays H.264 movies with stereo AAC, then an AAC song, all
made from known, nonrepeating signals at 48 kHz. Compare the samples in
both virtual outputs with the decoded file by cross-correlation. Count
losses at the edges separately from gaps inside a track. Keep the
reference card read-only and discard each guest after checking the card.
A movie clock, a decoded picture, samples in a virtual sink and the sound
a viewer hears answer different questions.

## Display delay at startup

The first 24 fps film after a restart previously lost about 200 ms of
sound in the guest. Its internal video connection runs at 48 Hz. Until
the converter replied, the TV used an 85 ms estimate for 60 Hz. For
48 and 50 Hz, start with the converter's 5.1 pictures plus 10 ms at
50 Hz. Keep the measured answer for the next film at that rate. The
shorter low-latency setting still takes precedence.

In the first trial, five seconds of 24 fps showed 120/120 and five
seconds of 25 fps showed 125/125 by count. Neither required a new pause
for a timing adjustment. The first matching samples on the speaker path
were about 37 ms into the source and the last about 4,956 ms. The
socket started 49–63 ms into it and ended around 4,964 ms. Both tests
still lost sound at the edges.

## An audio track after a movie

During music, the display is free to change back to the receiver's
page. On the first trial, the reported delay changed from 246 to 85 and
then 106 ms. The speaker path skipped 206 and 45 ms of the source.
The socket skipped 173 and 102 ms.

The second trial keeps measuring the background page for the next film.
An audio-only stream now uses the ordinary minimum hold and the user's
sync setting. Both hardware video and video rendered by the Cast player
still follow the measured picture delay. In a film → music → film trial
the song played continuously on both paths. The speaker path matched
37–2,972 ms of the source. The socket matched 62–2,979 ms. Both films
completed with 120/120 and 100/100 pictures respectively.

### Switching between a film and a song in Player

On `6aa07bd81664` in the ARM guest, Jellyfin 12.4 played a 24 fps
movie with a 1,600 Hz tone, an album, then the movie again. The
first song swept from 320 to 1,120 Hz over eight seconds. Its
successor after an unreadable file used a separate 2,150 Hz tone.
An earlier comparison accidentally included that next song at
660 Hz, so its counts cannot establish continuity.

The virtual speaker and digital outputs each had 365 consecutive
20 ms blocks in the interior of the sweep. None was silent or
missing. The largest difference from the expected pitch progression,
expressed as time, was 1.5 ms and 1.3 ms respectively. These are
measurements of a single track. They say nothing about absolute
delay, lip sync, the first and last samples, or the gap between
tracks. Both outputs carried the film on both sides of the album.
The virtual phone paused the next playable song and returned to the
album. The test viewer signed out and HDMI-5 returned. No listening
test took place.

## After a change of HDMI sound

The protection against sending compressed HDMI data straight to the
speakers can trip just before the player takes over. The next HDMI
check normally clears the alarm. While Cast is selected that check
does not run. A test inside the guest injected the pending alarm at
the handover. Both paths played the subsequent two-second track after
the player acknowledged the alarm with HDMI closed. The host test
requires continued protection on a format change and on returning
to HDMI.

### Repeated HDMI format changes

In a host test, five consecutive refusals on a stereo path turned
the compressed data check off for the rest of the process. Even
after selecting Player and then going back to HDMI, the check
accepted a DTS indication with no decoder. This is a state machine
result. No such signal was sent to physical outputs.

The new code checks every attempt. It refused 512 consecutive
indications each for Dolby, DTS and a stuck all-ones status. An
ordinary stereo signal was allowed after acknowledgement. A switch
to the internal player cleared the previous input's alarm only
after its outputs closed. Back on HDMI, DTS was refused again.
An input that disagrees indefinitely about the format can stay
silent. Keep the stereo output closed until a plain signal arrives
or the TV has selected the appropriate decoder.

## Start and stop while muted

Prepare only the outputs that the playback settings allow. The
amplifier needs 165 ms between changes of its switch. A cancel or
a second opening must respect that interval. An emergency shutdown
still takes effect immediately. Keep the digital output closed when
a compressed signal could pass its mute. Reuse muted outputs for
up to two seconds after playback.

On the two 24 fps starts the guest clock went on 4.21 and 2.91 ms
after the display signaled visibility. On two other starts, cancel
once after the switches open and once after the chain starts. Neither
virtual output produced a nonzero sample. The next song played.
This test cannot measure a pop in the physical amplifier.

## AAC at the end

The decoder reads ahead. When an AAC-LC track explicitly ends, supply
four silent blocks with the same sampling rate and channel layout.
The extra presentation times do not extend the movie. A gap or
change of format cannot trigger them. If the queue lacks room, the
clock can still run and the next turn can try again. A reopened
decoder can receive its own tail after the retained real packets.

This applies to single-block ADTS without a checksum, channel
configurations 1 to 6, within the timestamp range. Leave other
layouts and sound formats alone. A separate decoder read 90 generated
blocks covering 24, 44.1 and 48 kHz as digital silence.

| 48 kHz input | Previous last match, speaker / digital (ms) | Revised last match, speaker / digital (ms) |
| --- | ---: | ---: |
| Film, 5,000 ms | 4,956 / 4,963 | 5,016 / 5,000 |
| Song, 3,000 ms | 2,972 / 2,979 | 3,009 / 3,000 |

Positions are inferred by matching the waveform. Compression and
padding make an endpoint uncertain within a 1,024-sample block. In
a separate guest run the first attempt at each end was refused. A
second attempt succeeded 11–12 ms later for all three tracks. The
pause, late seek and short track each ended once. A pause can still
lose audio in the middle. Two earlier guest observations found 143
and 160 ms missing from the digital output, 2 and 3 ms on the speaker
path. These figures are separate from the real soundbar measurements.

## Real TV with an optical soundbar

Use quiet synthesized speech at 48 kHz in a 24 fps film with numbered
cards. Match the spoken numbers to the known source. Keep the owner's
volume and output choices. No camera during audio capture. Capture
only announced tests, compare locally, delete the recording and check
that the phone helper and temporary directory are gone.

On `912e792d46c0` one count sounded correct to the owner. On the
next he did not hear the first number. On `b131417b79dc`, with only
the AAC ending change, compare the immediate start with the same
speech after one second of silence. The encoded speech matches at
over 0.98 correlation. The first word at the time inferred from its
neighbors scored 0.018 for the immediate start and 0.220 after silence.
The final word scored 0.211 and 0.327. Background sound, distance and
order of the two titles can affect this measurement. It cannot
establish a 20 ms difference at the end or an exact level.

The first clip handed over 227 of 228 pictures, the second 252 of 252.
One omission had also occurred with the earlier release during a pause.
Both titles ended normally. The bar stayed on Optical, volume 9 of 35
and mute off. Speakers stayed off. HDMI-5, 1080p120 SDR and low latency
on returned. The inverse on the PC restores `912e792d46c0` byte for
byte. The independent update and return passed in the guest.

On `d785ae3bc2e2` the clock started an estimated 1.68 and 1.32 ms
after the first visible picture report. These estimates subtract
media time from two log timestamps. Both films finished, 228/228
and 252/252 shown by count. The closing word matched both times.
The first word still scored only 0.031 on the immediate start and
0.213 after the silent lead. By comparison the second word scored
0.218 and 0.225. Starting the output while muted shortened the delay,
but the immediate first word remains unconfirmed. A partial match
for “four” stopped during the pause. A whole word across a pause
needs a separate test.

On the same release with short counts, the immediate start came
second. Match the first 720 ms against the corresponding input using
the time of the stronger of the other two words, allowing ±2.1 ms.

| Order | Silence before one (ms) | Match for one | Two | Three |
| --- | ---: | ---: | ---: | ---: |
| 1 | 750 | 0.226 | 0.217 | 0.324 |
| 2 | 0 | 0.096 | 0.263 | 0.339 |
| 3 | 208 | 0.247 | 0.256 | 0.332 |
| 4 | 417 | 0.245 | 0.250 | 0.318 |

The first 200 ms had little match in the immediate count. The later
half was stronger. The second title benefited from the earlier one
but still lost speech. The 208 ms result is for a warm start only.
All four ended normally. These are measurements of the whole path
to the phone. They cannot identify the component responsible.

### First word after a change of input

On the optical path a cold start with 750 ms of encoded silence kept
the first word. A warm one needed less time. Use complete AAC-LC
blocks for at least 750 ms, starting the held media clock at the
first one. Keep the original timestamps for the real sound and
pictures. Supply the prefix and the first packet in a single queue
write. Only a fresh track at the beginning of the timeline, starting
within 24 ms of zero, is eligible. This covers a first block at
44.1 or 48 kHz. A track change, a decoder reopened for the same sound
and a pause must not add it. This version omitted a lead on seeks.

In the disconnected guest `e80ea572e979` used 768 ms for each
48 kHz movie and 767 ms for a 44.1 kHz song. All three ended.
No repeated prefix after pause or seek. The table gives the first and last matched samples in 10 ms steps.

| Input | Speaker path | Digital path |
| --- | --- | --- |
| 4 s movie, 96/96 by count | 0–3,990 ms, no internal gap | Same |
| Song after film | 190–2,990 ms, gap about 50 ms | 0–2,990 ms, gaps about 170 and 100 ms |
| Pause then seek from 2.1 to 3.3 s | 0–4,990 ms, seek gap | 0–4,990 ms, seek gap and about 170 ms lost at pause |

The startup package keeps the previous handling of picture delay
during songs. That fault had already appeared before the new prefix.
The separate music correction above was absent here. The pause gap
also remains. These trials isolate startup and do not clear either
problem. Starting with a silent lead can hold the opening picture
longer. Measure it separately from frame rate once playback begins.

The TV kept `e80ea572e979` with `d785ae3bc2e2` as the inverse.
On HDMI-5 → Cast, both 3 s speech files started on the first sample.
No silence was added to either file. The microphone measures speech.
The TV reports the clock and picture counts.

| Measurement | First count | Next count |
| --- | ---: | ---: |
| Best microphone match for one, full second | 0.212 | 0.193 |
| Time for one relative to two and three | −59.5 ms | +0.5 ms |
| Clock start after visible report | 769.18 ms | 770.25 ms |
| Pictures shown by count | 72/72 | 72/72 |

The opening has a strong match even on a cold start. Looking only at
the time predicted by its neighbors gives a misleadingly weak 0.095
for the first one. The bar received the opening, but its time changed
during the film. The later words now agree to 0.1 ms within each run.
Both clips ended. The silent lead costs about 768 ms of startup and
there is no camera measurement here. Check the first film at each
display rate before trying to shorten that lead.

## The first word after seeking

On December 28 the installed `82755e92e9b3` jumped from about 2.9 s
to 6.0 s during a quiet AAC count to ten on optical. The next words,
eight through ten, matched their expected spacing. The time between
equal positions relative to 3.0 and 6.0 s was about 603 ms by both
the Cast clock and the microphone. Variation of about 38 ms in
clock readings limits the comparison. The immediate word “seven”
did not give a clear match.

A second run went backwards from nine to seven. On this pass there
was more noise. The first 200 ms of the repeated word measured
4–14 dB lower in short intervals. The first search window also
used a false match for “six”. This does not establish how much of
“seven” was missing.

On `01ecbbb7c7fa` an AAC seek now puts at least 250 ms of silent
blocks before the first real packet if that packet starts within
24 ms of the target. Some of that time can precede the requested
position by less than the full block count because a packet can
start slightly later. The playback position remains at the target.
Only a fresh timeline gets the lead.

In the isolated guest a forward seek to 3.3 s matched the first
10 ms sample there on both speaker and digital outputs. A backward
seek also finished. In the TV trial from 8.907 to 6 seconds the
reported lead was 240 ms. The owner heard all of the second “seven”
and the Cast receiver finished the count. The phone mic overloaded
on this run, so there is no acoustic timing result. All recordings
were deleted. No other outputs were tested on the TV.

The installed inverse was exercised in a guest. Use the external
updater with the rollback of `01ecbbb7c7fa` to restore
`82755e92e9b3`. Both TV trials returned to HDMI-5 with the prior
picture and sound settings. The change to preserve startup time
through a pause remains in development.

## Digital output policy

Dolby Digital Plus conversion to Dolby Digital is disabled. A Cast
track in Plus plays as stereo. Passing an already supported track
through from HDMI to a compatible receiver is a separate capability.
For optical and ARC, test actual listening, transitions and silence
before enabling a new path. Compressed output can pass a digital mute.

## Cold 24 and 25 fps with the converter estimate

Release `a6404f418535` at 08:26 UTC changed the initial 48 and
50 Hz estimates and recorded adjustments while playing. The tested
inverse is `01ecbbb7c7fa`. The same three words began at 0, 1.1 and
2.1 seconds in each 960×540 test, stereo AAC with a peak of
−15.34 dBFS. The optical path and level were unchanged. No camera.

| Film | Display report after decoder | Estimated to settled time | First word relative to later words | Reported pictures | End |
| --- | ---: | --- | ---: | ---: | --- |
| Cold 24 fps | 349.4 ms | 246 → 213 ms with an active pause | −41.33 ms | 72/72 | FINISHED |
| Then 25 fps | 204.8 ms | 207 ms settled, no active pause | 0.00 ms | 75/75 | FINISHED |

The mic found all three words on both runs. Two and three agreed
within 0.1 ms in each recording. This is relative timing of the sound.
The mic cannot measure picture sync. The guest held the 24 fps path
at 246 ms. The TV can still adjust while the first word is playing.
The delay reading combines two components. Check the processor again
when the cover lifts and keep the converter's normal settling period.

## Optical startup pause on the TV

**Known issue, deferred at the viewer's request.** Release
`995ac55aab36`, December 29 UTC. On the first cold 24 fps
start the TV adjusted its delay from 250 to 213 ms. The
playback clock waited 42.68 ms at 594 ms. The earlier 41.33 ms
measurement concerned the sound alone. No listening verdict
on that exact pause. No active adjustment appeared on the next
two starts. The viewer found both later pairs in sync and did
not see or hear a startup problem. No timing change installed.

Each pair played two eight-second 960×540 AVC films with stereo
AAC at 48 kHz over Cast. A colored field and a chime shared
each of eight timestamps per film. Both orders completed with
192/192 and 200/200 pictures at 24 and 25 fps. No live polling
or log collection. The first recording had no usable visual
match. At the viewer's new listening level all 16 chimes matched
in the first order. In a 30 Hz recording, median sound minus
picture was about −28 ms at 24 fps and +88 ms at 25 fps using
the green and blue channels. In reverse order 25 fps gave about
+46 ms. Reject the reverse 24 fps result because the sound
matcher chose the neighboring chime.

An offline 84 ms offset measured 84 ms at both rates. The camera,
microphone, soundbar and room have no independent calibration.
These readings leave a possible offset at 25 fps. They do not
justify setting a fixed correction. Keep first-start timing
and sustained sync separate. All recordings were deleted.
