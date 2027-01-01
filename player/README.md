# Lumo Player

Films, music, audiobooks and photos from a home server or [USB drive](../docs/lumo-player.md#usb-drive), drawn by Lumo TV. Jellyfin has the first three.
[Navidrome](#a-music-server) can add its music and [Immich](#a-photo-server) its photos, and each of
them can also be the only server. The client, pages and playback
process work in the isolated server lab. The reference TV now has
the [optional app](../docs/changes/player-install.md#installing-base-and-player-separately)
for both Jellyfin and Immich. See the [integration plan](../docs/lumo-player.md).

## What is there

| File | For |
| --- | --- |
| [`line/src/player.rs`](../line/src/player.rs) | The words between the player and the base: pages of a visit, orders for the film, song or chapter, how it goes, subtitles. |
| [`src/library.rs`](src/library.rs) | The one interface to a server: account, lists, details, a film as a file or a stream, a song as a stream, and reports about them. Pages, playback and assistants know nothing else. |
| [`src/sample.rs`](src/sample.rs) | A library without a server, with one of everything that a page has to cope with. |
| [`tests/support/server.rs`](tests/support/server.rs) | A stand-in for Jellyfin with the titles of the sample. |
| [Jellyfin](src/jellyfin.rs) | Quick Connect, libraries, series, artists and albums, search, subtitles, choice of file or running stream, and progress. |
| [Music server](src/subsonic.rs) | The sign-in, lists, covers and songs of Navidrome or another server with the Subsonic protocol. |
| [Photo server](src/immich.rs) | The sign-in, albums, people, months, pictures and videos of Immich. [JPEG](src/jpeg.rs) reads them in the size of the screen. |
| [USB](src/usb.rs) | Removable volumes for this visit. [Base](../base/src/player_link/volumes.rs) mounts them read-only on request. [Player](src/usb/files.rs) keeps one folder and its ancestors. |
| [Music files](src/audio.rs) | MP3, FLAC, WAV, [Ogg Opus](src/audio/opus.rs) and [AAC in M4A](src/mp4/song.rs). Files open only when the queue needs them. |
| [Home videos](src/video.rs) | The same checked local file readers for USB and Immich. |
| [Servers](src/servers.rs) | Separate homes and search on the TV. Explicit whole-library reads for an authorized local assistant. |
| [Sign-ins](src/logins.rs) | The private file that each server has, and when a program may open it. |
| [Playback](src/playback.rs) | What a film and music have in common for the transport. [Controller](src/controller.rs) is the film, and [Music](src/music.rs) the songs and chapters. |
| [Books](src/library/books.rs) | The chapters of an audiobook and the one place in it, made from what a server knows about its files. |
| [Posters](src/service/easel.rs) | Fetches one picture at a time beside everything else and carries it to the base. [PNG](src/png.rs) unpacks it. |
| [Search](src/library/search.rs) | The order of what a server has found. |
| [Words](src/words.rs) and [subtitles](src/subtitles.rs) | Short titles, honest format descriptions and up to three lines of timed SubRip text. |

## The rules between the parts

- The base draws and knows the keys. The player never hears a key, only an order such as `pause`.
- A row of a page opens a film or starts a song. Sound and subtitles are a page, too.
- The connection of a visit is the visit. When it ends, the film ends, and the server hears where that was.
- A library tells facts, and the pages make the words. A failure is a sentence of ours, never one of the server.
- Each call of a library may take 8 seconds. So its thread belongs to nobody who draws or feeds a film.
- The key of the server stays with the player, in a folder that only its user can read.

## The stand-in server

A guest of the emulator has no network, so its server has to run inside:

```
cargo run --example server -- FOLDER [ADDRESS]
```

It answers at `127.0.0.1:8096` for every request of the plan: the code (confirmed at the fourth look), libraries,
continue watching, next episodes, search, details, the form of a film, files in ranges, subtitles and reports. What a
client gets has to equal [`Sample`](src/sample.rs), which is the best test for one. It does not answer the broadcast.

`FOLDER/ID.mkv` is the file of a film, and `FOLDER/ID-60.mkv` is what the server makes from it, from second 60 on.
"Night Flight" has DTS and needs that. `/lab/reports` lists what the client has said about its films.

It is no proof for the real server. [The lab](../lab/jellyfin.py) has one.

## Checks

`make test-player` checks format, lints and tests on this computer. The words of `line` belong to `make test-base`.

Run `make check-player-server` with the archives from
`make fetch-jellyfin`. The test gives a fresh Jellyfin instance two
silent synthetic videos and an ordinary viewer. It uses a separate
network namespace, with no access to the home network or media.
The same Player client signs in through Quick Connect, navigates,
reads an external subtitle, seeks in the original file, reports a
pause and stop, checks the saved position on the title and welcome
page, requests another film as a running stream and signs out.

`make check-player-library` adds what a household has besides films:
home videos behind 300 photos, a music video, a folder for everything,
a music library, a show, a film in two files, a collection and
a playlist.
An `.m4v` file plays directly, as an `.mp4` file does. For Jellyfin,
Player asks the server to put a QuickTime `.mov` file in another
container. The local [camera file reader](../docs/changes/player-install.md#quicktime-files-from-a-camera)
is reserved for USB and Immich.
Jellyfin names the type of a video after its library, `Movie`, `Video`
or `MusicVideo`, and Player shows all three. It leaves out photos,
books to read, and libraries with nothing else.
A collection and a playlist keep the order that they have on the server.
A search finds these, too, and episodes. [Search](src/library/search.rs)
puts an exact name first, then films, shows and lists, and songs last. It
leaves out the episodes of a show that is found itself, because files
without a title have the name of the show in their own.
The check also reads SubRip, WebVTT and ASS files and a subtitle inside
the film. Names of signs such as `&amp;` become the sign.

One film has the subtitles of a Blu-ray disc, a DVD and a broadcast.
They are pictures, and the file says that the first ones are on. Without
a choice in the request, the server would draw them into the film and
convert it. Player says that it wants none, and the original plays. If
somebody chooses them, the film opens again at the same place with
converted pictures. The check decodes these and looks for a white box
from 1 to 3 s, also after a start at 2 s. Turning them off gives the
original back.

The title page of an episode leads to the next one, also into the next
season. The check follows a show from its first to its last episode.
Player does not start the next one by itself.

The server lists a film in several files once and plays its first file.
The title page has a row for each part after the one that it shows. Each
part keeps its own place. Player does not go on to the next one by itself.

**Recently Added** in Jellyfin has the 24 newest films, shows and videos of Jellyfin.
The server chooses them: several new episodes are there once, as their show, and what
somebody has watched is not in it, unless they have changed that on the
server. If it takes longer than 2 s, only this row is
missing. `make check-player-library` compares the list with a library that has
photos, a show in three files and a film in two.

A film with more than one chapter has a row **Chapters**, on its page and among the
choices during the film. OK on a chapter plays from there. During the
film it jumps and closes the list, and a paused film stays paused. The
list marks the chapter that plays, or the one with the saved place. The base needs to know
the way back into the film. An older one shows the choices, and Back closes them.
`make check-player-service` jumps to a chapter of a paused film.

**Skip Intro**, **Skip Recap** and **Skip Credits** stand over the film for 10 s
when it gets to such a part, and after that whenever the controls are visible. OK jumps
over the part only while the words are there, and otherwise it pauses. Play/Pause always
pauses. Jellyfin has these parts if a plugin has found them. Without that, a chapter
with a name such as Intro, Recap or End Credits counts, see
[`library/skips.rs`](src/library/skips.rs). Credits at the end have no offer, because nothing
comes after them. `make check-player-library` finds an intro by its chapter. The
server there has no plugin, so for the parts of a plugin it only compares the address and
the names of the fields with the server's own description.

The last row of a title page is **Mark as Watched**, for a film that
nobody wants to finish, or **Mark as Not Watched**. It counts for all parts of a film.
Both also clear the saved place, so the film leaves Continue Watching.
The check stops a film in the middle, sets the mark and takes it back.
A video on Immich has no such row, because Immich has no such mark.

`make check-player-music` gives the server an album on two discs as
FLAC, MP3 and FLAC with six channels at 96 kHz, a second album, a song
without an album and a playlist. Each song is one tone. After the server
has read them, one file of the first album loses its content. The check
goes through artists, albums, songs, the playlist and a search. Then
it plays the album through the [transport](src/transport.rs) and a
socket, with a clock that says that everything was heard. On Jellyfin
12.4.0, two original songs and one converted song made one stream of 24 s
with the three tones in order, skipping the damaged song. A jump to
6.5 s in the last song began at 6.50 s. After a jump to 1.5 s in each
original FLAC, MP3 and M4A, the stereo sample counts matched and the
AAC packets arrived unchanged. No loudspeaker was used.

`make check-player-navidrome` does the same with a fresh Navidrome, see
[a music server](#a-music-server), and `make check-player-immich` shows photos
and plays videos of a fresh Immich, see [a photo server](#a-photo-server).

`make check-player-books` gives the server a book in one file of 15
minutes with three marks, one in three files, two loose files without
tags and a second library with a book to read. Each chapter is one tone.
The check plays over a mark in the file and over the border of two files,
stops, asks the server again and resumes. On December 28, Jellyfin 12.4.0
delivered both without a gap, at the 128 kbit/s that Player had asked for.
After the stop, the book opened again at its chapter and second.

`make check-player-pictures` gives two films and an album a picture of
two colors: a JPEG poster, a wide PNG and a square cover. The check looks
at the size and the colors of what Player makes of each, at a song that
shows the cover of its album, and at entries without a picture. On
December 29, Jellyfin 12.4.0 and Player took at most 105 ms for one, in a
build without optimization. `make check-player-hub` waits for a poster on
the page of its film, so it covers the whole way from the server through
both programs. Pictures go to the server after its last scan, because a
scan with pictures makes it draw one for the library, and in the lab it
has no letters for that and ends.

Use `make check-player-mp4` for direct delivery and the fallback to
Matroska in the same server session. The otherwise identical second
file contains another media region. The lab compares each resulting
packet to the source and checks the saved position. The TV and the
owner's own library are outside both tests.

### Resuming a different version

Run `make check-player-versions` with the same Jellyfin lab archives.
The lab makes two sizes of one ten-second film with different text
tracks. A second client stops in the smaller copy before Player signs
in. A fresh search must preserve that copy's position, picture and
subtitles. Marking it watched must clear Continue Watching.

The choice on a details page keeps Open, captions and Mark together
for that visit. Only a confirmed playback can carry a choice into
a later visit. If an unwatched copy has no place of its own, it can
use the listed item's place when both running times match exactly.
Jellyfin 10.11 can keep progress on the listed item even when the
selected file has another ID. Player checks both items again before
marking one. A server error at that point stops the write.

### High bitrate

For the [high-bitrate check](../docs/lumo-player.md#the-high-bitrate-title-through-jellyfin)
run `make check-player-uhd PLAYER_UHD=/path/to/disc-2160p24.mp4` with
the 40-second 24 fps clear HEVC lab sample. The sandbox copies only
the picture track into an isolated library. It caps the client at
64 MiB, times unpaced delivery and then compares every timestamp and
decoded picture. It cannot measure panel motion.

The [reader](src/transport/reader.rs) keeps up to 48 MiB of a film ready. At
100 Mbit/s, about what the network socket of the TV can carry, that is four
seconds without anything new from the server or the drive. Base takes the film
from there one second ahead, as before. If the file has a fault or the
connection ends, the part before it still plays. A jump begins with an empty
store. Music stays three packets ahead.

Over HTTPS Player [prefers ChaCha20](src/wire/cipher.rs), because the processor
of the TV has no instructions for AES. Under QEMU AES-256-GCM took 36 ns for
each byte and ChaCha20-Poly1305 8.6 ns. The server has the last word. After the
first 32 MB of a film the log has one line with the cipher and the rate, such as
`film data: TLS13_CHACHA20_POLY1305_SHA256, 87 Mbit/s`. The time in which the
reader did not ask for anything is not in that rate.

## Finding a server

Open **Home → Apps → Lumo Player**, choose **Jellyfin** and press **OK** on **Find Servers**.
Choose a server you recognize. In a Jellyfin app already signed in
to that server, open your profile and choose [Quick Connect](https://jellyfin.org/docs/general/server/quick-connect/).
Enter the TV's six digits there. The library opens automatically.

If your server is missing, look for **Use Litefin Address**.
It appears after a search when an enabled, unlocked Litefin
installation has a compatible HTTPS server address. Check or edit
the address, then press **OK** on **Done** to connect. Player
gets its own Quick Connect code. Litefin keeps its own sign-in.

For manual setup, select **Server Address**. Type a
local name, a private IP, a name with a port or an HTTPS URL. A
typed Jellyfin Web link ending in `/web/` or `/web/index.html`
can include a browser fragment. Player removes that client suffix
and keeps the proxy prefix. Scheme capitalization is accepted.
After a failed connection, use **Try Again** or **Edit Address**.
If the TV found servers, **Last Search** reopens the list without
sending a new request. **Find Servers** replaces the list.

If **Quick Connect Is Off**, enable it in the Jellyfin dashboard
and choose **Try Again** on the TV. If a code expires or the server
refuses it, **Get a New Code** keeps the same address. Each code
still needs approval from a signed-in Jellyfin app.

The draft and the search results stay only in this visit. Input with credentials, a query
or invalid syntax is never offered again. **Change Server** drops a
pending code and clears the draft.

**Find Servers** asks on the TV's local IPv4 networks using
[Jellyfin discovery](https://jellyfin.org/docs/general/post-install/networking/).
It waits 600 ms for nearby replies, then tries once more if necessary,
including the limited broadcast. The listening window is 2.1 seconds.
Direct matches come first. Published web links get the same client
suffix removal as typed links. A server that lists a name or a different
private address can appear under **Check address**. Press OK to
review the sender's local IP with the original port and path. The
[updated keyboard](../docs/changes/player-install.md#confirming-a-discovered-address)
starts on **Done**. Check the address and press OK or edit it first.
On older builds, move to **Done** before pressing OK.
In the [newer TV keyboard](../docs/changes/player-install.md#replacing-a-server-address)
press **Left → OK** from Done to clear a prefilled address before
pasting a new one. Press Back while empty to leave it unchanged.
For HTTPS you may need to enter the usual name on the certificate.
Player never looks up or
contacts another host on the strength of a reply. A separate subnet or
disabled discovery may still require **Server Address**.

Run `make check-player-discovery` after `make fetch-jellyfin`.
The Linux lab needs user and network namespaces, iproute2, util-linux
and Bubblewrap. Its private dummy link has no default route. The old
limited broadcast returned “network unreachable” there. The new client
found the one disposable Jellyfin 12.4 server in 662 ms in this lab,
reached Quick Connect, opened the library after approval and removed the saved login
at sign-out. This is a host test. It does not establish the cause on a
particular TV network.

Use `make check-player-discovery PLAYER_DISCOVERY=alias` to give
the disposable server an unusable advertised name. Check that Player
offers only the numeric sender for review and reaches Quick Connect
after the viewer submits that address.

Use `make check-player-discovery PLAYER_DISCOVERY=web` for a published
web link. An edit with a closed port must return to the choices.
Reopen the prior list and sign in with its original server.

## A music server

Choose **Navidrome** during setup or **Music Server** in Settings.
It is for Navidrome and other servers with the
[Subsonic protocol](https://www.navidrome.org/docs/developers/subsonic-api/).
Only Navidrome has been tried. Type the address, the user name and the
password with Lumo Remote. A bare host uses port 4533. If Jellyfin is
set up over plain HTTP, the keyboard begins with the address of the same
computer. Player signs in after the third text. After a refusal it asks
for the password again, and address and name stay.

This protocol has no code to confirm on a phone. Every question carries
the name, a random text and the MD5 hash of the password with that text.
Player makes one such hash, keeps it in `music.json` beside Jellyfin's
file and forgets the password. **The hash opens the server like the
password does.** Signing out on the TV deletes it there. If somebody
else may have read it, change the password on the server, since nothing
else makes it invalid. Over plain HTTP the network can read it. For a TV,
a user of its own without administrator rights is the better choice.

Artists, albums, recently added and recently played albums, favorites,
playlists, a random mix and songs are lists of their own. Above 2,048
artists or albums, choose a letter. On the TV the first albums of a long
letter open directly. **More albums** shows the rest in one list while
Back returns to the same selection.
Player looks up the letters in the background and keeps the selected
letter’s albums until you change letters or close Player. The assistant
still sees the complete catalog in its original groups.
Albums follow the server's sort order. Each letter
ends where the next one starts, even when the server sorts a name
differently from its spelling. **Random Songs** offers 56 choices in a
library with over 2,048 songs. Search or open an artist or album for a
particular song.

For lists, details and covers, one signed-in server can keep up to
three HTTP connections. Player closes them after 30 seconds of
inactivity, on sign-out and at the end of a visit. If a server closes
a kept connection before answering a read, Player tries once on a
new connection. Reports, streams and byte ranges use separate connections.

[The original large-library check](../lab/large_music.py) indexed 60,000 generated
songs on an isolated Navidrome 0.66.0. Player returned all 12,000 albums
and 6,000 artists exactly once. On the development computer, Albums took
one request and 14 ms. R took 14 requests and 261 ms for 366 albums.
Artists took one request and 112 ms. Its R group took under 1 ms.
Back to either index needed no request. These are local server times.

Select Navidrome to browse or search just this server. An assistant
with access can still request a combined library search. If both servers
have a song with the same name, artist and album, that search returns
one result from the music server. Each server receives reports only
for its own songs.

Player requests the original Ogg Opus, FLAC, MP3 or AAC file by range. The
[same reader](src/audio.rs) handles it on USB. An unsupported format,
such as six-channel FLAC, still needs an AAC copy from the server.
Player skips ID3 tags before FLAC and padding after an MP3 tag.
For Ogg Opus, Symphonia locates the page by its sample position.
Player decodes at 48 kHz with libopus, applies the header gain, skips the
encoder delay and trims the last packet. A jump starts decoding early
enough to rebuild the decoder history, then discards samples up to the
requested time. Mono and stereo use channel mapping family 0.
If the file header or first frame cannot be read, Player can ask
for AAC within the original time limit. A refused range, changed
file or network failure ends the request.
The server hears that a song has begun, and that somebody has
heard it after half of it or four minutes.

`make fetch-player-navidrome` gets the release that
`make check-player-navidrome` runs in an isolated network namespace.
On Navidrome 0.66.0 the original FLAC, MP3 and M4A played correctly
after a jump to 1.5 s. The stereo sample counts matched, and the AAC
packets were unchanged. The 24 s album skipped one damaged file and
played two original songs and one converted song on one clock. Every
frame was within 3 µs of its expected time. A jump to 6.5 s in the
converted song began at 6.49 s. A mixed list also played songs from a
Jellyfin stand-in. These tests read the output without a loudspeaker.

## A photo server

Choose **Immich** during setup or **Photo Server** in Settings. It is
for Immich 3.2 or newer. An older one is refused, because it does not know the
search that Player uses. Type the address, the e-mail address and the password
with Lumo Remote. A bare host uses port 2283. The server makes a key for
the TV, which stays in `photos.json` beside the other sign-ins, and the
password is forgotten. Signing out ends the key on the server, too. In
Immich it is one of the devices of the account and can be ended there.
Over plain HTTP the network can read the password once and the key each
time. An account without administrator rights is the better choice.

The last 50 photos, albums, favorites, named people and all photos by
month are lists of their own. A row says when the photo was taken, by the
clock of that place. Its description, city and country are beside it.
An album has the order that was chosen in Immich and also shows what is
in the archive. **On This Day** has what was taken on the same day in the
last 30 years, the last year first. Only Base knows the time zone, so it tells
Player at the start of each visit which day it is. The list is missing as long
as the TV has no time or no time zone. A search finds albums and people by
their name, and photos by what they show if the machine learning of the
server is on.
Videos remain among the photos. **Videos** asks the timeline for video
assets. **Short Videos** also checks the duration and keeps only known
lengths through 60 seconds. **Play Without Sound** skips the audio
sample index and checks the result before starting the decoder.
A retry cannot fall back to an audible stream.

OK shows a photo on the whole screen. Left and Right, or Up and Down, go to the
one before and after it, over the parts of a long list. OK starts a slide
show with 8 seconds for each photo, and it stops at the last one. Back
returns to the list, at the photo that was there last. The base does all of
that, and [its file](../base/src/tv/hub/player/photo.rs) says how. The next
photo is fetched before somebody wants it. A slide show counts as use of the
TV, so Auto Power Off waits for its end. A single photo does not.

Player shows the JPEG preview that Immich makes of each photo, with 1440
points on the short side. A server that is set to WebP previews has no
pictures here. The reader takes baseline and progressive files and scales
while it reads, on up to three of the four cores. It has to hold a
progressive file as a whole, and one that needs more than 24 MB for that has
no picture. Colors in Display P3, as from an iPhone, become sRGB.

A video opens its own page. Slideshows skip over videos. Immich may
supply either its prepared copy or the original. Player reads the
first bytes of the returned file and checks its tracks before showing
Play. File names and catalog sizes can describe a different version.

* The TV turns [H.264 films](#films-filmed-upright). When another phone
  file needs a rotated copy, the title page explains why and offers Back
  and Try Again. Immich can supply an upright copy after the server
  converts it.
* Player handles compatible MP4, self-contained MOV, Matroska
  and VP9 WebM. AVI still needs a server copy. QuickTime AAC
  with a version 1 sound description uses the same decoder as
  AAC in MP4. AAC, Dolby Digital and
  Dolby Digital Plus can play with the picture. When the player recognizes
  only unsupported sound formats such as Opus, a valid picture can still offer Play Without Sound.
  That choice omits the track from playback. Player does not ask for
  a conversion on demand.
* Immich does not save a playback position.

`make check-player-immich` needs Docker and the images of Immich, its
database and its queue. It downloads nothing and says which one is missing. The
containers share a network that has only its own loopback, and they are
removed at the end. `LUMO_IMMICH=v3` takes another version. On December 29,
Immich 4.0.1 and 3.4.3 refused a wrong password, showed every list without the
trash, and gave five photos in the right size and upright,
one of them turned by its EXIF note. A video with its sound as the first track
and the copy of an upright HEVC video came with all pictures, also after a jump.
That build refused an upright H.264 video and a Matroska file.
All of these files were made by FFmpeg, none by a phone. After the sign-out the old key opened
nothing. This server had no machine learning and no people, so
the search by content and the portraits have only been tried with
answers of our own.

On December 30 a [real home video](../docs/changes/player-install.md#one-home-video-through-the-last-picture)
finished on the TV, with sound excluded. Later the same 4.0.1 lab
also passed [Matroska with audio first](../docs/changes/player-install.md#home-videos-in-other-containers).
The physical and lab checks used separate libraries.

## One Jellyfin server per session

The [reader](src/wire.rs) accepts a bare local name and port or
an explicit HTTP or HTTPS URL. A bare host uses Jellyfin's local
port 8096. Plain HTTP is limited to private or loopback addresses
and leaves credentials visible to that network. Use HTTPS with a
trusted certificate for privacy. There are no redirects, cookies
or system proxies. The URL path may contain a proxy prefix.

Opening the index and any fallback request share the original
operation deadline. After opening, each film read gets a fresh
timeout. If an established direct file connection ends early or
breaks, Player asks once more from the first unread byte within
the same deadline. It never repeats an HTTP refusal or restarts
a sequential conversion this way. A local server closed after
100,000 of 1,000,000 bytes. With and without a tag, the test
recovered the full byte sequence. The client validates range
positions and total length and compares the
entity tag, where available, when opening another range. Servers
without a tag can replace a file with another of the same size
without detection. Metadata and subtitle responses are limited
to 2 MiB apiece.

A remux or a converted stream can have new headers and different
keyframes every time. If the HTTP body breaks after the stream
opens, Player requests a fresh delivery at the last confirmed
display position. Until the first picture of a jump, it keeps
the jump target instead. It preserves pause, the tracks and any
conversion already in use. A second loss stops the film unless
Base has confirmed another minute of moving playback. A seek,
a pause and time spent waiting cannot replenish that retry.
A server may also close cleanly between packets. Player waits for
Base to finish the last picture. If both the last media end and the
display clock fall more than two seconds short of a known runtime,
it uses the same retry. Without a runtime, a clean close between
packets can still look like a complete film. A damaged packet, a
refusal to open a stream or a stalled decoder cannot trigger this
retry.

Run `make check-player-interruption` with the lab archives. In the
isolated library, a 20-second MPEG-4 Part 2 movie requires conversion.
Cutting the response at 150,000 bytes used to end the film. With the
repair the Player process reopened at 3.5 seconds and Jellyfin saved
the test clock's 12 seconds after Pause and Stop.

Use `make check-player-interruption PLAYER_INTERRUPTION=short` for
a clean early end. After Jellyfin scans the movie, the lab gives
its first conversion just the opening five seconds. When the
pictures run out, the lab restores the full file before reporting
the final clock and drain. Player reopened at 4.999666 seconds.
The first new picture arrived at 5.000 seconds. The times through
11.5 seconds were 41 or 42 ms apart and Jellyfin saved 12 seconds.

### Measurement on Jellyfin 12.4.0

In a disposable network namespace, two synthetic silent ten-second
MP4 files at 320 × 180 and 24 fps arrived as Matroska. H.264 and
HEVC each retained all 240 compressed packets. The server marked
the container change as transcoding. A request for 4.5 seconds
began with the keyframe at 4 seconds, initially timestamped zero.
With `CopyTimestamps=true` the maximum timestamp difference was
0.334 ms. The H.264 response preserved 144 packets and HEVC 146.
Two HEVC pictures followed the keyframe in file order but carried
earlier timestamps. Use presentation times to skip the lead-in.
These measurements cover video delivery alone.

## Reading MP4

The [range reader](src/mp4.rs) handles a single self-contained,
unfragmented media region, with the index either before or after it.
It uses ISO base media [box names](https://mp4ra.org/registered-types/boxes)
and [sample descriptions](https://mp4ra.org/registered-types/codecs).
The [sample tables](https://developer.apple.com/documentation/quicktime-file-format/sample_atoms)
give decode order, composition offsets, keyframes and chunk positions.
The optional [field descriptor](https://developer.apple.com/library/archive/technotes/tn2162/_index.html)
must describe progressive pictures. The movie and picture matrices must
be identity transforms. A simple leading delay and media time offset
are supported. More complex edits need server preparation.
A [Dolby Vision record](https://professional.dolby.com/siteassets/content-creation/dolby-vision-for-content-creators/dolby_vision_bitstreams_within_the_iso_base_media_file_format_dec2017.pdf)
is no obstacle if it names an ordinary HDR10, HLG or SDR picture, as on
films from a phone. A picture that needs the description stays out.

The metadata limit is 18 MiB, with at most 1,500,000 samples per
selected track. Check every selected byte range before playback.
Only the pictures and the sound that is played count. The reader skips
the tables of all other tracks while it reads the index. Those of one
lossless sound track alone can take 20 MiB. It does not skip them for a
track that names its kind only behind its tables, nor in a file that
repeats its index, where the two copies have to agree. `video_info`,
which names the format of a video on a photo server, keeps every track.
The tables take no more memory than they have in the file, so the limit
stands for at most 36 MiB while a film opens.
The reader keeps the original timing runs and at most one seek
checkpoint per 512 samples. A seek walks the tables from a checkpoint
to the preceding key picture, without requesting intermediate packets.
For active tracks it follows file order, using the same connection
for contiguous media and gaps up to 64 KiB.

For each picture the reader adds the sample duration to its
presentation time in track ticks. It keeps the greatest end time
across the whole index, then scales that result to the movie clock.
A seek uses the same picture end time. The last packet in
decode order can precede another picture on screen. If Resume lands
inside the final picture, the sender [starts that picture there](../docs/changes/player-install.md#seeking-inside-the-last-image)
so Base keeps it visible for the remaining time. The two-second
interleave limit between active tracks ends for sound once the last
picture has arrived.

The file test compares a progressive HEVC file, an AVC file with
the index first and a second AVC file with signed composition offsets
at 24000/1001 fps. All 720 packets matched ffprobe for bytes, key
flags and presentation time to its printed precision. Four additional
seeks per file matched from the preceding key through the last packet.
A separate virtual file puts a two-hour index beyond 4 GiB and checks
six seeks across chunk and checkpoint boundaries. These checks cover
the reader on a development machine. TV playback and sound are pending.

## Reading Matroska

[Movie](src/matroska.rs) reads a direct file in ranges or a sequential
response. It parses bounded [EBML elements](https://www.rfc-editor.org/rfc/rfc8794.html),
uses the [Matroska block and timestamp rules](https://www.rfc-editor.org/rfc/rfc9559.html)
and recognizes the [track identifiers](https://www.matroska.org/technical/codec_specs.html)
for AVC, HEVC, VP9, AAC, AC-3 and E-AC-3. A recognized identifier alone
does not establish playback. Unsupported transforms and encrypted
tracks are refused. A film from a server reads its cue index at the first
seek. The title page of a home video reads it at once, because the length
in the file only counts if there is a way to jump.
A running stream needs a fresh server request to jump.

Nobody has listed the tracks of a home video. If the first sound that is on
has no decoder here, the reader takes the first one with a decoder in the
same language, then any other. A track with the commentary flag or such a
name never stands in. In an MP4 the first one with a decoder counts.

Without a cue table a direct file can start from its first
cluster for a jump of up to ten seconds. Beyond that, Player
asks the server for a converted stream once, as when opening at
a saved position. A stale failure cannot redirect a later jump.
An ordinary read error or damaged index still ends the attempt.

Run `make check-player-seek` for a 36-second silent Matroska
file with the index removed. In the isolated Jellyfin 12.4 lab,
the original file supplied the five-second picture and the server
supplied the 20-second picture on a fresh stream. Both arrived
paused. Stop returned to the title and Jellyfin saved 20 seconds.
The display peer acknowledged the actual packet times. Panel
timing remains unverified.

`make check-player-files` requires FFmpeg with libx264 and libx265,
and ffprobe. It generates two silent ten-second 24 fps Matroska
films. For each file and its pipe output, compare every compressed
packet, timestamp and key flag against ffprobe. The December 28
run matched all 240 packets on each of the four reads. Seeks to
8.3 s, 4.5 s and zero started at 8 s, 4 s and zero. The whole
remainder matched after each jump. No panel or audio was used.

### VP9 in Matroska, WebM and MP4

In development, Jellyfin can send the original 8-bit Profile 0 SDR
pictures in these containers. Only a supported frame rate, size,
pixel format and display layout qualify. A compatible file can seek
locally. If an Opus track needs conversion, Jellyfin can send the
original pictures with a new soundtrack in a Matroska stream.
A jump in that stream makes a fresh request.

The reader checks the [Matroska video and colour fields](https://www.rfc-editor.org/rfc/rfc9559.html#section-5.1.4.1.28)
or the [record in an MP4](https://www.webmproject.org/vp9/mp4/)
and every [VP9 block](../line/src/cast/video/vp9/kept.rs). Keep the
coded size fixed. One new visible picture may depend on hidden pictures
in the same block. Base still checks and prepares each one for the chip.
The server handles ten-bit VP9, HDR, unsupported sizes or rates and
files requiring presentation transforms. Check the [lab results](../docs/changes/player-install.md#original-vp9-in-player)
with `make check-player-vp9` and the same isolated Jellyfin archives.

## Sending a film to Base

[Feed](src/feed.rs) checks the first keyframe and declared packet
lengths before it releases a Start message. For AVC and HEVC it uses the same
[Annex B conversion](../line/src/cast/video/annex.rs) as Cast.
AVC checks both coded dimensions and the reference count of each
sequence against the [TV measurements](../docs/changes/movie-completion.md#h264-reference-pictures-at-narrower-widths).
HEVC checks size, chroma, depth and the need for Dolby Vision
color processing. A [profile 5 picture mislabeled as SDR](../docs/changes/player-install.md#a-missing-dolby-vision-label)
can retain incorrect colors through a server conversion. Player
keeps that picture out of the decoder. The same file can keep its
decoder identity across a seek. A newly opened film gets a new one.
If the original picture cannot be used, the client can ask for
one converted stream. A conversion requested at the start counts
toward that limit, including after seeking. A container change alone
leaves the option to convert the picture if needed.

A film above 1080p comes as [HEVC up to 3840 × 2160](src/jellyfin/profile.rs),
because the decoder takes H.264 only up to 1920 × 1088. Jellyfin 12.4 applies the
smallest bounds of all codecs in a profile, so Player names one codec at a time.
It asks for 1080p in H.264 instead if the server offers no such stream, answers
with an error or has not begun after five seconds. While the film plays,
[Pace](src/pace.rs) compares what has come with what has been used up. When the
film is four seconds late, Player ends that encoder and opens the film in 1080p
at the same place. That film stays in 1080p until somebody opens another one.
Not every sort of delay is the server's, and a poor network has the same result.

For each of H.264 and HEVC, the silent message checks compared
all 240 decoded frame hashes with FFmpeg's direct decode of the
source. The opening 96 matched individually. After a jump to 8.3 s
then back to 4.5 s, all 48 and 144 pictures from the preceding
keyframes matched. The final timestamp was 9,999,666 µs each time.
This covers message contents on the development computer. Verify
hardware presentation after the seek, playback rate, the last
picture and sound separately. The compressed sound path still
needs tests.

Run `make check-player-conversion` to test a film that looks valid
in the server listing but exceeds the decoder's reference limit.
The isolated Jellyfin 12.4 test generated a silent 1920 × 1080
AVC source. FFmpeg confirmed 13 references in the source header.
Player requested conversion and received four. All 48 pictures
decoded, followed by all 240 from an unchanged second title.
On December 30 the same test also had H.264 in 3840 × 2160. All 48 pictures
came as HEVC in that size, and in 1920 × 1080 after the server had been called
too slow. Its option to allow HEVC was off, as in every new Jellyfin, and it
made HEVC all the same. HEVC and AV1 with HDR10 came as SDR in BT.709.
These are host results. The TV still needs a panel check.

### When the picture changes during a film

A film can begin within the AVC or HEVC limits and then exceed
them. Player checks each sequence before sending the picture to
Base. A parsed sequence that exceeds a limit can use the same
single conversion as the opening check. The new delivery starts at
the last confirmed display position, even when the reader is ahead.
An unconfirmed jump keeps its target. Pause, audio and captions
survive the switch. Late replies from the previous stream, broken
headers, generic decoder failures and ordinary read errors cannot
start this conversion.

Jellyfin 12.4 can keep the original rectangle when a film turns
upright. If the converted stream repeats that exact rectangle,
Player restores the new aspect at the original change time. Base
receives the display dimensions separately from the coded picture.
The conversion can still reduce detail. A new shape from the server
takes precedence. If the server omits the frame at the cut, the
change can be late. Further changes hidden by the same conversion
are unknown to Player.

Run `make check-player-change` against the isolated library. A
ten-second silent film changes from 320×180 to 720×1280 at 4 s.
The first test kept the wide shape. In the next, a reference picture
arrived first and triggered the new shape 83 ms late. The final
run sent 96 direct pictures, reopened at 3 s and changed to a
608×1080 display rectangle at 4.000 s. At 5 s and 6 s the largest
mean difference on any plane after scaling to 90×160 was 2.11
levels out of 255. Jellyfin saved 7 s on Stop. These checks use
a local display clock and FFmpeg, with no physical panel or audio.

### Staying signed in

[Sign-ins](src/logins.rs) checks the Base reset marker before
Player gives up privileges. The Player user alone opens its 0700
directory and holds a lock. For Jellyfin, only a successful login saves the selected
origin, public server ID, two display names, random device ID, user ID
and token in a private 0600 file. This is local access control. Anyone
with administrative access to the TV can read the credential.

On reopening, compare the public server ID before sending a saved
credential. This helps when a server changes address. Only HTTPS
authenticates the endpoint. Sign-out removes and syncs the local file
first. A failed server logout leaves the token valid on that server.
Remove the TV from the server's device list if necessary. An HTTP 401 on a signed library
request clears the local session. A different public server ID
also revokes access. A forbidden item (HTTP 403), a failed public
identity check or a local permission error keeps the saved sign-in.
After a failed identity check, Player checks again before sending
the credential. An HTTP 5xx reply leaves the sign-in or pending
code in place. A server error when starting a converted video directs
the viewer to check playback on Jellyfin. A broken connection still
gets the network advice. The reset and removal checks on an installed app
are still due.

## Pages in a visit

[Visit](src/pages.rs) accepts orders for its own ticket. The TV
[chooses a source](../docs/lumo-player.md#choosing-a-source) from local
account status. Setup and Quick Connect are separate from browsing.
Only reading the code page polls that code. Each source has its own
home, search and retry. Returning to the picker drops the previous
shelf, details and query. Losing authorization closes access.
A new installation starts with Assistant Access off. Each visit reads
the saved choice before opening the library. USB and network-off visits
keep access off.

Base owns focus and history. Player names rows with stable item IDs
and sends each list whole. A title
keeps the selected tracks while a film plays and uses the last
reported display position on return. The next title prefers the last
chosen languages during this visit. A server can change what is
available. The line on the title page is a prediction from the
catalog. Stream admission still checks the file itself.

### Display time

[Controller](src/controller.rs) starts the film behind the title
page. Require a displayed picture and 50 ms of motion, or a paused
picture. Clock reports from the previous stream cannot advance a
jump. A cancelled jump preserves the last confirmed position.
The same clock triggers caption changes and progress reports. A
streamed jump asks for another delivery. A direct one can keep the
file and its decoder identity. One refusal can request conversion.

A clean finish requires the last picture to drain, a clock within
50 ms of the later of the picture and sound ends and no more than
two seconds missing from a known catalog length. Player counts only
sound frames read from the file. During the decoder drain the
display clock can advance past the delivered data. Player keeps that
reading for the short-stream check. [Progress and retries](../docs/changes/player-install.md#saving-the-last-media-time)
stop at the last media time. A [seek into trailing sound](../docs/changes/player-install.md#sound-after-the-final-picture)
can show the last picture through the rest of the film.
If a larger discrepancy remains after any eligible
retry, Player reports the early end. A 30-second lack of progress while playing ends the attempt. These
rules have controller tests with synthetic clocks. Actual display
timing remains a separate check.

### Songs in a row

[Music](src/music.rs) plays a list from the chosen song to its end, or
all of it in another order. For the TV it is one stream with one
clock. Only the first song sends a Start message. Jellyfin and Navidrome
can send original FLAC, MP3 and AAC files by range. Player uses the same
[reader](src/audio.rs) as for USB music. Unsupported formats can use a
stereo AAC copy from the server. For an MP3 jump beyond 30 seconds,
Player asks for that copy at the chosen time to avoid reading every
preceding frame over the network. USB keeps its accurate local seek.
[Song](src/feed/song.rs) gives each
frame its time and leaves out sound from before the wanted place.
Each successful server open logs only the codec and whether the server
sent the original or a converted copy.

20 seconds before the end of a song, Player opens the next one. It
follows at the exact time where the last one ended. The clock of the TV
alone says which song the screen names. A song that cannot be opened is
left out. After three of them in a row the music ends with a message.
Left within the first four seconds goes to the song before, and later to
the beginning of this one. The server hears about every song, as it does
about a film. It keeps no place in a song.

### Audiobooks

A book is a list of chapters with one place in it. Everything before
the place counts as heard. A chapter is a file, or a mark in a file, and
[Music](src/music.rs) plays them like songs. Three things differ. A voice
comes at 128 kbit/s and music at 320. Left and Right skip ten seconds,
also over the beginning of a chapter. The server hears nothing at a mark,
because for it the file goes on.

Jellyfin keeps a place for each file and none for the book.
[Books](src/library/books.rs) takes the file that was heard last. These
limits come from the server:

- It keeps no place in the first five minutes of a file, nor in the last
  five, which count as heard. The book then opens at the beginning of the
  right file. A book whose files are all shorter than ten minutes never
  appears in Continue Listening, but its own page still has Resume.
- Its search finds a book in many files only by the name of a file.
- Files are one book if their tags name the same album. Without tags, all
  files of one folder are one book, except at the top of a library.

### Posters and covers

A row of a page and a song can name a picture. Films, shows, albums and
books mostly have their own. An episode without one shows the poster of
its show, and a song the cover of its album.

Base asks for a picture with `{"look":"NAME"}` on the connection of the
visit, first for the focused item and then for the visible tiles. It
asks for one at a time and never during a film. The [answer](../line/src/player/art.rs)
has a socket of its own, `posters.sock`, because the connection of the
visit waits for Base after each line. An older Player names no pictures,
so Base never asks it. An older Base ignores the names.

Jellyfin makes a PNG that fits into 784 × 440. Player, which has no rights
on the TV, unpacks it with [its own reader](src/png.rs). Base only gets
plain colors of a size that it checks. A missing or damaged picture, or
one that takes more than five seconds, counts as none, and the row shows the
usual sign. Base keeps up to [14 pictures](../base/src/tv/hub/player/posters.rs)
within the same 20 MiB limit. The largest gallery needs 12.

A noisy picture takes 5 ms to unpack as a poster and 12 ms as a wide one
on the development computer. The TV has not been measured.

### Local media socket

[Transport](src/transport.rs) keeps the media socket nonblocking
and gives one reader at most three packet requests ahead. The
December 28 socket-pair tests sent all 240 pictures of the silent
10-second AVC sample. A paused jump to 4.5 s sent 144 packets
from the preceding keyframe under the same movie ID. Both ended
with an acknowledged drain. A deliberately blocked read still
allowed Stop within 150 ms, and losing the peer allowed another
title to start. The peer supplied synthetic clock reports.

A held key moves the bar for every step. Base waits for the
previous jump to reach the display before sending the latest
target. Pause and Stop remain available. The reader replaces
pending jumps and their packet requests together, keeping any
pending file load. With a read blocked on the host, 45 successive
jumps reached a single new stream and its first picture at the
requested 4.5 s start, using the same decoder identity. The test
ends at packet delivery. Panel presentation remains unverified.

A slow server can finish the open already in progress. The
[library worker](src/service/worker.rs) keeps just the latest
waiting open in this visit. Earlier replies cannot restart a
movie. Stop cancels a waiting open and the next caption download.
The 26 places include space for the first and last reports, the
return to the title and leaving the visit. If unrelated requests
fill the ordinary places, new page and assistant reads receive a
busy reply. An open that cannot fit ends that playback attempt.
The service keeps the visit.

In a host socket test with the first request held, 200 jumps left
one new open at 20 seconds. Stop worked in the same visit. Filling
the queue with separate reads also left room to finish the session.

## A private visit with Jellyfin

Run `make check-player-service`. The lab starts the Player executable
and a disposable Jellyfin in a separate network namespace, with no
host devices or personal accounts. The player answers its supervisor
within 500 ms during a blocked server request. The client signs in,
selects the generated Fog film and receives the caption at the right
display time, then pauses and jumps to 4.5 seconds. Closing just the
retained control connection releases the media socket and saves
the observed position. The December 28 test reopened Player and
found the same viewer, Continue Watching and the saved title time.
Signing out removed the private session file.

Jellyfin and the Player process are real. The peer supplied the
display clock, so the result does not establish panel timing. The
TV build uses a separate user and compiled-in public trust roots.
The host service exists for tests and has no default trust store.

### A visit from Home

Run `make check-player-hub` in the same lab. It drives Base with TV
keys and phone text, with separate Hub and Player processes and a
private socket for each film. In the December 28 check, Home → Apps
→ Lumo Player opened Quick Connect. Searching found Fog, the chosen
subtitle appeared and Pause stopped at 4.5 s on a test display clock.
Back returned to the title with Resume and then to the selected search
result. Exit closed the sockets. A new visit resumed the same film
at the exact position reported by the first visit. The two visits
had distinct media stream numbers. The test uses silent video.

Run `make check-player-hub PLAYER_HUB=litefin` with OpenSSL 3
to check [setup behind an HTTPS proxy](../docs/changes/player-install.md#finding-a-server-behind-a-proxy).
The namespace uses a temporary certificate for a loopback proxy,
a fresh Player and only the installation metadata for
a sample Litefin package. It checks address review, Quick Connect,
the signed-in library and a title with its poster.

Run `make check-player-hub PLAYER_HUB=return` to leave the paused
film directly for HDMI. The next visit must open the same title,
focus Resume and wait for OK. The test compares the first timestamp
of the new stream with the position before the switch. The
[December 29 check](../docs/changes/player-install.md#returning-after-a-change-of-input)
matched at 4.5 seconds.

Run `make check-player-hub PLAYER_HUB=finish` to pause, jump to the
last second and play to the end. The test sends a late end from the
old stream. It compares the final 48 decoded pictures with the file,
checks the watched flag and saved position on Jellyfin, then checks
that a new play starts at zero. See the [result and limits](../docs/changes/player-install.md#finishing-a-film-after-a-jump).

### Changing captions while paused

`make check-player-captions` uses the same isolated server and a
ten-second, video-only film with an external subtitle file. Base
holds one stream at 1.5 seconds, partway through a two-second cue.
The [test](../base/src/player_link/tests/library.rs) sends the same
movie-specific changes as Phone Control and requires both the
confirmed readback and the exact words, then empty text, then the
words again. Finally it opens the track sheet using the CC command
and checks the selection. Jellyfin 12.4.0 passed on December 28.
This measures the text reaching Base with a supplied picture clock.
Panel readability and real playback timing remain unverified.

## Music on removable drives

USB Music has no server for conversion. Player reads a local file
through the same checked directory handle as a film or photo. It
skips tags and cover art by offset. A file with a music extension
still needs a matching stream and a supported decoder.

For MP3, FLAC and PCM WAV, [Symphonia](https://docs.rs/symphonia/0.6.1/symphonia/)
decodes one packet at a time. Player sends 48 kHz signed little-endian
stereo pairs to Base. Mono uses both outputs. At other sample rates
the [shared converter](../cast/src/media/rate.rs) starts with silence
to align the first sample, then finishes the last samples at EOF.
The song clock counts pairs. A jump decodes a short lead-in and
discards everything before the requested sample.

After playback starts, Player can replace a rejected packet with silence
for its exact sample count. A missing FLAC frame needs a following
timestamp to establish the gap. A second of consecutive damage stops
the song. An error while reading the file or locating the next packet
still ends playback. The opening must produce decoded sound before
Player accepts the original file.

An M4A needs one clear AAC track. The existing movie reader checks
the sample table, ranges and timing and adds transport headers.
ADTS works as before. Both use the TV's AAC decoder. The same
one-second limit on queued music applies to stereo and AAC.

Run the generated comparisons on a computer with FFmpeg, ffprobe and
libmp3lame. They write only temporary files and use no sound output.
They compare samples and AAC packets across jumps, and check that a
damaged song recovers at the original sample position.

```sh
cargo test --manifest-path player/Cargo.toml --lib generated_usb_songs_and_seeks -- --ignored --nocapture
cargo test --manifest-path player/Cargo.toml --lib one_bad_packet -- --ignored --nocapture
```

## Building for the M60-D1

Run `make fetch` and `make fetch-player-roots` once. The second
target fetches the crates pinned in [Cargo.lock](Cargo.lock)
and verifies the public Debian archive pinned in
[Web's lock file](../web/dependencies.lock). `PLAYER_SOURCES` may
name an existing folder containing that archive. The default is
`LUMO_SOURCES` or `sources`. Builds work offline. The only roots
compiled into the ARM executable come from that file.

`make build-player OUT=NEW_FOLDER` compares two static ARMv7
builds and supplies the executable and the CA notice. It does
not install either file. `make check-player-arm` uses the same
build process in scratch and checks a Cortex-A9 user-mode start,
the five sample tools, status, private folders, a supervisor
probe and a clean exit. On December 28 the check passed with
118 roots and a 1,627,508-byte executable. This check has no TV,
personal library, display, audio output or network access.

### Owner updates

`make check-player-release` uses tiny generated files. Both
readers require Hub, the Player CA notice and a matching version
on the actual Base and Player socket paths. This check is for
compatibility. Signature verification is separate. Build an
owner-only update against an already compatible Base with
`make build-player-release PLAYER_ACTION=add HUB_BASE=ARCHIVE OUT=NEW_FOLDER`.
Select `update` to replace Player or `remove` to omit its program
and notice. Each operation carries unrelated additions forward.
An incompatible Base or a wrong operation stops the build. This
command never contacts the TV. Use the [one-update procedure](../docs/alone.md#one-update-for-the-ready-changes)
with the currently installed archive. Keep the fixed fallback unchanged.

When changing both sides of a Player page, include Base and keep the
installed starter and any installed USB updater.

```sh
make build-player-release PLAYER_ACTION=update PLAYER_WITH_BASE=only \
    HUB_BASE=ARCHIVE OUT=NEW_FOLDER
```

Choose `PLAYER_WITH_BASE=phone` to include Phone Control too. Choose
`PLAYER_WITH_BASE=hub` to update Player, Base, Phone Control and the
Hub program together, keeping the installed catalog and starter.

Both readers check the visit protocol and whether the starter can
remove Player’s sign-ins and settings. The first update that saves
Assistant Access needs a starter that recognizes `access.json` and
`access.new`. Include it with Base and Player in the same update.

```sh
make build-player-release PLAYER_ACTION=update PLAYER_WITH_BASE=1 \
    HUB_BASE=ARCHIVE OUT=NEW_FOLDER
```

Choose `add` in place of `update` for the first installation. Both
forms require Hub. With `PLAYER_WITH_BASE=1` a USB updater changes with
the starter if present. If absent it stays absent. Neither option applies
to removal. Ordinary Player updates keep Base and the starter when
both already match. The [isolated test](tests/with_base.sh) checks
that a single change of protocol fails and that a combined update
preserves other optional apps.

Returning to a release without Player also counts as a removal.
See [the confirmation and login rules](../docs/alone.md#removing-lumo-player).
The starter in the trial enforces the choice at Keep. It stops
if the private folder contains unexpected entries. A return to a
starter that predates this check can leave login data in place.

The [ARM check](../docs/lumo-player.md#arm-package-in-the-closed-guest)
used an isolated emulator and a fresh Jellyfin instance. The worker
uses the locked directory descriptor for saving and clearing the login.
An approved viewer can close the app, stop the service and resume
without authorizing another code in that lab. The owner TV kept
the supporting Base, then the separate Player package.

## Assistant setup

`lumo-player mcp` serves the sample over stdio. It opens no port.
For the development inspector, build with
`make build-player-inspector OUT="$HOME/.local/bin"`. Use
`$HOME/.local/bin/lumo-player-mcp` with no arguments as the client
command. The inspector accepts no live folder.

1. Call `player_status` with `{}` and check for `source: sample`.
2. Use `player_home` to find folders, `player_list` with a folder
   ID and `player_search` with a query. For another page pass the
   returned `next_offset` as `offset`. The limit is 1 to 20 per list.
3. Call `player_title` with the ID of a film or episode. Positions
   and durations are milliseconds. Track numbers come from the
   server. A zero duration can mean unknown.

The sample is read only. Disconnect by stopping the client.

An active local title reports `dropped_frames` as `null` until
there is a measurement. Base counts backlog omissions and decoder
losses during playback. It excludes decoder skips before the first
picture after a seek. Player adds the most recent count from each
stream in the title, ignoring duplicate or late readings. A displayed
section with no reading leaves the total unknown. The counter cannot
establish correct colors or frame order on the panel.

### Attaching to one local visit

On the TV, open Player, sign in, then open **Settings → Assistant
Access**. **Off** is the default. **Library** permits the five reads
against the active viewer's library on every signed-in server,
including viewing history. **Playback** also allows plans and
confirmed playback changes. The page shows the number of attached
clients. Choosing **Off** disconnects everyone and blocks new
connections. Changing access or closing the visit discards existing
connections and plans.

The choice stays in Player’s private `access.json`, which also has
the order of each library, across visits,
standby, sign-outs and updates. Player checks the owner, file type
and permissions and replaces the file atomically in its locked
settings directory. A missing file means Off. An unreadable file
also means Off and shows a notice on the TV. A failed save turns
access off immediately and warns the viewer. Removing Player clears
the setting. Live access requires an open, signed-in visit with
Network on and is unavailable while browsing USB.

An authorized local client can then run
`/system/bin/lumo-player mcp run=/tmp/lumo-player`. The command
does not reconnect. A disconnected client must open a new session.
Use `player_status` to check the visit, open title and current film.
`player_plan` requires a title ID and an action. Start or resume
only the title open on the TV. During a film use play, pause, seek
with `position_ms`, sound or subtitles with `track`, subtitles_off
or stop. A plan shows the prior state and proposed change. After
the owner's explicit confirmation, call `player_apply` with the
plan ID and `confirm` set to true. It expires in 90 seconds and
can be used once. Changing the page, stream or remote state can
invalidate it. Check the reported state before trying another
change, particularly after an unconfirmed result.

Run `make check-player-access` for an isolated test of reads, plan
confirmation, playback readback, remote priority, disconnection
and saved choices across new visits and service restarts. It uses
a disposable library and a clock peer without a TV or speakers.


## Films filmed upright

A phone that is held upright often stores the film on its side, with a note
that says how far to turn it. Immich, USB and Jellyfin give Player such a file
as it is. Player sends the note with the first word about the pictures
(`Message::of_rotated` in [`media.rs`](../line/src/cast/media.rs)) and Base turns
them:

1. The TV's decoder plays the film as usual, behind an opaque menu layer.
2. Base copies each new picture from the decoder's memory
   ([`planes.rs`](../base/src/media/planes.rs)). It takes every second row, so
   that a copy is done before the next picture. The TV needed 13 ms for one of
   1920×1080 on average. Above 31 pictures per second Base takes every second
   picture.
3. The GPU program of the Web Engine turns the picture and draws it on the menu
   layer, with the controls of the film above it.

An upright film of 1920×1080 is 608 pixels wide on the TV, and the copy still
has 540 for them. A film that stands on its head loses half of its rows. This
works for clear H.264 in MP4 or MOV, up to 1920×1088, turned by 90°, 180° or
270°. Protected films, Cast and web apps cannot use it. The TV needs a Web
Engine whose GPU program knows how to turn pictures. If something is missing,
Base refuses the film before its first picture. Jellyfin then sends a turned
copy. For a film from Immich or USB, Player says that it needs another copy.

In a guest, a made-up film from USB stood upright with black sides, also in
pause and after a jump, and played to its end. The guest has no real GPU and
drew 129 of 763 pictures in time, so how smooth it is has to be seen on the TV.

HEVC, Matroska, films taller than 1088 rows and wider than 1920 pixels are not
turned on the TV. Jellyfin converts them. Immich and USB need an upright copy.

Run `make check-player-portrait` with the [isolated library](../docs/lumo-player.md).
Two generated H.264 films use BT.709 and have no sound. The 640×360 film with a
turn of 270° has to arrive as the unchanged file, with the turn in the message
to Base. The upright film of 720×1280 has too many rows for the decoder and has
to arrive smaller. Asking only for a maximum height in PlaybackInfo still gave
1280 rows on Jellyfin 12.4, so the request has the limits of the decoder in its
codec profile. The check compares every picture with the source on this
computer. It cannot say how smooth or how bright the film is on the TV.
