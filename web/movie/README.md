# Films in web apps

An app such as Litefin plays films with the TV's own decoder. The browser never decodes a
picture. It hands the compressed film to the [base](../../base/README.md), which has the decoder,
the sound and the clock, and leaves a hole in the page through which the film shows.

## The way of a film

1. The page plays a file or feeds a Media Source. WebKit unpacks it with GStreamer.
2. `rialtomsevideosink` and `rialtomseaudiosink` in [sinks.c](sinks.c) take the pictures as they
   are and the sound as 48 kHz stereo. WebKit has fixed names for such sinks. These two are our
   own, and nothing of Rialto is in Lumo. The first one also tells the base the code of the
   pictures, because the decoder opens for one of them. With it goes the number of the film. The
   base then does not wait again for a film that had no picture, and still tries the next one.
3. [door.c](door.c) sends both through one private socket, in the messages of
   [the player for Cast](../../line/src/cast/media.rs). It keeps the sound 0.4 s and the pictures
   1 s ahead of the clock that the base reports. If the page delivers too slowly, the film waits
   until enough of both is there again. For a film from Media Source WebKit keeps 2 to 3 s more in front of
   the sinks, so a script of the page [may take that long](../gpu/tests/wpe-build/webkit-supply.patch). The base also
   [waits by itself](../../base/src/media/supply.rs) when sound is missing, so it hears when a
   track is over or the sound has a gap.
4. The base shows the film below the page: [the door](../../base/src/web/door.rs),
   [the player](../../base/src/media.rs), [the change of the input](../../base/src/tv/film.rs) and
   [the page with its hole](../../base/src/view/hub.rs).

Before the first step, [pieces.c](pieces.c) corrects the pieces that a page hands to Media Source.
FFmpeg, with which most media servers cut a film, gives the first picture of a piece a wrong time
if others that come after it are shown before it. Without the correction the image would be broken
after such a piece.

The socket exists for one visit of an app. The [launcher](../runtime/launch.c) puts it only into
the sandbox of the page process, and the base accepts only the user of that process. Without
`LUMO_WEB_MOVIE` from the base the viewer has no HTML media at all, as before. In
`LUMO_WEB_MOVIE_ALSO` the base names what its player learned after the first films, with one word
for each capability. A page only hears yes to VP8 or Dolby Vision when
`vp8` or `dolby-vision` is present.

### Picture counts

With `video-counts` the sink asks once after each Start. A matching
Base reports how many pictures left the decoder for the display and
how many were omitted, including those dropped before the decoder.
It excludes pictures discarded while finding a seek target. Older
sinks never ask, so they never receive a new message. With an older
Base the sink keeps the estimate from the clock but omits the drop
field. Even a measured zero requires a report.

The WPE version in this build reads `rendered` as the total and
`dropped` as the omitted subset. Both values cover the film so far.
A seek keeps the previous totals but starts counting the new stream
from zero. A new film begins with no measurement. A count cannot
establish visibility, frame order or color. See the
[Web checks](../../docs/changes/web.md#picture-counts-from-base).

WebKit needs a few small changes. [webkit.patch](webkit.patch) hands films over, and
[webkit-vision.patch](webkit-vision.patch) limits Dolby Vision. Both say why at their top. The
[platform build](../gpu/tests/wpe-build/README.md#the-library-on-the-tv) applies both, and the library
that is on the TV has only the first. [build.sh](build.sh) builds our
sinks and FFmpeg's decoders for sound from [pinned inputs](inputs.lock).

## What plays

| | |
| --- | --- |
| H.264 | 1920x1080 with 60 pictures per second, 8 bits, and up to 8 reference pictures. |
| HEVC | Main and Main 10 up to level 5.1. That includes 3840x2160 with 60 pictures per second. |
| VP9 | Profile 0, 8 bits. Direct 2160p30 and 1440p60 passed a [Cast panel check](../../docs/changes/movie-completion.md#panel-check-on-912e792d46c0). Web still needs its own panel check. |
| VP8 | 1920x1080 with 60 pictures per second, if the base can do it. |
| HDR | HDR10 and HLG in HEVC, with the colors of the film. The page above keeps ordinary ones. |
| Dolby Vision | The browser on the TV says yes to every level of profile 5. The [next library](webkit-vision.patch) says yes only to levels 01–07 and up to 30 fps. Base checks the actual timestamps, including changes after opening. Profile 8 can play the underlying HEVC image. |
| Sound | AAC, MP3, FLAC, Opus and Vorbis, mixed down to stereo. |
| Containers | MP4 and Matroska or WebM as a file, fragmented MP4 through Media Source. |

These are the limits of [the TV's decoder](../../line/src/cast/video.rs), which the base checks
again for each film.

A page asks `canPlayType` or `isTypeSupported` first, so a media server can convert a film that the
TV does not play. WebKit answers for profile and level only in H.264, and with our patch for the
profile in VP9. In HEVC it says yes to all of them, and it never looks at the size. So a film in
HEVC with 12 bits, or one in H.264 that is larger than 1920x1080, gets a yes and then ends with an
error.

H.264 can refer to 16 other pictures. A film's level alone does not say how many it uses.
[Base](../../line/src/cast/h264/sequence.rs) and the [Web sink](references.c) read the
sequence header. They use the [same limits](../../line/src/cast/h264/limits.json)
before cropping or rotation. Each row gives the width, height and
reference count of a supported case. Stay within all three limits
of the same row. The [TV results](../../docs/changes/movie-completion.md#h264-reference-pictures-at-narrower-widths)
include 240/240 pictures at 1536×960 with 16 references and
233/240 at 1552×960 with the same count. At 1440×1080, nine
references worked and ten lost four pictures on each of two runs.
The [Web Engine test](../../docs/changes/web-streaming.md#h264-reference-limits-in-web-engine)
played both supported titles on the TV after a refusal. When the
sink refuses a film, Litefin can ask the server for a conversion.

The development sink also checks the image orientation of the incoming
track. On this path only a server that actually turns the pixels can
correct a [sideways phone film](../../docs/changes/web.md#rotated-phone-films).
A simple container change can lose the rotation without fixing the image.
A player with no compatible representation may show an error.

Through Media Source a page hears no for Opus and Vorbis. WebKit wants a parser for them there,
and the engine has none.

## Films in Litefin

Litefin tells the Jellyfin server what the engine plays, and [its TV layout](../tv/litefin.js) adds
a few settings that cost the TV least. All of them can be changed in Litefin's own settings.

- A film in a form from the table comes as the file that it is.
- Dolby Digital, Dolby Digital Plus, DTS and TrueHD are not in the engine. The server then converts
  the sound to AAC in stereo and sends the pictures unchanged, both in pieces of MP4.
- The development TV package describes the H.264 limit of 1920×1080
  at up to 60 fps in early requests and on retry. It keeps tighter
  limits and leaves HEVC dimensions alone.
- For [Dolby Vision profile 5](../../docs/changes/web.md#dolby-vision-in-litefin)
  use an HDR10 or SDR version if one is available. The package asks
  Jellyfin to convert the video when possible. A server that only
  repackages the original cannot correct its colors.
- Left and Right jump, OK pauses, and Up and Down lead to the seek bar and the buttons for sound
  tracks and subtitles. Back hides controls before it closes the player. Exit closes the app.

## Limits

- One film at a time. A web app plays none before somebody has pressed OK in it. A page that loads its
  film earlier gets an error for it. A service of [the streaming list](../../streaming/apps) may play as
  soon as it is open, because somebody has opened it from Hub or a phone, and a page that shows nothing
  but its film is open, too. A Cast movie that waits behind the app ends when a film of the app begins.
- A film always fills the screen, whatever the size of its element. The picture processor adds
  the black bars.
- A page may replace the quality of what is still in the browser, and the film goes on without a gap.
  If it replaces something that the base has already, about the next second, the picture stands still
  until the next key frame, and the sound goes on.
- Only the normal speed. A page that asks for another one keeps playing at the normal one.
- The volume of a page is heard up to 0.4 s later. The TV's own volume acts at once.
- A film has the picture settings of the input behind the app, and the menu names that input.
- After a jump the film goes on at the exact place, but the pictures from the key frame before
  it have to be decoded first.
- No subtitles from inside the film. Those that the page draws itself work.
- No protected films. This is not planned.
- Interlaced films have not been tested.

## Checks

```sh
project_step.py python3 -BI web/movie/test.py
```

[test.py](test.py) builds the sinks for this computer, generates films, and plays them with
GStreamer's player into [a stand-in for the base](base.py). It covers every code, start, pause,
jumps, the end, a second film, changes of size and code, a source that is too slow, a track that
is shorter or has a gap, large pictures, sound with many channels, the volume of the page, a
base that refuses, and the pieces that FFmpeg cuts. On a busy computer set `LUMO_MOVIE_SPEED=0`,
or packets can be late. It opens no display, sound device or TV. WebKit itself, with a file and
with Media Source, only plays in the emulator and on the TV. The rules of the base's half are
tests in `base/src/media.rs`, `base/src/tv/film.rs`, `base/src/web/door.rs` and
`base/src/view/tests/films.rs`.
