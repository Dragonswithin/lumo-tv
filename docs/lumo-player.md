# Lumo Player

Lumo Player is an optional application for films, music, audiobooks and photos on home servers and USB drives.
The TV base draws its pages, handles the remote and owns the hardware
decoder. The app handles the library. It uses the shared [media
path](../line/src/cast/media.rs) and keeps library information out of
Hub. See the [client and tests](../player/README.md).

The reference TV uses [native Player for both Jellyfin and Immich](changes/player-install.md#two-signed-in-libraries).
Choose **Lumo Player** on the first Hub page. In Lumo Remote, open
**Shortcuts → Add shortcut → Installed apps** on the paired TV.
Tap **Lumo Player** to open it or **Pin** to keep it on the remote.
In the [newer Android source](phone-api.md#apps-on-the-shortcuts-page)
the grid also lists unpinned apps under **On this TV**.

## Choosing a source

The first screen uses the accounts saved on the TV. It opens without
contacting any server. Left and Right choose a card. Press OK to enter.
Choose any card marked **Set up** to add that server, even if you already
use another one. Go down to **Settings** to manage sign-ins. **USB Drive**
opens without signing in.

With Network on, press **Right** three times from Jellyfin to reach
**USB Drive**.

![Source picker with Jellyfin, Immich, Navidrome and USB Drive. Immich is selected](player-sources.png)

| Source | What opens |
| --- | --- |
| Jellyfin | Continue Watching, Continue Listening, Next Episodes and Recently Added when available, then your libraries. Movies and shows have poster rows. A show opens its seasons and episodes. Music albums have square covers, Play, Shuffle and individual tracks. |
| Immich | Recent Photos, Albums, Videos, Short Videos, Favorites, People and All Photos by Month. On This Day needs the local date. Short Videos includes clips with a known length of one minute or less. |
| Navidrome | Artists, albums, playlists and other music lists on a Subsonic server. |
| [USB Drive](#usb-drive) | Browse All Files, Videos, Photos or Music. Each choice keeps your folders. |

In Jellyfin, a mint bar on a cover shows how far you got when
the server knows both your position and the length. Continue Watching
and Continue Listening show the first title's time left. Open either
one to see the [individual titles](changes/player-install.md#progress-on-player-cards).

Use the arrows to move within a gallery. Up from the first row of a
server reaches **Search** and **Settings**. Search stays in that source.
Every library, folder, collection and album is one list, up to 5,000
entries, and Down held moves through it a screen at a time. Back from a
title returns to the same place. OK on a photo opens it at full size. Back returns to
the same tile. Player uses the [camera orientation](changes/player-install.md#camera-orientation-for-jpeg-photos)
in JPEG files for both the tile and the full-screen photo. A home video also offers **Play Without Sound** for
this viewing only. The volume setting stays where it was. This
may be the only option if Player recognizes a soundtrack it cannot
play. If the video cannot open, the reason stays on screen with
**Back** and **Try Again**.

Back from a source returns to the picker. If you leave a film by
switching inputs, choose the same source to return to its details.
If a server is asleep, choose Try Again, or press Back to use another one.
[Find Servers](changes/player-install.md#signing-in-from-the-sofa)
searches the network during Jellyfin setup. Down opens manual entry.

## USB Drive

1. Let the TV finish starting, then plug in a media drive. Remove it
   before restarting the TV. The [loader](board.md#if-ssh-is-lost)
   can act on files before Player runs. Keep update and restore
   packages on separate media.
2. Open **Lumo Player → USB Drive**. If you are on the empty screen,
   select **Check Again**. With Network off, USB is the only source.
   No account or internet connection is required.
3. Open **All Files** for all supported media or choose a media type.
   A filter stays in effect as you move down the folders. The TV reads
   one folder at a time. Up from the first row goes to **Check Again**.
4. Back retraces the folders. Return to the source picker to release the
   drive before removing it. For a different drive, choose USB again.
   Each scan has its own IDs. Leaving Player forgets the folder and
   playback position. No USB catalog is sent to a server or assistant.

![One exFAT volume with All Files, Videos, Photos, Music and Check Again](player-usb.png)

For large movies use **exFAT** on a separate media drive. Player
opened and jumped past the four GiB boundary in a test file on exFAT.
There is no need to reformat a readable drive. Player cannot read
APFS or HFS+ volumes. Keep the originals on that drive and use
Jellyfin or Immich if the files are available there.

The [drive reader](../base/src/player_link/volumes.rs) accepts FAT,
exFAT, NTFS and compatible, clean Linux ext volumes. It tries up to
12 partitions and offers up to four readable volumes. The TV needs
permission to read the files. Newer filesystem features may require
a newer reader. Lumo mounts the drive read-only, refuses devices and
links inside it, and runs nothing from it. Linux volumes needing
recovery are skipped. Even a read-only mount can otherwise
[replay a journal](https://www.kernel.org/doc/Documentation/filesystems/ext4.txt),
so the reader also disables replay.

Use a partitioned drive or format the whole drive as one volume.
The reference TV recognized a FAT32 volume and released it on Back.
On December 30, 2026 it also [played 4K films](#a-check-of-4k-on-the-tv) from it.

| Drive format | Opened in the ARM guest |
| --- | --- |
| [FAT12 and FAT16](changes/player-install.md#older-usb-formats) | JPEG |
| [FAT32](changes/player-install.md#usb-drive-as-a-source) | JPEG, PNG, MP4, [music](changes/player-install.md#music-files-on-usb) and [MOV](changes/player-install.md#camera-media-in-the-arm-guest-and-on-the-tv) |
| [exFAT](changes/player-install.md#media-on-an-exfat-drive-without-a-partition-table) | JPEG, MKV and a [WebM larger than four GiB](changes/player-install.md#a-movie-larger-than-four-gib-on-exfat) |
| [NTFS](changes/player-install.md#usb-drive-as-a-source) | JPEG |
| Clean [ext2, ext3](changes/player-install.md#older-usb-formats) and [ext4](changes/player-install.md#usb-drive-as-a-source) | JPEG on compatible volumes |

| Choice | What Player can open |
| --- | --- |
| Videos | MP4, M4V, [compatible MOV](changes/player-install.md#quicktime-files-from-a-camera), MKV and WebM with supported video. The title page checks the contents before Play and offers [matching subtitles](#subtitles-on-usb). There is no server to make an alternate copy. |
| Photos | JPEG and [PNG](changes/player-install.md#fitting-a-4k-png-from-usb) up to 10 MiB. For PNG use a non-interlaced file with 8 bits per channel, up to 4096 pixels on each side. OK opens a photo. Use the arrows or start a slideshow. |
| Music | MP3, FLAC and PCM WAV in mono or stereo at 8–96 kHz. Ogg Opus in mono or stereo (`.opus`, `.ogg`, `.oga`). AAC in M4A or ADTS (`.aac` or `.adts`). |

For MOV, use a self-contained file with H.264 or supported HEVC.
A camera can store a rotation instruction instead of upright frames.
Player turns JPEG photos. With the Web Engine installed, the TV also
turns [H.264 films](../player/README.md#films-filmed-upright) from a
phone. Other films on their side need an upright copy. When offered,
**Play Without Sound** plays just the video.

A film in 4K needs HEVC, up to 60 pictures per second, or VP9 with 8 bits,
up to 30. The TV decodes H.264 only up to 1920 × 1088, and the title page
says so. It names HDR10 and HLG when the HEVC picture itself says so. A copy
of a disc often has its main sound in TrueHD or DTS, which Player cannot
decode. It then takes AAC, Dolby Digital or Dolby Digital Plus in the same
language, never a track marked as commentary. Without any of these it offers
**Play Without Sound**. An MKV or WebM needs its index for jumps. Without one it plays from the
start and shows no length.

Folders come first. [Numbers in names](changes/player-install.md#numbered-files-and-folders)
keep their order in the queue, so Track 2 plays before Track 10.
Choose Music to keep the folders and show only songs. In a folder
with several songs, choose Play to start from the first song, Shuffle
for a different order or select the song to start with. The queue
includes songs from every page of this folder. Open a subfolder
to play its songs separately. In All Files, the icons distinguish
folders, music, pictures and videos even before a picture loads.

![Play and Shuffle above four songs in a folder](player-usb-album.png)

M4A needs a single supported AAC track. Apple Lossless and protected purchases
are unsupported. A file extension alone cannot identify a codec.

A folder can have up to 5,000 matching items among 20,000 entries.
Keep folders within 18 levels of the drive root. Hidden files,
system folders and unsupported files stay out of the list.

### Subtitles on USB

Keep a UTF-8 SubRip file in the same folder as the movie. For
`Day 1.mp4`, Player recognizes these names.

| File | Choice on the TV |
| --- | --- |
| `Day 1.srt` | SubRip |
| `Day 1.en.srt` | English |
| `Day 1.spa.sdh.srt` | Spanish, SDH |
| `Day 1.pt-BR.forced.srt` | Portuguese, BR Forced |

Open the movie, choose **Subtitles** and select a track. Select
**Play** or **Play Without Sound**. To switch while watching, press
Up or Down, then choose **Subtitles**. Select **Off** to clear
the text. The labels **SDH**, **CC** and **Forced** help you tell
files apart. Player leaves the choice to you.

Use a name that matches the part before the movie extension. Capital letters
can differ for ordinary English letters when only one name matches.
When both `Trip.mp4` and `Trip.en.mp4` exist, `Trip.en.srt`
belongs to `Trip.en.mp4`. SubRip files stay out of the folder list.
Player lists up to 96 tracks per movie from the first 5,000 SubRip
files of up to 1 MiB each in the folder. The TV shows up to three
lines of text and identifies languages its fonts cannot display.

## Native Jellyfin on the M60-D1

On December 29 the TV ran `c10389d46862` with the same Player
as [the separate install](changes/player-install.md#installing-base-and-player-separately).
Home → Apps → Lumo Player opened the client. The paired remote
entered the address of a temporary Jellyfin 12.4 server. A local
camera check read Quick Connect on the TV. Only the generated
library's new viewer signed in. Access for assistants stayed off.

Search found one film. With the English subtitle track selected,
Jellyfin reported Direct Play for a 24-second silent H.264 Matroska
film at 960×540 and 24 fps. The server recorded completion. The
TV counted 576 pictures shown and none left out. The title page
returned. Back restored the same search result, then Search.

The film carried the same half-second counter on both sides.
A 30 fps camera recording sampled at 10 Hz gave 234 readable
pairs. Both sides agreed on every pair, advancing through marks
1 to 47 in order. Mark 0 and the subtitle text could not be
confirmed in this recording. The shot verifies motion to the
last interval. It cannot establish that every frame was visible.

The memory guard count rose from zero to one during the visit
and stayed there on HDMI-5. There was no matching kernel message.
When the event occurred and what caused it remain unknown.

In a second Jellyfin visit the server reported Pause at
4.783 s, a forward jump to 14.783 s and a reverse jump to
4.783 s. Both jumps stayed paused. The next pause reached
7.494 s. The test expected Resume to be highlighted automatically
and stopped. It did not verify a return to this Jellyfin title.

### Resume with the test server

The [stand-in](../player/README.md#the-stand-in-server) used a
24-second version of First Light and a silent stereo track.
The real TV returned from the film with Play from Beginning
selected. Up reached Resume. Back restored the result, Search,
then Apps. A fresh visit opened Continue Watching. The saved
position was 7.342 s. The first advancing report was 7.422 s.
Paused jumps went from 9.027 s to 19.027 s and back. The film
finished and returned to the same row. The guard stayed at one.

A [later guest check](changes/player-install.md#resume-on-return-to-a-title)
found Resume selected automatically and one OK continued the film.
This change still awaits a physical check.

The initial pause report was 7.210 s, 132 ms behind the saved
position. With the [pause correction](changes/player-install.md#the-final-paused-position)
on `bea61c6d1fd9`, the final paused time and saved position
both read 7.334 s. These trials measured TV controls and server reports
without a camera. It leaves visible captions, sound and resume
with the real server open.

The test viewer was signed out through Settings, including once
with the test server already offline. The local login was absent.
HDMI-5 returned at 1080p120 SDR with low latency on and the same
sound settings. Test recordings were analyzed locally and deleted.

### Matroska timing on the TV

On `2f4561eaaa97` the native app opened two 12-second Matroska
files from the [test server](#resume-with-the-test-server). Both
used 960×540 H.264 with three reference pictures, one keyframe a
second and a silent AAC track. Both had a picture every 40 ms.
The encoder's sequence timing was removed from every header.
All 300 decoded pictures in each file matched the original on the
host. Only the Matroska frame duration disagreed in the second
case. The server still described both as 25 fps.

| Default duration | First rate reported by the TV | Counted as shown | Media clock waits |
| --- | ---: | ---: | --- |
| 40,000,000 ns (25 fps) | 25 | 300/300 | 11 ms at 78 ms |
| 41,666,667 ns (24 fps) | 60 | 300/300 | 355 ms at zero, 11 ms at 26 ms |

The different opening rates show that Base used the file declaration
together with the timestamps. On disagreement it kept the higher
decoder limit. The second film still ran for about twelve seconds.
Neither total proves the cadence on the panel. There was one guard
read during the first start and no TV polling during the second film.
The first was also the first film after a restart. The difference in
startup waits cannot be assigned to the file declaration alone.

The guard stayed at zero through selection and the early read,
before the server reported playback. It reached one by the end of
the first film and stayed there. No corresponding warning was logged.
Both films returned to the same search result. Both sign-outs reached
the server, the local account was gone and HDMI-5 and sound settings
were restored. A correctly declared 24 fps file, MP4 and a panel
check remain open.

## The order of films and shows

A library of films or shows on Jellyfin has a button above its posters
that says the order, such as **Sort: Name, A to Z**. Press Up from the
first row and OK. Choose Name, Date Added, Release Date (for a show, when
it was first on air), Latest Episode (shows only), Community Rating or
Last Played, then OK. Names begin with A to Z, the others with the newest
or highest first. The page shows the direction beside the chosen order,
and OK on that order turns it around. Back leaves without a change. The server does the sorting, and the TV keeps
the choice for each library.

## Mixed libraries

Player reads at most 5,000 server entries from a folder, in groups
of up to 256. An earlier version stopped on the first page with no
new playable rows. With a group of photos before the films, that left
an empty folder. The [reader](../player/src/jellyfin/listing.rs) now
uses the server position to keep looking, for up to 1,024 entries in a
row that it cannot show. It skips duplicates and rejects an incorrect
position. When the server omits the position, repeating the same page
of IDs ends the search.

### Large music libraries

On a real library, Albums and Artists both ended at 5,000 entries.
Albums took 5.63 s to open and 5.65 s again on the way back from one
album. Songs ended at the 8 s limit of a call.

With more than 2,048 artists or albums, the page now has a row for each
[letter](../player/src/jellyfin/letters.rs) and reads only the chosen
one. Digits and signs come first. Names that Jellyfin cannot write in
Latin letters are under Other, a row which appears when there are some.
A smaller library opens as before.

Jellyfin cannot select songs by letter, because the name that it
compares starts with the track number. With more than 2,048 songs, the
row is called Random Songs. It says how many there are and opens 56 of
them, others each time. Artists, Albums and Search reach every song.
Up to 2,048 songs are now in the order of their titles. Before, the
first track of each album came first, then each second track.

Folders of films keep the limit of 5,000 entries.

These numbers are from a disposable Jellyfin 12.4 without a network, on a
computer, whose database had 12,000 albums and 60,000 songs added to it:

| Page | Time | Entries |
| --- | ---: | --- |
| Music | 180 ms | Artists, Albums, Random Songs |
| Albums | 158 ms | 27 rows |
| One letter | 73 to 170 ms | 461 or 462 albums |
| All letters together | | 12,001 of 12,001 albums, none twice |
| Random Songs | 467 ms, then 415 ms | 56 of 60,001 |

In a second library, 42 albums and 39 artists had names with accents,
signs and ten alphabets. Each was at one letter. The TV has not run this
yet.

In a host check with a limit of 769 entries, Player read offsets
0, 256, 512 and 768. It found 257 distinct movies after skipping the
photos and a duplicate page. The time limit still applies to the
whole request. A very large library can exceed either limit.

## Evidence on December 28, 2026

The [Jellyfin client](../player/src/jellyfin.rs) ran against a disposable
Jellyfin 12.4 server on the development computer. Quick Connect, folders,
search, titles, a separate subtitle, reading the end of a Matroska file,
resume at 4.5 seconds, a stream from MP4 and sign-out worked. For the
second film the server returned 146 unchanged HEVC packets beginning
at the preceding keyframe. The synthetic library also covers shows,
seasons, episodes, paged results and losing authorization.

The [process check](../lab/player_service.py) also closed the
retained visit during a paused film. Jellyfin saved exactly 4.5
seconds and a fresh Player process reopened under the same viewer
with Continue Watching and Resume. Sign-out cleared the login.
These are tests with generated silent films and a synthetic display
clock. A further run of `make check-player-hub` used actual
Hub and Player processes, Base handling the keys and phone text,
and a new viewer in the lab. After a subtitle and Pause at 4.5 s,
Back returned to the title and then its search result. Reopening
Player from Apps resumed at exactly 4.5 s on a fresh connection.

### ARM package in the closed guest

First install the supporting Base `8502ccf43878` over
`a6404f418535`. Home → Apps still worked with Player absent.
The first separate Player build opened the code screen but
could not save the login after the virtual viewer approved it.
The worker now opens, renames and deletes files relative to its
locked folder. It keeps its own user and had a 64 MiB address limit then.

On `51afe5d990e8`, the virtual remote chose the lab Jellyfin
server, signed in, searched for Fog, selected a subtitle track
and played the ten-second silent Matroska film. This run used
the guest media clock. At Pause the app and server both reported
2.095 seconds, with zero reported drops up to that point. The
process used at most 6,220 KiB of virtual memory by that reading.
Back restored the title and the search result. Turning Player
off and on started a fresh process. Continue Watching was present.
The first advancing reading after Resume was 2.262 seconds. The
server recorded completion, Back restored the search result
and Sign Out removed the login.

The ordinary updater outside Player restored the supporting
Base. Home → Apps worked and Player was gone. The separate Base
undo returned to the installed control. Both retained the SSH
and virtual phone identities and the selected HDMI input.
Each guest used a disposable login key, which changes the
archive version. The file checks compare the programs themselves.

The next guest used the version 2 socket and the more selective
timing hint below. From `a6404f418535` the update pairs separately
changed the starter, Base and then Player. The general screen read
hid the server address, search text, result ID and film title.
A disposable Jellyfin account started a silent film. The first
sample above one second was 1,192 ms with zero reported drops.
The guest left Player signed in. Keeping the inverse with explicit
removal cleared the login and left Hub usable. Reversing Base and
the starter restored all eleven original programs and libraries,
the phone pairing, login and HDMI-5. The reference card was unchanged.

Both trials were confined to the guest. Check [mixed-rate
AVC](issues.md) on the panel before advertising smooth playback.
See [the later TV check](#native-jellyfin-on-the-m60-d1) for
physical playback. Sound and the behavior of an actual library
after an update remain unverified. Keep
Hub viewing history private until the owner opts in.

### Untimed films

Changing from a 48 or 50 Hz line to 60 Hz cost three or six
pictures in the guest. Even several seconds at 24 fps cannot
predict a later segment in an adaptive playlist. The earlier
60 Hz fallback avoided those switches for untimed AVC, at
the cost of uneven motion in the slow sections.

Version 2 of the private Player socket carries a 24 or 25 fps
hint with the first dimensions of a directly opened AVC file.
Use the Matroska default frame duration or a steady MP4 picture
interval. For MP4, require both a constant decode step and exactly
one picture at every presentation time after applying the composition
offsets. Reordering is fine. A duplicate time, skipped slot or uneven
step leaves the rate unspecified. This check uses at most 187,500
temporary bytes at the 1,500,000-sample limit and needs no bit set
for a track without changing offsets. Base checks the presentation
timestamps independently. The AVC sequence clock
takes precedence. A seek starts a fresh check. Cast, Web and
server streams have no such hint. On untimed AVC they use
the measured opening and raise the limit for a faster section.
A conflicting file declaration still selects the decoder ceiling.
[Physical Cast results](changes/movie-completion.md#following-faster-sections-on-83b97f471aa0)
show the cost of a switch. A flat 24 or 25 fps test film kept
its even line. The [Player trial on the TV](#matroska-timing-on-the-tv)
checked a match and a conflict. Check panel motion separately.

Install matching Base and Player versions. A version 1 pair
can be restored together. A version 1 client cannot send a
version 2 file hint.

## Matching the Player update

The reference TV has used version 3 since [the matched update](changes/player-install.md#back-while-a-code-is-pending).
It adds photo rows and starts a film from a chapter list. An older Base
can show the chapter names but cannot start the film there. Both
archive readers use the actual socket name to check that Base and
Player agree. Matched older versions still work.

On the [reference TV](changes/player-install.md#chapters-and-hdmi-on-the-tv),
choosing a chapter during playback preserved Pause. After changing
inputs and coming back, Resume requested that chapter's exact start.

Use the [combined build](../player/README.md#owner-updates) to change
versions. It includes the starter so that removal can clear sign-ins
for every supported server. The reference update changed both installer
programs in the same restart.

## Music in development

On the reference TV, [Jellyfin browsing](changes/player-install.md#browsing-and-playing-from-a-signed-in-jellyfin-library)
reached the songs of an album and Back restored the cover. Large
libraries can hit the 5,000-item limit or time out. Listening and
[audiobooks](../player/README.md#audiobooks) still need a TV check.
In [the lab](../player/README.md#songs-in-a-row) an album arrives
as one stream without a gap between its songs. Base draws the [screen of a song](../base/src/view/hub/song.rs)
itself, with no picture in the stream. The picture processor carries that
screen as it carries every page, so the time after which the TV turns off
without a picture should not run. That follows from the source and a test
with the same report. On the TV, check these with a silent file first:
the sound path without a picture, the change of input, an hour of music
with the automatic turn-off at its default, and the border of two songs.

Install Base and Player together. An older Base expects playback only
from the page of a title. In the [ARM guest](changes/player-install.md#interrupted-films-albums-and-audiobooks),
Back returned to Play after an album started there. After starting a
book, Back selected the new Resume row. OK resumed chapter two.
An explicit choice of a chapter stays on that row.

## A music server in development

[Navidrome](../player/README.md#a-music-server) works in the lab, alone
and beside Jellyfin, and has not been on the TV. It uses the same way
to the loudspeaker as the music of Jellyfin, so check that one first. Then
check these: typing the three texts with Lumo Remote, a song at 96 kHz,
a song with six channels, and the border between two songs with
different rates. The emulator has decoded 96 kHz, the TV has not.

Install Base, Player and the starter together. An older starter does not
know the file of this sign-in and refuses to remove Player.

## A photo server in development

[Immich](../player/README.md#a-photo-server) opened a [real photo on
the TV](changes/player-install.md#two-signed-in-libraries) with both
accounts saved. [On the source picker](changes/player-install.md#source-selection-with-two-real-servers),
both servers opened on the first try. A later
[home video on the TV](changes/player-install.md#one-home-video-through-the-last-picture)
reached the final picture with sound excluded. Other clips were
refused before playback. [Three title checks](changes/player-install.md#returning-to-three-previously-refused-titles)
confirmed one timing improvement and two remaining failures.
In a [larger sample](changes/player-install.md#checking-thirty-home-videos)
the most frequent limits were H.264 width and rotation. Since then the
TV can [turn H.264 films](../player/README.md#films-filmed-upright)
itself. For the best chance of playback, use H.264 video up to 1920
pixels wide and 1088 pixels high.
Photos use the 1080p graphics layer in
Base. Videos use the same file readers as Jellyfin for MP4,
[Matroska and WebM](changes/player-install.md#home-videos-in-other-containers).
Further checks on the TV include

* how long a photo takes after OK and after an arrow. The processor of
  the TV has to unpack a JPEG of about three million points. The ARM build took 0.11 s for a noisy one of 650 KB, but
  under QEMU on a PC and on three cores,
* the memory of Base with three photos of the whole screen, about 20 MB, and
  that of Player while it unpacks one,
* a slide show of more than ten minutes over an input without a picture,
* whether the words are easy to read over a bright photo,
* a video from a phone and one that Immich has converted. In a copy of Immich the
  key pictures can be ten seconds apart, so a jump can take longer than in a film.

Install Base, Player and the starter together. An older Base takes the row of
a photo for an action and says to open the page again. An older starter does
not know the file of this sign-in and refuses to remove Player.

## Posters in development

[Posters and covers](../player/README.md#posters-and-covers) use the same
pictures on gallery and title pages. Base asks for the selected item
first, followed by other visible thumbnails. The largest grid shows 12
album covers. A title or track list has one larger picture beside it.
Check how long the focused picture takes and the cost of a held key.

## Direct MP4 in development

The [MP4 reader](../player/README.md#reading-mp4) sends packets through
the same decoder checks as Matroska. For each silent ten-second file
at 320 × 180 and 24 fps, decoding the outgoing messages on a computer
matched the source picture by picture. H.264 and HEVC both matched
240 from the start, 48 from the keyframe before 8.3 seconds, then
144 from the keyframe before 4.5 seconds. That includes all 96 frames
of the first four seconds and the final image. The file remained
open through both seeks. [Using the sample durations](changes/player-install.md#the-last-picture-in-an-mp4)
changed each MP4 end message from 9,999,999 to 10,000,000 microseconds.
It also kept a still image on the timeline for nearly two more
seconds in a variable-rate test. On [a seek into that image](changes/player-install.md#seeking-inside-the-last-image)
the sender makes it available at the target time.
Matroska retained the previous
result of 9,999,666 microseconds for the ten-second test.

Two silent 1280 × 720 AVC files relied on MP4 timing alone.
Player sent the matching 24 and 25 fps declarations, even with
reordered pictures and a jump in each direction. Panel timing
is unverified.

A fresh Jellyfin 12.4 server sent the HEVC file directly. A request at
4.5 seconds delivered 146 packets beginning at the four-second key
picture. Seeking ahead to 8.3 seconds delivered 50 packets from eight
seconds. Returning to zero delivered all 240. The bytes and timestamps
matched the originals and the server retained the pause at 4.5 seconds.
A second copy had an extra media region. It came back in Matroska
from the four-second key with the same 146 HEVC packets, within 1 ms.
The two test files were silent. This check uses the native Player
client and has no effect on the separate Cast HLS stall.

### What is playing now

Press Info during a film. For six seconds a panel says what the TV really gets,
such as **4K HDR10** or **1080p SDR**. The line below has the picture format, the
frames per second, the sound, and whether the film plays as it is or is converted
by the server. The film goes on meanwhile. Info or Back hides the panel.

Player reads this from the picture and the sound that it sends to the decoder, not
from what the library says about the file. So a 4K film that the server makes
smaller says 1080p SDR here. Something that Player does not know is left out, such
as the frames per second of a film from a phone that change all the time.

### When the server makes a new picture

The TV decodes H.264 only up to 1920 × 1088, and some formats such as AV1 not
at all. Jellyfin then makes a new picture while the film plays. The title page
then says what arrives, such as **4K · Converted by the server**, or
**Converted to 1080p** once the server could not do it in 4K. A line such as
**4K HDR10 · Plays as it is** or **4K · The server converts the sound** means
that the picture stays as it is.

Player asks for up to 3840 × 2160 in HEVC. If the server has no encoder for it
or is too slow, the film goes on in 1080p. A new picture is SDR. Jellyfin has an
option to allow HEVC, which is off in a new server. Version 12.4 makes HEVC for
Player all the same. Most servers need a graphics chip to do this in time.

### A check of 4K on the TV

`python3 lab/uhd_films.py /var/tmp/FOLDER` makes [eight films](../lab/uhd_films.py).
Each picture shows its own number. Play each film once from its beginning to its end
without a key. The last `lumo: media:` line of a film in the log of the TV then has
the counts. **Shown** should be all pictures, or one or two fewer, with **0 left out**
and no line that says the clock waits.

Once per second two plates beside the number flash and a click sounds. They belong
together in the file, so any distance between them comes from the TV or from what is
connected to it. The soft notes below the click are one per speaker and never stop.

| Film | On the title page | Sound | Pictures | Look at |
| --- | --- | --- | --- | --- |
| 1, HEVC SDR, 24/s, 25 Mbit/s | 4K · Plays as it is | AAC stereo | 720 | An even bar. It is the control for the others |
| 2, HEVC HDR10 in MP4, 24/s, 40 Mbit/s | 4K HDR10 · Plays as it is | E-AC-3 5.1 | 720 | The TV reports HDR10. The patches for 400 and 1000 cd/m² differ |
| 3, HEVC HDR10, 60/s, 60 Mbit/s | 4K HDR10 · Plays as it is | AC-3 5.1 | 1440 | The hardest one for the decoder |
| 4, HEVC HLG, 50/s, 40 Mbit/s | 4K HLG · Plays as it is | DTS, then E-AC-3 5.1 | 1200 | The TV reports HLG. There is sound, from the second track |
| 5, HEVC HDR10, 24/s, 80 Mbit/s | 4K HDR10 · Plays as it is | TrueHD, then AC-3 5.1 | 960 | The same. Then once more with a pause of ten seconds and two jumps, without a count |
| 6, VP9 SDR, 30/s, 38 Mbit/s | 4K · Plays as it is | AAC stereo | 720 | An even bar and right greys |
| 7, H.264, 24/s, 43 Mbit/s | From USB "The TV's video chip can't play H.264 in 4K. Use an HEVC copy." From a server 4K · Converted by the server | AAC stereo | 720 from a server | Whether the server keeps up, or the film goes on in 1080p |
| 8, the pictures of film 1 | 4K · Picture only | Only DTS | 720 | From USB there is only **Play Without Sound**, which says why |

From a server the log also has [one line](../player/README.md#high-bitrate) with the
cipher and the rate of the connection.

In a closed guest films 2, 3 and 5 played from USB to their end, without any sound
track and shortened to 12 and 8 seconds except for the last. Film 7 was refused with
its sentence. Film 5 first
stopped two seconds after Pause, because Base took the full queue for a stuck decoder.
With that corrected it went on after nine seconds, jumped, paused again and ended. Player
used at most 64 of its 128 MiB. The virtual decoder is slower than such films play and
left out pictures, so only the TV can say whether they are smooth.

**On the TV, December 30, 2026,** with `39fe327d0157`, from a FAT32 stick, each film once:

| Film | Shown of all | Left out | The TV reported |
| --- | --- | --- | --- |
| 1 | 719 of 720 | 0 | 4K |
| 2 | 720 of 720 | 0 | 4K 24 HDR10 |
| 3 | 1440 of 1440 | 0 | 4K 60 HDR10 |
| 4 | 1200 of 1200 | 0 | 4K 50 HLG, sound from the second track |
| 5 | 960 of 960 | 0 | 4K 24 HDR10, sound from the second track |
| 6 | 720 of 720 | 0 | 4K |

The clock never waited in these runs. Film 5 then went on after a pause of ten seconds and after a
jump in each direction, with one wait of 9 ms. Films 7 and 8 opened their pages without Play. The TV
had 428 MB free during film 5. The owner watched: smooth and good, with click and flash at the same
moment. Sound went to a soundbar over the optical output. A film in 4K from a server, its conversion
and the menu over a 4K film haven't been measured on the TV.

### The high-bitrate title through Jellyfin

A separate isolated server test copied the video track from the same
[67 Mbps test title](changes/cast-streaming.md) into a silent MP4,
without re-encoding. HEVC Main 10, 3840 × 2160, 24 fps, 40 seconds.
With the development client's address space capped at 64 MiB, the
first picture message was available after 397 ms. Reading all
337,254,009 bytes of picture messages took 1.103 s in all. The gap
between messages after the first was 2.34 ms at the 95th percentile
and at most 6.08 ms. Peak address space was 12,688 KiB. End was
39,999,999 microseconds.

The host client read as quickly as possible over a local connection.
These times exclude decoding, playback and the display clock. A
separate FFmpeg decode matched the source hashes for all 960 images,
including the first 96. The 960 presentation times matched ffprobe
within one microsecond. The TV, a home network and Cast's HLS
receiver still need independent measurements.

## Using Player in development

* On a compatible build turn on Networking, Lumo Hub and Lumo
  Player in System. Open Home → Lumo Player. A Hub or
  app lock applies before the server page opens.
* Choose Jellyfin to set it up. [Find Servers](../player/README.md#finding-a-server) has first focus there.
  OK starts the local search. Down opens the manual route. A failed
  connection leaves the address available to edit during this visit.
  [Last Search](changes/player-install.md#returning-to-the-last-server-search)
  reopens any results from this visit without searching again.
  Choose a server, then confirm the six-digit Quick Connect code in
  a signed-in Jellyfin client. Only Player keeps the server credential.
  Music Server in Settings signs in to Navidrome with a name and
  password. Photo Server signs in to Immich with an email address and
  password. Both work beside Jellyfin or without it.
* [Choose a source](#choosing-a-source) before browsing. A title
  shows the year or episode, length and planned
  conversion. An episode leads to the next one, and a film in several
  files to its other parts. Offer resume, start from the beginning, sound and
  subtitles. Keep the focused row when returning.
* Read compatible original Matroska and MP4 files in ranges.
  [VP9 in Matroska and WebM](changes/player-install.md#original-vp9-in-player),
  and VP9 in MP4
  can keep its original pictures for supported 8-bit SDR titles.
  Ask Jellyfin to repackage other containers, convert unsupported tracks and supply text
  subtitles. Let it draw the subtitles of a disc into the picture, but only
  after somebody has chosen them, because the picture loses HDR. Check the actual video headers before sending pictures
  to the base. A [high reference count](changes/player-install.md#choosing-the-jellyfin-picture-before-requesting-it)
  can rule out an AVC edition at listing time. A low count cannot
  prove it will play.
  For [Dolby Vision profile 5](changes/player-install.md#dolby-vision-through-jellyfin)
  prefer a compatible edition. Otherwise the native client asks Jellyfin
  for a new picture. An invalid Dolby Vision listing without
  a profile or compatible base receives the same treatment.
  [A new picture](#when-the-server-makes-a-new-picture) needs server support.
  If the first packets show profile 5 in a file listed as SDR,
  try [one matching version](changes/player-install.md#reopening-a-compatible-version)
  with the same runtime and track choices. Continue Watching
  prefers the playable version with the saved position.
* Leave details visible during startup. After 150 ms show “Opening…”.
  Back can cancel. Reveal the picture after about 50 ms of progress
  on the display or a confirmed paused picture. Check this transition
  with a camera. Preserve the page while a movie ends or fails.
* OK or Play/Pause toggles pause. While Skip Intro, Skip Recap or Skip
  Credits is on the screen, OK jumps over that part instead. Left, Right, Rewind and Forward
  jump by ten seconds. Show the requested position immediately,
  gathering more jumps while waiting for acknowledgement. Info
  reveals the bar and [what is playing](#what-is-playing-now) for six seconds, and
  never says anything to the film. While that is there, Info or Back only hides it. Up and Down open the chapters, sound and
  subtitles. Back or Stop
  ends the film and returns to details. Exit leaves Player. The
  volume buttons still control the TV.
* Place up to three lines of subtitles above the bar. Hide the bar
  four seconds after the last key unless paused or buffering.
  Report progress every ten seconds, on pause, seek and stop.
* A music library has artists, albums and songs. An album, a playlist
  and the songs of an artist begin with Play and Shuffle. OK on a song
  plays it and all after it. The screen shows the song, the artist, the
  album, the time and what comes next, and it stays on. Left and Right
  change the song, Rewind and Forward jump by ten seconds, and Up and
  Down open the list of songs. Nothing plays behind another page.
* An audiobook opens on Resume, Play from Beginning and its chapters.
  OK on a chapter plays from its beginning. The screen is the one of a
  song, but Left and Right skip ten seconds, and Up and Down open the
  chapters. A book that somebody has begun is under Continue Listening
  on the first page.
* Selecting another input or losing the visit ends playback.
  Reopen Player through Apps after the normal lock checks. For four
  hours choosing the same source can reopen a film's page with
  Resume selected. Back leads to that source. Switching the TV off forgets the film.
  Its place stays on the server. Keeping the picture itself paused
  across input changes is still planned.

## Interfaces and installation

The [visit protocol](../line/src/player.rs) identifies each visit and
its pages. The [library](../player/src/library.rs) owns the selected
account. A failed call produces a short local message. Network calls
run away from the screen loop. Keep secrets out of Hub, Base, logs,
command arguments and assistant replies. A connection to the media
socket requires the Player user and a current visit.

### Library Access for phones

In **Player → Settings → Library Access**, each paired controller starts
with access off. This includes Home Assistant and command-line remotes.
Choose a row on the TV to allow or revoke browsing for that pairing.
Use the arrow keys and OK. Lumo Remote works over Wi-Fi or Bluetooth.
Pairing the same device again starts with access off.

When a phone asks, **Not Now** is selected. Wait 700 ms after the question
appears, then press a key. Held keys, the touchpad and assistant commands
cannot answer the question.
After 30 seconds the question closes without granting access. After two
explicit refusals, use Settings to turn access on. During playback the TV
shows a short notice and leaves the video running. The existing playback
controls work independently of this choice.

With access on, browse an open Player library from the phone. Covers
load over Wi-Fi. Choosing a song keeps the rest of the queue. To replace
something playing or paused, confirm on the phone. The TV first checks
that the new item is still available, then stops the old one and saves
its position as Back does. If the new item fails to open, the TV shows
the error and stays stopped. Revoking access ends browsing and leaves
anything already playing alone.

### Assistant Access

Open **Player → Settings → Assistant Access** after signing in.
A new installation starts with **Off**. Choose **Library** to let
a local assistant read titles and viewing progress on signed-in
servers. **Playback** also allows playback changes after you review
and confirm a plan. Each plan needs the same visit and a readback.
No assistant command signs in, signs out or removes content.

Your choice stays on this TV across visits, standby and updates.
Choose **Off** to disconnect all assistants and keep access off.
Closing Player ends all connections and plans. A new connection
requires an open, signed-in Player visit with Network on. USB browsing
stays private. If Player cannot read the choice it shows a notice and
leaves access off. The [stdio assistant](../player/README.md#assistant-setup)
starts with an offline sample.

### Installation and removal

The [owner-only package](../player/README.md#owner-updates)
installs the client separately from the base. Turning Player off
stops the service and keeps the sign-in. Use Player → Settings →
Sign Out to end the server session. [Confirmed removal](alone.md#removing-lumo-player)
also clears the saved sign-ins and Assistant Access choice on the TV,
even when the server is offline.
The TV retains its app lock. Factory reset includes the client
folder.

**Local discovery.** Player binds a temporary UDP port and asks on
port 7359. The [TV firewall](../net/src/firewall.rs) accepts replies
from home networks to the port assigned by the kernel. It needs no
new listening exception. The [isolated search](changes/player-install.md#signing-in-from-the-sofa)
verified that Jellyfin answered there. Discovery on the owner's network
remains unverified.

Player shares the Hub input with Web apps. Only the private
Player connection on that input receives the Player loss message.
A new Web sink can request its [own pair of counts](../web/movie/README.md#picture-counts).
Player status
shows an unknown count until the first measurement. Totals exclude
preroll after a jump. They cannot establish what the panel showed.

## Later work

Measure navigation on a large library on the reference TV, including
the wait for artwork. Keep focus and movement at one refresh per step. Add the other
[planned servers](roadmap.md#lumo-player) individually. Show the
subtitles of a disc over the original picture, without a conversion.

The reference TV uses native Player for Jellyfin and Immich. Earlier
Web Engine trials have separate playback results.
