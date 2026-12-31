# M60-D1 release issues

Updated December 29, 2026 for firmware 11.0.120.1-1. **Public release is
pending.** The [handoff](handoff.md) identifies the installed build and
owner restrictions. The [roadmap](roadmap.md) lists the work and the
[hardware inventory](hardware.md) distinguishes decoder throughput from
panel results. Earlier measurements apply to the versions they name.

## How to close an issue

Record the build, input, previous result, single change, measurement,
side effects and the [fixed fallback](handoff.md) in the [change log](changes/README.md).
Keep guest results, TV counters and observations of the panel or speakers
separate. For a picture, check both halves, the first four seconds,
sustained motion, changes in format, the final frame and the next title.
For sound, listen on each named output. A decoder count alone has missed
a completely wrong picture. Use two independent, unmodified phone senders
for Cast acceptance.

## Confirmed failures and repairs

| Area | Evidence and state of the repair | What still needs to pass |
| --- | --- | --- |
| VP9 above 1080p | With the noise store off alone the panel was green or gray. With the store on, 1440p60 skipped groups of 19–30. After the paired low latency and processing change, a [24 s camera comparison at each rate](changes/movie-completion.md#panel-check-on-912e792d46c0) matched both halves through the end. 1,440/1,440 at 1440p60, 720/720 at 2160p30. The original processing and low latency setting returned. [Preparing each packet once](changes/movie-completion.md#writing-a-large-vp9-picture-once) on `cfc8ad4f0a30` kept both counts with no monitor during play. The 2 MiB crossing passed in anonymous memory. | A picture over 2 MiB crossing the queue is unverified on hardware. The 24 s samples used a test sender. YouTube itself is unverified since the change. Keep the installed Cast offers for profile 0. Eleven early 4K motion comparisons remain inconclusive. Count single repeats and drops with a numbered source, check longer YouTube playback and Web separately. |
| Internal Dolby Vision | Earlier panel evidence showed one wrong half and one stale half above 30 fps. The first second was bright at 4K24, including after a seek. [On c58959836964](changes/movie-completion.md#silent-tv-check-on-c58959836964) Base refused a 60 fps HEVC header even with 30 fps timestamps. It stopped a later 30→60 increase at a measured 33. Cast counted 482/482 at 30 and the next 194/194 at 24 with no polling. In a [camera comparison](changes/movie-completion.md#both-halves-at-24-and-30-fps) at 24 then 30 both halves moved. The last seconds at 30 and colors are uncertain. The guard rose by 2,618. All twelve logged warnings named one picture group starting 8 ms after the 24 fps mode report. | [Incompatible HEVC changes](changes/movie-completion.md#hevc-color-processing-across-a-format-change) now stop before the first mismatched picture in a host and ARM check. Resolve the first-use guard burst before further internal Dolby Vision qualification. Check color, the end at 30, brightness after seeks and unsupported streams with missing timing. Qualify Web declarations, fallback and app selection. Preserve HDMI Dolby Vision. |
| Timing and frame order | The first picture stood still for 0.3–0.6 s in earlier filmed Cast starts. [Measured AVC rate changes](changes/movie-completion.md#hold-the-clock-during-a-display-change) improved after Base held the clock during the cover. Both 24→60→24 cases showed 320/324, both 25 starts reached 328 or 329/330, timed 60→30→24 reached 340/342. Sustained 1080p60 counted all 720. All seven reached the last timestamp, with no observed reversal. Some handoffs were unsampled. [Disabling the sampler](changes/movie-completion.md#playback-with-internal-sampling-disabled) left four of seven counts unchanged. Even without explicit drops one to three pictures remain unaccounted for on mixed films. Untimed slow sections following a faster one can remain at 60 Hz. [Eight comparisons](changes/movie-completion.md#does-monitoring-change-playback) found the same first gap without polling or live logging. [Sixteen Web plays](changes/web-streaming.md#does-the-page-timer-cost-pictures) counted 3,840/3,840 with browser queries every 250 ms and 3,839/3,840 without. Median open to ready was 657 and 608 ms respectively. Treat timing as sensitive to the test setup. | Check the timestamp of each displayed frame through startup, rate and size changes, separately with and without timing in the stream. Distinguish omitted frames from a missing tail. |
| Reference memory and portrait films | The TV showed nothing at 1080p with 16 H.264 references and stopped after 63 pictures at 1040 rows. The emulator played both. The [TV measurements](changes/movie-completion.md#h264-reference-pictures-at-narrower-widths) put 1440×1088 at nine references. With ten it lost four frames twice. [Testing the Cast fallback](changes/movie-completion.md#reference-checks-before-the-decoder) gave only 223 in software. On `7d82fd6c703e` Cast kept this case on the chip and reached 238. The following title at nine showed 240. At 1920×1088 with 16 the fallback drew 180 in `deb66499e290`. At 1920×1040 with 16 on `7d82fd6c703e`, software reached the end with 202. The next supported title reached 240. [Five more Cast cases](changes/movie-completion.md#which-avc-fallback-shows-more-pictures) reached 1168/1200 on the chip in `995ac55aab36`, against 1141 with software on `42f4fbf7ed2d`. At 1536×960 with 16 the earlier chip test showed all 240 and at 1552×960 it showed 233. The installed Base and Web sink compare both sides to [measured limits](../line/src/cast/h264/limits.json). The [Web upgrade](changes/web-streaming.md#h264-reference-limits-in-web-engine) on the TV recovered two files. With nine references at 1440×1088 and ten at 1920×960 the counts reached 120/120 and 144/144. Both played after an over-limit refusal. At 960 rows a guest rejected 11 in 142 ms, then showed 72/72 with 10. Litefin requested conversion in an earlier guest. The [native client](../player/README.md#sending-a-film-to-base) requested conversion for 13 references on a real lab Jellyfin. Host decoding took 48/48 with four, then 240/240 from the next direct file. On `8f89b7892d3d` Player also [checks the listing](changes/player-install.md#choosing-the-jellyfin-picture-before-requesting-it) before requesting video. A loopback server received a conversion request first for 1080p with ten references, a direct request with eight. Portrait H.264 at 720×1280 rose from 139 to 187 distinct pictures of 240 with partial page uploads on `7b665e1382ce`. Counting all 205 exchanges would include 18 repeats. A faster comparison in `d19c101b0936` took 52 ms instead of 78 ms but only reached 188 distinct frames. The [shared buffer](changes/cast-portrait.md) in `912e792d46c0` reached 201, against a target of at least 230. On the [silent version](changes/cast-portrait.md#the-same-video-with-no-audio-track), `00d2c3286dea` showed 204, `141ab36ab65a` transferred 38% fewer page bytes and showed 204, and `f1c67cfe5df1` showed 213 with 37 long gaps. In [eight runs](changes/cast-portrait.md#does-the-test-interfere-with-playback) on `522edc671aba` the first plays reached 200 and 204, later plays 214–225. Omissions persisted with no live log reader or status requests. [Drawing while held](changes/cast-portrait.md#drawing-frame-zero-while-the-clock-waits) on `37d2ab71dd14` reached 214 and 219 on the first plays and 221–228 on repeats. A gap reached 202 ms. Removing [GPU timing messages](changes/cast-portrait.md#timing-messages-from-the-renderer) gave 1323 of 1440 pictures versus 1333 in six matched runs. The previous build was restored. [Sharing redraws](changes/cast-portrait.md#sharing-a-redraw-with-the-next-picture) on `52b9ec5eabc8` raised that to 1367. Four of six runs reached 230 frames. The longest gap was 200 ms. [Adding six pictures of lead](changes/cast-portrait.md#keeping-six-more-compressed-pictures-available) reduced the count to 1350 and lengthened the worst gap to 267 ms. [Limiting early discards](changes/cast-portrait.md#predicting-which-packets-arrive-too-late) gained 14 pictures across six runs. The longest gap grew to 250 ms. [Preparing frames earlier](changes/cast-portrait.md#preparing-the-next-picture-earlier) reduced long gaps from 228 to 143. The wide control was a single play. In [alternating visits](changes/cast-portrait.md#alternating-the-preparation-time-on-the-tv), the wide count changed direction. Earlier preparation reduced long gaps but lost six and ten upright pictures per three plays. The viewer saw choppy motion without image corruption. We kept 16.667 ms. The [Web sink](changes/web.md#rotated-phone-films) rejected three rotated files in host checks before sending a sideways frame. [Player with Jellyfin](../player/README.md#films-filmed-upright) converted both a rotated file and upright 720×1280 AVC. All 96 pictures matched the scaled references within two levels per plane on average. [The silent upright AVC pair](changes/cast-portrait.md#the-last-visible-controls) reached 223/240 and 573/600. A one-column overlay remained at the end. [Comparing less of the old page](changes/cast-portrait.md#the-same-pictures-at-a-height-the-decoder-accepts) reduced scan times with mixed results at 229/240 and 570/600. A 606×1080 encode reached 240/240 by decoder count. Portrait HEVC 1440×3120 reached 240/240 by count. 2160×3840 failed twice. [Checking the next size](changes/movie-completion.md#checking-the-first-packet-at-a-different-size) kept the first oversized packet out of the decoder at an HLS discontinuity. The retry stalled. A replacement played 240/240. | Exercise direct play, conversion where available, prompt refusal, the next title, repeated and paused seeks, and replay after end. |
| End of stream | Both 24 s VP9 trials returned FINISHED but the owner suspected one ending. In a loaded 4K guest, completion overtook 12 of 597 submissions. Waiting for decoder handoff and display latency left none outstanding. The TV on [`734c5f7a78cf`](changes/movie-completion.md) reached 24.000 s twice for each title before ending. On the next panel check, the closest match to the final exposures was the last source picture for both clips. The [short count correction](changes/movie-completion.md#short-counts-after-a-submitted-end) in `82755e92e9b3` returned FINISHED at 479/480, 481/482 and 239/240 on the TV. An unlimited allowance could also accept 1/480. [Limiting the exception to two](changes/movie-completion.md#how-short-can-a-successful-end-be) on `0fff12f4f319` preserved FINISHED for 479/480 and 238/240 at 8 s. A stall with three outstanding timed out in the guest. H.264 sometimes failed to report the end in Web. A distinct start-code error in the emulator stopped 5 of 72 generated streams. The corrected model stopped none. | [Reordered pictures after a seek](changes/movie-completion.md#a-seek-into-reordered-pictures) passed on the host. [Player ignored a late end and replayed from zero](changes/player-install.md#finishing-a-film-after-a-jump) on a test clock. Check the paused and last pictures on the panel, stale completion after a seek on the TV and a single end notification in Web. A model fix cannot establish the cause on the TV. |
| Large Jellyfin music libraries | [Real library](changes/player-install.md#browsing-and-playing-from-a-signed-in-jellyfin-library) on `2c7267c6f9cb`. Albums and artists both reached the 5,000-item limit. Opening Albums took 5.63 s and Back from a record took 5.65 s. Songs timed out. Since `def49b8095b7`, [large libraries open by letter](lumo-player.md#large-music-libraries). All 12,001 albums of a test library on a computer were reachable, and no page took longer than 467 ms. | Open Albums, Artists and Random Songs of the real library on the TV. |
| Last Player position | On `b8738c5a531c`, a generated 18 s direct film reported 18.233 s. The [controller fix](changes/player-install.md#saving-the-last-media-time) also keeps a retry from skipping those 233 ms. The same final seven seconds reported exactly 18.000 s on `d64ff51d8f74`. [The TV retried](changes/player-install.md#exact-retry-on-the-m60-d1) exactly at 5 s and finished at 18 s. | Check a live conversion and the visible gap. |
| First picture after HDMI-5 | The guard counted one interrupt between HDMI and the return from Cast on `734c5f7a78cf`. The same increase occurred before any film on `e6587645fdd2`. The next two films on that boot left it unchanged. With `7b665e1382ce` the count rose on the empty Cast page before the sender connected. It stayed unchanged through playback and handback. On `a28f4c3539f7` Base sent a single 640×360 black picture in that interval. On `d19c101b0936` the interrupt came about 170 ms after that frame started and 130 ms before the processor announced its size. On `82755e92e9b3` the guard rose once on the blank page, again by the first 4K HDR10 play and once more before the third clip ended. On `0fff12f4f319` the count advanced on the empty page and once more by the end of two Cast clips. The driver logged no cause. The [first switch to HDMI-1](hardware.md#first-picture-after-starting-on-hdmi-5) after a restart on `b8738c5a531c` also raised the count from zero to one. The first Cast visit then added nothing. HDMI-2 without a signal left the count at zero on `d64ff51d8f74`. Live HDMI-1 raised it to one. On `0b869a9e010c` the increase came about 0.45–0.51 s before the first stable 4K60 report. On `bb682e393827` the [first recognition](hardware.md#first-recognition-on-the-main-chip) came 130–190 ms after the count rose. On `2c7267c6f9cb` it rose during the 156 ms query. | No driver message or known picture impact. Leave the cause open and investigate further only if the picture is affected. Preserve the driver protections. |
| Computer without a picture after its restart | On December 30, 2026 the computer on HDMI-5 started twice without a picture. The first time the TV showed Hub. The second time it showed HDMI-5, and Base plugged the TV in anew several times in the first 20 s, because nothing came and because of full color. The computer showed nothing of its start. That these belong together is likely, not proven. When its system asked for the display data (EDID) after 51 s, the TV had just gone to HDMI-1, and nobody answered. Back on HDMI-5 the picture came after 5 s. The converter's program explains the missing answer: beside another input it leaves the plug of HDMI-5 in and switches the receiver off that answers. Choosing the input pulls the plug for 0.8 s and switches the receiver on. The steps of Base pulled it twice in a row, with a moment without an answer in between. | HDMI-5 [goes on answering](../base/src/picture/resting.rs) beside other inputs. A device that has just got its power has [a minute of rest](../base/src/silent.rs), also from the check of full color. After that it gets what choosing the input does, every 15 s until 3 minutes after its power. Choosing the input again does it at once. In a guest, a device with power and no signal got nothing for 60 s, then one attempt after 60.7 s and one after 75.8 s, and none after its picture. Beside Hub it was left alone. The guest's converter does not know the order that keeps the receiver on. | On the TV: does HDMI-5 still answer after more than 5 s beside another input, and does the other picture stay clean? Then start the computer while the TV shows Hub, and once on HDMI-5. Read the plug events in the computer's log. |
| Cast quality changes | On `eb5d6195f17a` [four 24 fps changes of size](changes/cast-presentation.md#the-page-and-the-decoder-change-size-at-different-times) needed no new placement. Both 432-picture films finished, one with silent AAC. Each had 430 shown and zero explicit omissions. On `b23a9ba462ec` a [forward seek and return](changes/cast-presentation.md#a-single-placement-through-the-seek-and-return) avoided both extra placements. After the jump the count reached 239/240, zero marked omitted. The one short interval spanned the quality change at 12 s. | The five explicit omissions on `ef73e1adf61a` and six in an earlier silent AAC test remain unexplained. Check visible continuity across changes. Keep size changes separate from rate changes. |
| Long films | On `b07ca8829d2a` the [picture record](changes/cast-streaming.md#keeping-a-short-history-of-buffered-pictures) stayed within 128 entries during a two-hour ARM check. The previous host control retained 432,000. [Twenty minutes of silent 1080p60 HLS](changes/cast-streaming.md#twenty-minutes-over-cast) finished with 72,000/72,000 counted on the TV. One HTTP 503 was retried in 360 ms. No further buffering or clock waits were recorded. | Check longer viewing with varied content, sustained outages, sound, seeks and the panel. |
| Streaming | [Test on the TV](changes/cast-streaming.md) with `a28f4c3539f7`. The 67 Mbps six-second HLS film started after 23 s but stopped twice. Its last reported position was 23.962 s. The same packets in one-second parts finished with 960/960 shown and a 17.15 s pause. The receiver answered in the guest while the media page on the TV took up to 14.5 s to answer. DASH, direct MP4 and an HLS retry after HTTP 503 each showed 192/192 in separate guest tests. On a [separate test page](changes/cast-streaming.md#how-many-bytes-did-the-page-copy), prefetching a 71.7 MB part led to 13.1 GB of measured array writes in desktop Chromium 84. On `52b9ec5eabc8` the [silent HLS and DASH versions](changes/cast-streaming.md#silent-playback-without-a-live-monitor) stopped near 24 s even with no live monitoring. All 40 one-second HLS parts finished, with about 16 s of buffering both without polling and with 14 requests. [Increasing the limit](changes/cast-streaming.md#keeping-three-segments-at-once) to 176 MiB failed at the same 582 decoded pictures. The receiver [retried the entire 71.6 MB part](changes/cast-streaming.md#following-each-six-second-request). Splitting just that part let it finish at 132.23 s with 941/960. [The same direct MP4](changes/cast-streaming.md#the-same-packets-in-one-mp4) finished at 42.96 s with 960/960 after startup buffering. [Shortening the pause after slow transfers](changes/cast-streaming.md#waiting-less-after-a-slow-network-read) left it stuck at 24.118 s with three requests for part 5. The slowest status reply took 18.79 s. Serving [the same file two ways](changes/cast-streaming.md#two-ways-to-play-exactly-the-same-fragments) stalled at 582 decoded for HLS byte ranges and finished 960/960 for direct MP4. A [jump to 29 seconds](changes/cast-streaming.md#jumping-to-the-largest-fragment) answered in 171 ms but Base waited eight more times for 2.25 s in total. With [six one-second pieces at the peak](changes/cast-streaming.md#dividing-only-the-busiest-six-seconds) all twelve requests succeeded once. Playback finished in 118.78 s, with 47.11 s of reported buffering after startup, 951 shown and nine omitted. With [two 4K variants](changes/cast-streaming.md#offering-a-lower-rate-at-the-same-resolution) the TV requested only the 11.45 Mbps version, finished all 960 frames with no mid-film buffering reported and answered in 15 ms at the median. The [paced transfer](changes/cast-streaming.md#a-transfer-that-keeps-moving-past-thirty-seconds) reproduced a full retry at 30.373 s despite steady writes. A whole-request deadline is the leading explanation for the large fragment retry. With [low-rate pictures in the large sixth transfer](changes/cast-streaming.md#a-large-sixth-transfer-with-the-lower-rate-pictures), the receiver requested that part three times and never fetched the seventh. Slow intake on high-only HLS and DASH remains open. [Moving the padding](changes/cast-streaming.md#video-before-the-trailing-bytes) after all the video still stalled at 717 decoded. [Starting the playlist at the peak](changes/cast-streaming.md#request-the-sixth-part-at-startup) drained those 71.6 MB in 6.405 s and finished. A cold jump to the same part on the full playlist took 32.347 s to drain and never played. [Without prefetch on our own page](changes/cast-streaming.md#without-prefetch-on-our-own-page), the sixth transfer in a closed guest fell from 22.127 s to 5.155 s. Two appends hit the buffer limit. [Shortening the forward buffer](changes/cast-streaming.md#a-shorter-forward-buffer-on-our-own-page) prevented those two refusals. The player still waited 15.83 s and omitted 121 pictures. The native [Jellyfin direct MP4 check](lumo-player.md#the-high-bitrate-title-through-jellyfin) matched 960/960 decoded images and timestamps on a computer. | Require continuous playback, prompt player controls, normal completion and recovery through network changes, ad breaks, repeated titles and long films. |
| 4K through the built-in Chromecast | On `def49b8095b7` an original HEVC film of 40 Mbit/s and 60/s waited about 0.65 s after every 2 s. 30.9 Mbit/s arrived, with no picture left out. The likely cause, not proven on the TV, is decryption: the server insists on AES-256-GCM although the receiver offers ChaCha20 first, and this processor has no instructions for AES. The owner accepts this (December 30, 2026), so no work is planned. |
| Interaction | Hub reached 724 of 726 single-refresh steps. The picture menu reached 38 of 75 during initial 4K playback. A filmed menu slide paused up to 67 ms. [Reusing rows](changes/menu-rows.md#scrolling-on-the-tv) reached 242/242 single steps over HDMI-5 and 194/219 over silent 4K60 on the TV. The six scrolls reached 61/71 against 55/68 on the same clip. All four longer pauses came before scrolling. A [Settings preview](changes/menu-rows.md#opening-with-a-prepared-page) had no demonstrated startup gain. Earlier waits were 162 ms cold and 7.81 ms warm. A short 4K60 run regressed from 0 to 53 ms. [Removing the idle preview](changes/menu-rows.md#reopening-the-input-chooser) cut repeated Input preparation from 11.929 to 0.812 ms on HDMI-5. All 230 steps fit one refresh. The first opening after update took 28 ms. [Two 4K60 runs](changes/menu-rows.md#returning-to-one-refresh) gave 28/56 then 40/64 singles over six scrolls. Uneven steps rose from 12 to 19 and late steps from 10 to 13. The Cast builds and key spacing also differed. Back waited 183 ms for rows. With [the same Cast code in four visits](changes/menu-rows.md#one-or-two-frames-before-speeding-up), requiring two early frames to resume single steps increased uneven intervals from 27/291 to 35/292 and cut late ones from 21 to 19. Kept the original rule. Opening Settings still spent over 200 ms waiting for rows in three visits. [Keeping the writer off CPU 0](changes/menu-rows.md#processor-choice-for-the-slide-writer) left both long pauses on the first visit. Restored the control. All 72 keys reached their targets and all 5,760 movie frames were counted. [Sharing selection writes](changes/menu-rows.md#result-on-the-tv-with-shared-writes) on `ef73e1adf61a` left the early moves slow at 5/14 single intervals. Restored the original threshold in `b23a9ba462ec`. [Whole-block comparisons](changes/menu-rows.md#first-4k-visit-with-whole-block-comparisons) on `d659bb402b6c` gave 3/14 early singles and 235 ms waiting for rows on opening. Restored a single writer comparison path on `bf8762814b4a`. [Preparing Settings separately](changes/menu-rows.md#the-first-separate-frames-on-the-tv) on `92df3b35e5df` brought opening waits to 17 ms with 15 single steps. The first two Down presses still had seven doubles in 17 intervals. [Packing early](changes/menu-rows.md#result-with-packed-driver-calls) on `41dabb806673` had three longer intervals on the second Down. Restored the previous writer in source. Both visits reached all 18 targets and counted all 1,440 movie frames. No panel timing yet. | [The first opening after the idle clear](changes/menu-rows.md#first-settings-opening-with-the-idle-clear) had 11 single steps and two doubles. The first Down had seven doubles. Measure key to visible response and refresh intervals with overlapping controls on HDMI, Cast, Web, Hub and no signal. The [two Web queues](changes/web.md#navigation-while-a-worker-is-busy) passed a twelve-move test separately. Target 60 fps without lost keys or movie regressions. |
| Sound | The owner missed the first word on an [optical AAC trial](changes/film-sound.md). With a silent prefix in `e80ea572e979`, the mic picked up the first word on both immediate starts. The first count had a 60 ms timing change. The prefix added 768 ms before playback. After a backward seek on [`01ecbbb7c7fa`](changes/film-sound.md#the-first-word-after-seeking), the owner heard the repeated word in full on optical. The mic overloaded on that seek. A later [24 fps optical start](changes/film-sound.md#optical-startup-pause-on-the-tv) waited 42.68 ms during delay adjustment. The viewer saw and heard no problem in either subsequent order. Startup pause deferred. A possible 25 fps offset remains unconfirmed. | Reduce startup time. Check song transitions, pauses and sync. Listen on speakers, ARC and analog. Keep Dolby Digital Plus conversion disabled until it passes with format transitions. |

## Pending reliability and installation checks

| Change | Available evidence | Outstanding |
| --- | --- | --- |
| Desktop's browser, `Audio` with a source | With media off, WebKit 2.54.6 ends the page when a script gives a real `new Audio()` a source. A script in the page view takes its place in every page and frame, except in the first empty document of a frame | The next engine build has to leave `Audio` out while media is off |
| Audio after a Cast seek | The [prepared receiver](changes/cast.md#arm-check-of-cast-audio-after-seeking) passed seven starts and stops with five exact PCM blocks. A second jump before any samples arrive no longer invents an audio position. | Listen for the first sound after each jump and check completion on a real receiver. A new preroll packet matching the prior timestamp exactly is still ambiguous. |
| Cast identity | The [bounded reader](changes/cast.md#settings-and-the-parent-of-the-receiver) runs on the TV. The ARM guest retried a failed write and kept a changed identity through rollback. The launcher on the TV waits five seconds after a failed save. The same receiver advertised itself across the later TV updates. | No comparison across the first restart. Keep failed writes and deliberate identity changes in the isolated guest. |
| Reset | [The installed Base](changes/player-install.md#keeping-the-reset-decision-across-interruptions) includes Web apps and sessions in a confirmed reset. In the guest an interrupted cleanup stays pending, keeps previous sessions closed and preserves administrative access. On the TV no decision was pending. Three Web receipts survived the update. | Exercise failed cleanup with any newly supported app in a disposable guest. Never reset the owner's TV as a test. |
| Service supervision | A missing socket on a running Hub recovered in 93.66 s in a guest. Login and phone control stayed up. The matching Hub and Base preserved network isolation and the 64 MiB cap before and after replacement. [On the TV](changes/player-install.md#watching-the-services) the new Base gave the installed Hub a 64 MiB limit. [Hub on `bf72842a701d`](changes/player-install.md#isolating-the-hub-program) kept that limit, had no route to the external network and still offered Player through Apps. | Check failure, recovery and responsiveness under memory pressure. Keep the login and network independent. |
| Cast selection | [Automatic return](changes/cast.md#returning-to-the-previous-input) on `18f13623a27a` took 9.9 s after Base refused a 2160 × 3840 HEVC film. The next title in the same page brought Cast back and finished with 450/450 by count. A missing receiver in a guest returned with a notice in 6.31 s. The [local 8K rejection](changes/cast.md#when-the-receiver-turns-down-a-picture) on `d2c51fd40942` returned to HDMI-5 in 9.95 s, then the next film played 450/450. On [the updated Base](changes/cast.md#which-cast-failures-should-change-the-input) a saved identity cannot cancel startup supervision. Repeated errors, wake and manual input choices passed on the host. Three HLS load failures and a midstream error on the TV left Cast selected. With the new size check a retry was still buffering at 6.952 s after a minute. No notice. A new title in the same app finished. [Back after a failure](changes/cast.md#a-failed-cast-title-and-back) on `d429e9fe61ab` replaces the media timer. Cast stayed selected past 11 s with a retry waiting for its first byte. The title finished 450/450. Back and app closure returned to HDMI-5 within 1.63 s and 5.57 s respectively. [A film without a picture](changes/cast.md#a-film-that-never-begins) gets a sentence after 30 s in the source, checked with a made-up cast in the guest. | See that sentence with a real cast. A video that the app turns down before its player opens, and a film that stops after its first picture, still say nothing. Check the visible message, locks, disabled network, mid-film failure and wake-to-sleep behavior. |
| Process protection | The [Cast graphics supervisor](changes/cast.md#graphics-supervision-after-startup) dropped root on `e426b4ce4e45`. One of ten Cast processes still runs as root. Kernel protections and the firewall run on the reference TV. [Home Assistant Core](changes/hub.md#core-across-the-m60-firewall) discovered and paired with the M60 guest through that filter, selected HDMI and Hub, opened the store and restored the original source. | Review per-service rights, memory limits and restart diagnostics. Check discovery, pairing, power, sound, sources and Hub with the phone and Home Assistant on the physical network. |
| Updates | The [installer source](alone.md#space-for-a-trial) protects current, running and pending versions during cleanup. Interrupted and low-space cases passed on a disposable filesystem. The reference TV took [one combined update](changes/player-install.md#opening-player-from-installed-apps) with the fallback held fixed. Local checks rejected a wrong owner, wrong source and altered bytes. The [drive check](alone.md#checking-a-drive-on-the-computer) keeps the last confirmed reader across builds, including a lost installation reply. [Host tests](../start/tests/cut.rs) end an update and the decision to keep it after each single change, cut its archive at every block and leave too little room. A whole release started each time, and nothing was left over. They cannot show what the TV's card does when the power goes. | The reference TV uses the owner-only layout. Check an interrupted transfer and failed trials on a device when working on the installer. |
| New owners | A [signed first build](install.md#evidence-and-remaining-checks) reproduced in two folders on the same host. SSH and an emulated FAT32 drive each started the same ARM trial. Fresh primary and fallback logins passed. The SSH trial verified nine files, approved the same boot and restored the original startup script with metadata. With Base unreachable in a second signed guest trial, approval failed despite both logins. The next boot selected the original without another startup choice. Host tests rejected stale approval, damaged downloads and extraneous entries. USB delivery still uses an existing SSH login for control. | Check independent builders, notices, trusted distribution and key rollover. Physical first start, drive handling, logins and return with the original installed remain unverified. Keep local firmware, drivers, receivers, keys and settings private. |

## Features awaiting evidence

See the [responsibility audit](apps/responsibilities.md) for the
current owner of each earlier service function. The [current
phone interface](phone-api.md#phone-control-on-the-bare-system)
and the earlier manager comparison have different scope.

* [All five HDMI selections](hardware.md#inputs-standby-and-network-on-the-reference-tv)
  responded. Only HDMI-1 and HDMI-5 had signals. Check live sources
  on the other three, Full UHD Color fallback and reconnect, HDR10,
  HLG, CEC, low latency and the HDMI-5 HDR picture. Preserve manual
  picture choices across automatic changes.
* Quick Start recovered the HDMI-5 signal in 1.829 s. Check Eco Mode,
  timers, wake sources, screen off and return to the intended input.
  Wi-Fi received packets with Ethernet preferred. Test Wi-Fi alone,
  Ethernet transitions and address changes. The clock was within
  one second of the host after restart. Check drift and resync. Keep Bluetooth
  pairing in the virtual setup, except for the
  [first one with the owner](../AGENTS.md#protect-the-tv).
* [First pairing and lost-phone replacement](bluetooth.md#first-use-and-replacement-on-bare-base)
  passed in an isolated network with Base, Phone Control, simulated
  rear buttons and a replacement over virtual Bluetooth. Check physical
  rear-button navigation and Wi-Fi pairing after an eligible first start.
  The [prepared Base](handoff.md) includes the setup page. In the
  ARM guest, System opened all five choices and Lost Phone opened
  Paired Devices. Keep existing phones on the reference TV paired.
  The isolated Android client read HDMI-5, Hub and HDMI-1 from the
  new [app report](phone-api.md#phone-control-on-the-bare-system).
  [Paired control on the TV](changes/player-install.md#phone-control-on-the-tv)
  identified HDMI-5, Hub and Player, hid the identity under the
  keyboard and opened Player in 397 ms. The [Android 17 remote](changes/player-install.md#opening-player-from-installed-apps)
  showed all four programs and opened Player. [Lumo CLI and MCP](phone-api.md#installed-apps-in-lumo-cli)
  agreed on all four entries from HDMI-5. [App changes](changes/hub.md#recognizing-an-installed-package-and-its-update)
  reached the phone inventory in an isolated test with the ARM Hub.
  [Stock SmartCast after HDMI](phone-api.md#smartcast-after-hdmi)
  can advertise app inputs and some foreground programs. The working
  Android source checks the selected row despite a stale input name.
  A complete list of unopened stock apps is unavailable on the
  reference firmware. [Partial Web app lists](phone-api.md#when-part-of-the-app-list-is-missing)
  now keep healthy rows without confirming a removal. Check Retry and Web launch,
  other Android versions and input capabilities. In a separate [Jellyfin lab](../player/README.md#changing-captions-while-paused)
  one picture stayed paused at 1.5 s while Base received the cue,
  cleared it and restored it. [On the TV](changes/player-install.md#captions-from-a-paired-remote)
  the caption control changed Off and On while a sample movie held
  at 1,941 ms. Confirm the actual text and its placement on the panel.
  Check analog video and the panel appearance of full-size photos.
* [USB Drive](changes/player-install.md#usb-drive-as-a-source) on
  `d5470c83c14f` opened a FAT32 drive on demand and released it
  on Back. Zero writes. The guest opened pictures on FAT32, NTFS
  and compatible ext4, a silent MP4 on FAT32 and a [JPEG and MKV
  on a whole exFAT drive](changes/player-install.md#media-on-an-exfat-drive-without-a-partition-table).
  The [USB music check](changes/player-install.md#music-files-on-usb)
  returned to Music on `8ef7fd46b6e7` in the guest with a playlist
  of MP3, FLAC, M4A and WAV. A [large exFAT video](changes/player-install.md#a-movie-larger-than-four-gib-on-exfat)
  opened and finished after a jump past the four GiB offset on ARM.
  In the [camera check](changes/player-install.md#camera-media-in-the-arm-guest-and-on-the-tv),
  the 12-megapixel JPEG appeared upright. USB MOV in the guest counted
  118 of 120 pictures. The model alone released the last two when
  drained. Cast on the TV counted 120 from the same video. The
  [older formats](changes/player-install.md#older-usb-formats)
  check added FAT12, FAT16, ext2 and ext3 on ARM, including
  numbered photo order. Check actual files on a separate drive
  on the TV.
* [Litefin in a host browser](changes/web.md#back-after-seeking-in-litefin)
  returned to the second movie after playback. A longer film resumed at
  40.96 s in a fresh browser session. The [menu observer](changes/web.md#back-from-a-litefin-track-menu)
  now follows Back through track choices and playback settings on
  the host. [Changing audio while paused](changes/web.md#keeping-pause-when-switching-litefin-audio)
  now keeps Pause and saves the position in the browser. [Text on a
  paused picture](changes/web.md#changing-subtitles-on-a-paused-picture-in-litefin)
  changed languages and survived both soundtrack changes. The [earlier
  TV package](changes/web.md#updating-litefin-on-the-existing-web-engine)
  included the Pause and conversion changes. Both standalone web
  clients have since been removed from the reference TV. Continue
  Jellyfin and Immich checks in [Lumo Player](lumo-player.md).
  The [Web movie sink](changes/web.md#picture-counts-from-base) now
  accepts measured picture counts. [Three seeks on the TV](changes/web-streaming.md#web-file-ends-and-paused-seeks-on-7d82fd6c703e)
  counted two more pictures shown than decoded, including both
  paused-end seeks. The [shorter clock interval](changes/web-streaming.md#checking-the-clock-during-a-paused-seek)
  moved the first observation from the third picture to the second
  in a paused 24 fps file. 60 fps and HEVC reported the second
  picture too. [Accounting for the surplus](changes/web-streaming.md#counting-pictures-after-a-jump)
  kept the hardware readings. The four-second replays
  counted 96 for 96 decoded at 24 fps and 240 for 240 at
  60 fps. The first visible picture remains unverified.
  One automatic return to the list succeeded.
  Check the page during playback, after seeking, at the end
  and again on starting another film.
  [Immich Lite](changes/web.md#back-from-a-photo) restored the same thumbnail and
  album in an isolated browser. Offline sign-out also survived a
  [fresh session](changes/web.md#reopening-a-photo-library).
  Those Web checks and server revocation remain unverified on the
  TV. Measure Web response against 150 ms median and 300 ms at the
  95th percentile.
* [Hub identifies the bundled apps](changes/hub.md#recognizing-an-installed-package-and-its-update).
  Independent publishers and approval of catalog delivery remain open.
  Check optional apps through install, permissions, PIN, launch, suspension,
  resume, close, disable and removal. Release audio and video immediately.
  Require reliable, opted-in resume before showing titles in Hub.
  In the [ARM guest](lumo-player.md#arm-package-in-the-closed-guest),
  Player signed in, paused at 2.095 s, resumed after a process
  restart, finished and signed out. Removal left Apps usable.
  A second guest confirmed removal without prior sign-out. It cleared
  the local login, retained Hub and returned through all three inverses.
  [The owner TV](changes/player-install.md#installing-base-and-player-separately)
  kept Player as a separate program alongside Litefin. The first
  startup had no account. [Native playback](lumo-player.md#native-jellyfin-on-the-m60-d1)
  completed a silent 24 s H.264 film. The panel check reached the
  final mark on both sides. The first half-second remains open.
  Both paused jumps reached the expected server times. Resume
  worked with the test server. The [final pause report](changes/player-install.md#the-final-paused-position)
  matched the position saved on Back, previously 132 ms apart.
  [Untimed AVC](lumo-player.md#matroska-timing-on-the-tv) with 25 fps
  timestamps started at 25 with the matching Matroska declaration
  and 60 when the file said 24. Both reached 300/300. [MP4 timing](changes/player-install.md#the-last-picture-in-an-mp4)
  and the end of a long final image passed on the computer. Check
  motion, the first picture and the held image on the panel.
  The memory guard rose by one on four first movie visits after
  restart. In one it stayed zero
  through sign-in, then rose between Play and the first pause. On
  another it stayed zero until at least the early read after Play.
  Check the cause and resume with Jellyfin on the TV.
  [Server discovery and setup](changes/player-install.md#signing-in-from-the-sofa)
  passed with a disposable local Jellyfin server. The [physical discovery check](changes/player-install.md#finding-a-server-behind-a-proxy)
  returned one real network reply from a temporary responder.
  A TCP-only server behind an HTTPS proxy can remain absent.
  Review of a configured Litefin address reached Quick Connect
  in the isolated lab. The [new offer](changes/player-install.md#the-configured-choice-on-the-tv)
  appeared first on `bf8762814b4a`. [Both real sign-ins](changes/player-install.md#two-signed-in-libraries)
  worked on `2f897d4258f1`. The combined home page needed a retry
  to show both libraries. It is gone. Player asks only the chosen
  server, and [both opened on the first try](changes/player-install.md#source-selection-with-two-real-servers).
  The [new build](changes/player-install.md#opening-player-from-installed-apps)
  listed the four installed programs and the phone opened Player.
  The [paired Android test](phone-api.md#following-a-store-installation)
  also followed a Hub app through disabling, opening and removal.
  Check list refresh on a device and stock app inputs separately.
  The [installed update](changes/player-install.md#resume-on-return-to-a-title)
  passed mixed folders and one-press Resume in the guest. A
  [visible address confirmation](changes/player-install.md#confirming-a-discovered-address)
  reached Quick Connect with one more OK on the virtual panel.
  [VP9 in Player](changes/player-install.md#original-vp9-in-player)
  preserved packets on the host and ARM CPU. On `d64ff51d8f74` a
  paused ten-second jump worked but the [VP9 end check](changes/movie-completion.md#vp9-pictures-before-the-seek-target)
  timed out. On `d3581bef086b` the reported last timestamp was
  one millisecond short and Resume still appeared. The
  [isolated final timestamp](changes/movie-completion.md#an-isolated-final-timestamp)
  correction is in `d5470c83c14f`. The [same paused jump on Cast](changes/movie-completion.md#the-paused-vp9-jump-on-cast)
  finished on `8ef7fd46b6e7` with the same 6,472 of 6,473 ms
  handoff. Check Player's final action after seeking, the panel
  and a converted soundtrack separately.
  [Last Search](changes/player-install.md#returning-to-the-last-server-search)
  recovered from a wrong port in the isolated Jellyfin lab.
  After [Quick Connect was enabled](changes/player-install.md#a-server-with-quick-connect-turned-off)
  on the test server, Try Again signed in with a new code and no edit.
  [Back during a slow poll](changes/player-install.md#back-while-a-code-is-pending)
  returned to the server list in the guest. Check actual discovery
  and cancellation with the owner's server.
  [After a change of size](changes/player-install.md#a-larger-sequence-after-playback-begins),
  the ARM guest paused beyond the cut and saved 5,907 ms on the server.
  [Further guest checks](changes/player-install.md#interrupted-films-albums-and-audiobooks)
  covered a lost conversion, skipping a broken song and resuming a
  book in chapter two. A [clean but short conversion](changes/player-install.md#a-conversion-that-ends-cleanly-but-too-soon)
  resumed at the previous display clock and saved 8,038 ms in the guest.
  The TV retried once at the last media time and reported 450/450 shown.
  A [film, song and film again](changes/film-sound.md#switching-between-a-film-and-a-song-in-player)
  reached both virtual outputs. The [stereo guard](changes/film-sound.md#repeated-hdmi-format-changes)
  kept working after repeated refusals on the host. On the TV
  check discovery on the owner's
  network, the cut, poster response, audio-only playback, changes
  between songs, Resume and removal separately.
* [Chapter starts and Immich photos](lumo-player.md#matching-the-player-update)
  use protocol 3. Base and Player in the installed `ef73e1adf61a`
  archive each name only version 3 of the player socket. Both
  readers rejected a change of protocol in just one program.
  On the TV, chapter two started at 5 s. Chapter three held the
  pause at 11 s. On `c4087d252c5a` the [full-size Immich viewer](changes/player-install.md#camera-media-in-the-arm-guest-and-on-the-tv)
  reached Ready in 391 ms. A [sample of thirty Immich clips](changes/player-install.md#checking-thirty-home-videos)
  had four title pages offering Play. Width and rotation were the
  most common remaining limits. A [Jellyfin film](changes/player-install.md#browsing-and-playing-from-a-signed-in-jellyfin-library)
  reached 901 pictures shown with zero left out through a manual
  stop. Check the panel, music playback and Navidrome separately.
* For Jellyfin, [converting Dolby Vision profile 5](changes/player-install.md#dolby-vision-through-jellyfin)
  produced 194 and 482 complete AVC pictures on the host. Check the
  SDR picture on the panel, particularly color and brightness.
  [A mislabeled source](changes/player-install.md#a-missing-dolby-vision-label)
  kept the wrong colors through conversion. Player caught it before
  release to Base. With a [matching second version](changes/player-install.md#reopening-a-compatible-version)
  it played that file and resumed at 4.5 s on the host.
  [A second client and two sound tracks](changes/player-install.md#saving-a-position-from-another-client)
  covered resume from Search, the selected AAC and the matching
  captions in the lab. Check panel output and sources converted
  before Player can inspect the original. The internal Dolby
  Vision guard issue stays open.
  [Litefin on the computer](changes/web.md#dolby-vision-in-litefin)
  requested SDR conversion for profile 5 before playback. With
  conversion unavailable, Back returned to the title and a second
  film played. Verify the package in the TV viewer separately.
* [Reopening Player after HDMI](changes/player-install.md#chapters-and-hdmi-on-the-tv)
  on the TV restored Resume, waited for OK and requested 11,000 ms
  exactly from a sample server. Back reached Continue Watching.
  Verify visible output, an actual Jellyfin server, skip prompts
  over subtitles and real plugin markers. [Slow Web app launches](phone-api.md#waiting-for-a-web-app)
  need a phone check with a cold app.

## Release blockers and hardware limits

| Path | Evidence so far | Required evidence |
| --- | --- | --- |
| Protected test film | [Silent licensed AVC](changes/cast.md#first-licensed-test-film) on `c692b4831a3e` reached 39.350 s at 0.990×, 969 shown, zero omitted at stop. One early rebuffer. The [silent visit with licensed AAC](changes/cast.md#first-licensed-test-with-an-aac-track) reached 25.133 s with 615 shown, five omitted and no clock waits on `c4b5ddbd0bcd`. | Witness the panel. Check renewal, expiry, sound, other formats and the eventual end. |
| Netflix Cast | Initialization incomplete. Provisioning is a possible cause. | Authorized subscriber playback, controls, sustained picture and sound, clean exit |
| Disney+ Cast | Introduction reached | The same full subscriber test |
| Netflix TV app | No qualified publisher release on Lumo | An authorized removable app and the full subscriber test |
| Disney+ TV app | No qualified publisher release on Lumo | An authorized removable app and the full subscriber test |
| Home videos in H.264 above 1920×1088 | Of 30 checked clips, 12 are wider and 2 are taller, and Player says so. [Their sizes](changes/player-install.md#checking-thirty-home-videos) are 2224×1088 eight times, 3840×2160 four times, 720×1280 and 1920×1440. The chip's H.264 part ends at 1920×1088. | Open, for another time. The owner does not want copies made by Immich for now. The next step would be to measure how fast Cast's own decoder is at 2224×1088 with 15 pictures per second. |
| Home videos whose dots are not square | Player refuses such a file from a USB drive or Immich if its container says so (`pasp` in MP4, another display width in Matroska), as with 1440×1080 from older cameras. From Jellyfin, the server repacks an MP4 like that first. [The TV itself has the right shape](changes/player-install.md#a-film-whose-dots-are-not-square) from the film's own header. | Accept the file if its container and its header name the same dots. |

The optional [Cast video path](../cast/src/media/protected.rs)
uses the TV's own licensed facilities for eligible video.
[Recovery after helper exit](changes/cast.md#when-the-helper-exits)
passed on the host and in the ARM guest. The fix is installed.
[Protected sound](changes/cast.md#keeping-protected-sound-out-of-the-plain-decoder)
passed host and ARM guest tests with synthetic packets. On the TV,
queued stereo frames advanced from 77,824 to 167,936 with sound muted.
Audible output and synchronization still need listening checks. Disney+ has
yet to play a title on this path. Netflix also needs its own
provisioning and PlayReady path. No Netflix or Disney+ test
account is available. Opening the receiver page proves only that
the page starts. Keep release pending while any of the four
service paths is unverified. Use only authorized local components
and legitimate publisher releases. Keep protected storage and
credentials private.

VP9 10-bit HDR failed on the hardware decoder. Request a supported
representation. Keep known unsafe VP9 frames and withdrawn player
packages out of service. Keep the processor at 800 MHz. Follow the
[board limits](board.md) for every change.

## Large source files

* `base/src/media.rs`, 1,807 lines, about half of them tests: keep in one file. Its code has one job, to decide whose movie has the TV's one decoder and to bring its messages there in order. If it grows again, move the tests into a file of their own first, as with `base/src/media/movie.rs`.

## Security review at the end

* Desktop browser window: it shows the address and title that the page view reports, checks only that an address begins with http or https, and its website code has had no security review.
* Desktop browser downloads: the network process writes into Downloads itself, so a site that takes it over can change files there. A site can also start downloads without a question, up to the free space of Home.
* Desktop that has left the memory: its swap files hold pieces of the person's work, not encrypted and readable for root, until it closes. After a power cut they stay until the next start.
* Menu, System, Phones: Control Without Wi-Fi moved there from the Bluetooth page, which no assistant can read. An assistant that may change things now sees this switch and can choose it with keys.
* Web apps from USB: the publisher is only a name in a package that the owner has signed. Nobody proves it.
* Web apps from USB: an older version with a good signature installs over a newer one. The page shows both versions.
* Web apps from USB: an app with network access but without a fixed server reaches everything, also the home network. The page says so. One that opens a website reaches public addresses only.
* Websites of web apps: Web Engine doesn't ask `lumo-net` first whether its rules are in force, as the desktop does. If the kernel ever refuses them, such a website could reach the home network.
* WebGL in the Web Engine: the page's process of a streaming app that asks for it may use the graphics chip through the maker's old driver, so a flaw in the driver or its kernel part is within reach of that page.
* Streaming services in the Web Engine: the page may go on to any website with https, so it is not certain that a person still sees the service they chose. Each hears the model and the firmware version of this TV.
* Streaming services with the number of the TV: the page's own host gets it, and so does every script from elsewhere that this page loads.
* Streaming services in the Web Engine: what they keep, such as a sign-in, is not encrypted. The network processes of all services have the same user, and only the mounts of a visit keep them out of each other's folder.
* Prime Video: the player of Amazon's server may reach every public website at ports 80 and 443, not only Amazon's. The TV itself and the home stay closed to it.
* Web apps from USB: a power cut between the two renames of an update leaves the app out of Hub until the next installation brings it back.
* Streaming apps (not released): the TV's own browser, Chromium 72 from 2019, gets no fixes any more and runs without its own sandbox, shut in as its own user with the other folders covered, no device beyond the graphics chip and only public TCP, name searches and its answers on the TV let out, so it may open only the pages of listed services. Its server for developer tools is only kept from starting by port 1.
* YouTube and YouTube TV (not released): Cobalt, the TV's own program for them, is older than the browser and gets no fixes. Its OpenSSL is 1.0.1r with TLS 1.2 at most. It runs shut in like the browser, as a user of its own that may only search for names and reach port 443 on the internet. The filter goes by address and port, so it does not hold it to YouTube's own servers.
* Netflix (not released): its program is from 2021 and gets no fixes, with the same old OpenSSL. It runs shut in as a user of its own that may only search for names and reach ports 80 and 443 on the internet, because its first message goes without TLS and is encrypted in its own way. It can read the TV's Netflix identity, still encrypted, and its own words go to a log only after `look` has left out lines and numbers that may name the TV. That goes by words and length, so an unusual line could get through.
* Web apps from the Internet: one key signs the list for all TVs. Whoever has it can offer any app, and only an update of Lumo can replace its public half.
* Web apps from the Internet: a TV refuses only lists older than the newest one that it has seen. After a reset or before the first visit an old list is good.
* Web apps from the Internet: Base shows the kept list without checking its signature again. `lumo-web` checks it when it comes and before every installation.

## Before the first public release

* The streaming extra has rustls, ring and the crates that they need in it (`streaming/programs`). Add their licence texts to it.
* Updates keep themselves after ten minutes with two minutes of picture (`start/src/update/automatic.rs`). Make both times longer again.
