# Lumo TV handoff
## December 30 closeout

**On the TV and kept** since December 31, 16:33: `aaccd06fcb29`, before it `cd0040204c92`, with the same Web Engine `c1bcf7017a35`. Built from `5798efb9`. Only for the
reference TV, because it has Add a Phone. Only `lumo-player` changed, everything else is byte for byte as before. The update took 89 s.

- [Player](../player/README.md#reading-mp4) opens an MP4 directly when only the tables of sound tracks that it does not play made the index too large. Before, Jellyfin
  repacked such a film while it played, without a loss.
- On the TV the owner's film of three hours with a lossless third sound track and an index of 39 MiB plays directly from Jellyfin, in 3840x2160 HDR10 with 24 pictures a
  second and AC-3. The owner resumed it at 47 minutes and watched 116.6 s: 2802 pictures shown, none left out, no wait. Picture and sound were good. Player took at most 81 MB
  of addresses.
- In one closed guest the package played a made-up 4K HDR10 film from USB whose index has 30 MiB, with a jump and the end, and left out no picture.
- On a computer 10 of 11 converted films open, each in less than 48 MiB of addresses, and 16,000 packets are the ones that ffprobe finds. The eleventh has its first
  sound 2.004 s ahead of the picture, over the limit of 2 s, and stays with Jellyfin. A film with TrueHD and an index of 61 MiB opens after 6.1 MiB.

The way back, with the TV on, is `start/alone.sh root@TV update FOLDER/rollback --from FOLDER/release.tar`. The folder of the streaming apps did not change.

**Replaced** `cd0040204c92` with the same Web Engine, on the TV from about 09:30 to 16:32 on December 31, for `9a8113f3b03d`. Built from `00d72a98`. Only for the
reference TV, because it has Add a Phone. New since `9a8113f3b03d`:

- Bloomberg, Angel Studios, FOX One and Fox Nation can get [the number of the TV](../web/README.md) that they ask for, once `tools/device_number.py` has put it on
  the TV. Without that they get an empty answer, as before.

`lumo-streaming` and `lumo-web` changed, and Base with them, because all three read the list of the streaming apps with the same code. An older Base leaves out a line with
`"device":true`. Everything else is byte for byte as installed. The folder of the streaming apps for the reference TV has 89 services, four of them with that word.
Lumo Remote up to 1.9.0 refuses a list of that length, see [the phone's interface](phone-api.md). No new parts of the original are needed.

In one closed guest the package started and an app of our own page opened in Lumo's own engine. The page asked for the number and got an empty text, and it got the year of the
TV from the same script. Not shown: the real number, the four services, the list of 89 on a screen or a phone, and the TV's own browser.

Without a new engine the update is `start/alone.sh root@TV update FOLDER --from INSTALLED/release.tar`, where `INSTALLED` is the folder of `9a8113f3b03d`. The way back to it,
with the TV on, is `start/alone.sh root@TV update FOLDER/rollback --from FOLDER/release.tar`, and then the folder of the streaming apps that is there now.

**Replaced** `9a8113f3b03d`, on the TV from December 31, 08:15 until `cd0040204c92`, before it `97cd415e6e64`, with the new Web Engine `c1bcf7017a35`. Built from `de41c9bb`. Only for the
reference TV, because it has Add a Phone. Seen there:

- Player showed 418 pictures of a 4K HDR10 film with 24 pictures a second from a USB drive before a jump and 68 after it, with none left out.
- Plex's logo is gone after 17 s and its home page is there after 38 s. With `97cd415e6e64` that took 58 and 95 s, and with Web Engine `394ba9627308` about 118 s and
  over 3 minutes.
- CBS News, started once, went from 288p to 960 x 540 with none left out. The page itself had paused for 4.8 s before that.

New since `97cd415e6e64`:

- After a stop with late pictures, a film's clock goes on only when the decoder has the next picture, or after half a second. Before, the sound ran on and pictures were
  left out. This is in Base, so it is for every film that Base plays.
- [Lumo's own engine](../web/README.md) filters only what can be seen, and calculates a large gradient once. Plex's opening animation needs both.

Base, `lumo-streaming` and `lumo-web` changed. Everything else is byte for byte as installed. The folder of the streaming apps comes along with the same 19 services and
addresses. No new parts of the original are needed.

In one closed guest a film of our own page played in the TV's browser with none left out. In Lumo's own engine the server held the film back for 12 s: the film stood still for
about 7 s, went on by itself, and 1 of 1018 pictures was left out. Not shown in it: Plex, filters and gradients, which passed in a guest of their own with the same engine, a
protected film, Cast, a page of a service, and the step from the installed engine to the new one.

In a second guest Player played a 4K HDR10 film of 60 s from a USB drive. Right jumped from 0:13 to 0:23, the film went on and ended by itself on its page. The guest's display
left out 55 of 357 pictures before the jump and 166 of 887 after it. Package `fa57049fe8f5` had left out none of 285 in the same film. Base handed over as many pictures in the
same time as then, but the emulated decoder took them later. The computer was busy with a video conversion during the film. Whether that is the cause is not known. The TV
left out none, see above.

The way back to `97cd415e6e64`, with the TV on, is the engine first and then the system: `web/install.py root@TV FOLDER --undo-upgrade`, then
`start/alone.sh root@TV update FOLDER/rollback`. The folder of the streaming apps that is there now goes back on the TV with it.

**Replaced** `97cd415e6e64`, on the TV since December 31, 06:38, before it `58a96029a09d`, with the new Web Engine `546bf1dd238a`. Built from `f6e9a306`. Only for the
reference TV, because it has Add a Phone. The clocks are right there in both browsers, seen in Plex and Prime Video. Plex's logo is gone after 58 s instead of about
118 s, and its rows are there after 95 s. PBS Kids plays its live programme at 768 x 432 with none left out. A phone's list has 21 entries. New since `58a96029a09d`:

- The pages of apps have the TV's time zone in both browsers. Before, every page had UTC, so guides showed the wrong programs. Without a zone in the menu it stays UTC.
- Base writes [one line into the log](../web/README.md#look-at-such-a-page-from-afar) when a web app ends by itself, with its name and how it ended.
- SVG filters that change only the alpha are painted faster in [Lumo's own engine](../web/README.md).

Base, `lumo-streaming` and `lumo-web` changed. Everything else is byte for byte as installed. The folder of the streaming apps comes along, and the one for the reference
TV has PBS Kids in place of AMC+, so it stays at 19 services and 21 entries on a phone. PBS Kids works without an account. No new parts of the original are needed.

In one closed guest a phone chose Pacific Time in the menu. After that a page of our own had America/Los_Angeles in the TV's browser and in Lumo's own engine, 480 minutes
in winter and 420 in summer. Its film played in both, and encryption worked. In another guest the page's process was killed with `/sbin/toolbox kill`, because there is
no plain `kill`. The app was gone after 1 s with all its processes, Base wrote `Web app: lumotest has ended by itself, exit status: 3`, and the same app opened again.
Leaving it with Home wrote no such line. Not shown: SVG filters in this package's guest, a guide of a real service, a protected film, Cast, and the step from the
installed engine to the new one.

The way back to `58a96029a09d`, with the TV on, is the engine first and then the system: `web/install.py root@TV FOLDER --undo-upgrade`, then
`start/alone.sh root@TV update FOLDER/rollback`. The folder of the streaming apps that is there now goes back on the TV with it.

**Replaced** `58a96029a09d`, on the TV since December 31, 05:33, before it `9c61df31690f`, with the new Web Engine `fe9857518c56`. Built from `3df56a8a`. Only for the
reference TV, because it has Add a Phone. Seen there, without an account:

- Prime Video no longer crashes. Its shop, rows and a title's page work. A free title asks for a sign-in, so none of its films has played.
- ViX plays after OK. Its first 26 s have four waits, the longest just under 4 s, and 25 pictures left out. After that 300 pictures come in 10 s, at 640 x 360.
- CBS News plays, with a pause of 2.4 s and 14 pictures left out at the first change of quality, then clean at 400 x 224.
- Pluto TV plays a protected channel in 720p at 30 pictures a second with none left out, with the new library for sound.
- AMC+ shows its complete start page and wants an account. PBS Kids, in a folder for a test, played its live programme with MP3 at 768 x 432 and none left out.

New since `9c61df31690f`:

- [Lumo's own engine](../web/README.md) brings random numbers of its own, because the TV's kernel has no `getrandom`. Without them the page's process ended as soon as
  a page encrypted something. ViX closed that way after OK.
- No picture is lost there when a page changes the quality of what waits. Four [film](../web/movie/README.md) repairs of December 28 reach the TV for the first time,
  because every engine recipe had left the film part out.
- The TV's browser stays up when Prime Video's page asks it for PlayReady. This needs both the package and the folder `streaming`.
- The TV's browser no longer decodes sound by itself, which had lost a third to a half of it. Lumo decodes MP3 for it.
- AMC+ is in the list.

`lumo-streaming` and `lumo-web` changed. Everything else is byte for byte as installed, Base too. The folder of the streaming apps has to be put on the TV as well. The
one for the reference TV has 19 services with AMC+. With Player and one web app that makes 21 entries on a phone, the most that Lumo Remote 1.9.0 takes. No new parts
of the original are needed.

In one closed guest with the TV's own kernel 3.10, which has no `getrandom`, a page of our own in Lumo's own engine made keys with ECDH and AES and a digest, and
played its film of 60 s by itself, before any key: all 1440 pictures were shown. A film with a silent sound track played in the TV's browser. A phone went from one
app to the other and back, each time nothing of the other one was left, and Home closed the last. The guest's engine differed from this one in its list of
certificates, for the test's own page. Not shown: the crash of Prime Video, whose signed programs the guest does not have, sound that can be heard, MP3, AMC+ or
another real service, ViX after OK, a protected film, Cast, and the step from the installed engine to the new one.

The way back to `9c61df31690f`, with the TV on, is the engine first and then the system: `web/install.py root@TV FOLDER --undo-upgrade`, then
`start/alone.sh root@TV update FOLDER/rollback`. The folder of the streaming apps that is there now goes back on the TV with it.

**Replaced** `9c61df31690f`, on the TV since December 31, 04:55, before it `c2598d0851e8`, with the new Web Engine `394ba9627308`. Built from `d1a490ec`. Only for
the reference TV, because it has Add a Phone. `3a65571bba8e` was only for a guest. There Prime Video shows its start page and the whole shop, but its browser crashed
when the page asked for PlayReady. CBS News played for a minute with no picture left out, CBS Sports and ViX show their pages, and `look` works for Lumo's own engine.
ViX ended after OK, see above. Netflix has its complete start page and plays its preview in 720p. New since `c2598d0851e8`:

- Amazon's server plays the films of Prime Video, with the keys of PlayReady, and stays for the page's second question. Its player reaches the internet through a
  small process with a user of its own, so `lumo-net` has a rule for that one.
- A streaming service may [play as soon as it is open](../web/movie/README.md#limits), before the first OK, and a page that shows nothing but its film is open, too.
- A film in [Lumo's own engine](../web/README.md) goes on while one of the page's scripts takes long. Root can
  [look at such a page](../web/README.md#look-at-such-a-page-from-afar) from afar.
- Netflix's program gets answers about its secure stops and short licences, and its sound fades.

Base, `lumo-net`, `lumo-streaming` and `lumo-web` changed. Everything else is byte for byte as installed. The folder of the streaming apps comes along with a new
media library and has to be put on the TV as well. The one for the reference TV has 18 services: Fawesome and FreeTV instead of NFL and Toon Goggles. AMC+ is not in
the list yet. No new parts of the original are needed.

In one closed guest a page of our own played its film in Lumo's own engine by itself, before any key, and all 288 pictures were shown. The same film with its silent
sound track played in the TV's browser. A phone went from one app to the other and back, each time nothing of the other one was left, and Home closed the last.
The guest's engine differed from this one in its list of certificates, for the test's own page. Not shown: Prime Video and Netflix, whose signed programs the guest
does not have, a protected film, Cast, a page of a service, a long script beside a film, and the step from the installed engine to the new one.

The way back to `c2598d0851e8`, with the TV on, is the engine first and then the system: `web/install.py root@TV FOLDER --undo-upgrade`, then
`start/alone.sh root@TV update FOLDER/rollback`. The folder of the streaming apps that is there now goes back on the TV with it.

**Replaced** `c2598d0851e8`, on the TV since December 31, 04:17, before it `4a6ae3f56fa0`, with the new Web Engine `7ed80c9e455b`. Built from `66f124cd`. Only for
the reference TV, because it has Add a Phone. `ef2b76496bc4` was skipped. There Netflix's own program plays its preview in 1080p at 24 pictures a second with
Dolby Digital Plus, Pluto TV plays a protected channel, and CBS News plays in Lumo's own engine up to 768 x 432 with no picture left out. New since `4a6ae3f56fa0`:

- Netflix's films get the keys of PlayReady for their pictures, and Dolby sound. Netflix opens the first time, and draws its pages in the size of the picture.
- Amazon's server gets a network interface that leads nowhere, without which its player does not start, and an empty ID.
- Pages in [Lumo's own engine](../web/README.md) are black where they draw nothing, and WebGL pictures are copied faster.

Base, `lumo-streaming` and `lumo-web` changed. Everything else is byte for byte as installed. **The media library in the folder `streaming` beside this package
must not go on the TV.** It takes encrypted sound for clear. The folder on the TV has the library from `b6abd010`.

In one closed guest a phone went from a page of our own in the TV's browser to one in Lumo's own engine, over HTTPS with a name, and back. Each time nothing of
the other app was left, and Home closed the last one. The clear film with a silent sound track played in the TV's browser. In Lumo's own engine it did not: the test's
page loads its film with the page, and Base in this package lets no page play before somebody has pressed OK in it. On main
[a service may](../base/src/tv/hub/web.rs) as soon as it is open. The guest's engine differed from this one in its list of certificates, for the test's own page. Not shown: the step from the
installed engine to the new one, a protected film, Cast, a page of a service, and WebGL. The guest had none of the maker's signed programs.

The way back to `4a6ae3f56fa0`, with the TV on, is the engine first and then the system: `web/install.py root@TV FOLDER --undo-upgrade`, then
`start/alone.sh root@TV update FOLDER/rollback`.

**Replaced** `4a6ae3f56fa0`, on the TV since December 31, before it `2f38f24bd713`, with the new Web Engine `8916d705ab14`. Built from `16b013f2`. Only for the
reference TV, because it has Add a Phone. Netflix shows its complete start page there and wants to play a preview, Amazon's server runs, and Pluto TV gets the
keys for its films. New since `2f38f24bd713`:

- A streaming app can open in [Lumo's own engine](../web/README.md), which has WebGL, lets a page load its helper script from the TV itself and keeps
  a page's timers running while it draws.
- Encrypted sound in the TV's browser goes to the TV's decoder, and the browser's question about HDCP to the maker's library.
- Netflix's program reaches the maker's PlayReady library through a process of its own, and YouTube's program can ask for protected films.
  What the library writes stays in the folder `home-playready`. No update touches it, and Lumo's reset removes it.
- `lumo-start parts` knows `libcutils.so`, which Amazon's server needs, and gives that server the right to start, also if it is there already.

Base, `lumo-start`, `lumo-streaming` and `lumo-web` changed. Everything else is byte for byte the same. The folder `streaming` comes along as before.
Lumo Remote up to 1.9.0 refuses a list with more than 21 entries.
Player and web apps count too, so the folder for the reference TV has 18 services.

In one closed guest `lumo-start parts` brought the open parts back on a cleaned system, and a second run gave Amazon's server its right to start again. The server
then answered its own check with 101, ran beside the browser and was gone after Home. A page of our own played a film with a silent sound track in the
TV's browser, and the phone's list had the apps of both kinds once the engine was in. **Not shown:** an app in Lumo's own engine. The guest's name
service did not work because of a mistake in the test, so the page had no address. The TV's browser closed for it, and Hub came back. Also not shown: the step from the
installed engine to the new one, because the guest had none before, a protected film, a page of a service, Netflix and YouTube. The guest had none of
the maker's signed programs.

**Replaced** `2f38f24bd713`, on the TV since December 31, before it `0941c4bf5fe8`, with the same Web Engine `1f6ad788b166`. Built from `c58e31fd`. Only for the
reference TV, because it has Add a Phone. YouTube, Pluto TV and Tubi open there, films in the browser play without a dropped picture, and the keys and
Home work. New since `0941c4bf5fe8`:

- A phone gets its whole list of apps with [more than 21 of them](phone-api.md), and it can go from one streaming app straight to another.
  Only an app that is still opening, a web app, Player and Lumo Desktop have to be left first.
- The streaming apps get the box of keys for protected films from the TV's protected partition, which only the process for them mounts, to read.
- Prime Video gets the TV's own Amazon server, closed in, and the program for Netflix is there. Netflix stays hidden without its own parts.
- An entry can name its service by a number. Its address comes from the file `addresses`, which
  [`tools/streaming_addresses.py`](../tools/streaming_addresses.py) makes for one TV. It is in no release and in no download.
- [The launcher](../streaming/src/bin/lumo-streaming.rs) no longer closes the browser's memory for film pictures. In `0941c4bf5fe8` it does.

Base, Phone Control, `lumo-net`, `lumo-start`, `lumo-update` and `lumo-streaming` changed. Everything else is byte for byte as installed, `lumo-web` too, so the
entries for Lumo's own engine stay hidden. The folder `streaming` has 39 links. What a service has kept in `home` and `home-cobalt` stays there and
goes on being used. Prime Video needs seven more parts of the original, through `lumo-start parts`.

In one closed guest a page of our own kept its cookie, and files in both folders stayed, when the new folder came over the installed one. A phone got a
list of 83 apps, opened one, and went from there to another, whose picture came after 5 s, with nothing left of the first. Home closed it. An earlier
build from `328dc1b8` showed no streaming app at all, which `c58e31fd` corrects. No protected film, no page of a service, neither Prime Video's server
nor Netflix has run with this package. The guest had none of the maker's signed programs.

**Replaced** `0941c4bf5fe8`, on the TV since December 31, before it `b3b4855222ae`, with the same Web Engine `1f6ad788b166`. Built from `89607c6d`. Only for the
reference TV, because it has Add a Phone. YouTube, YouTube TV, Tubi, Pluto TV and Disney+ show their own pages there. New since `b3b4855222ae`:

- [Info in Player](lumo-player.md) says what a film plays as, such as 4K HDR10, with its sound and whether the server converts it.
- Hub has [a page with all streaming apps](../base/README.md#lumo-hub-as-an-input), and "Choose for Hub" puts them on the first page or takes them away.
- YouTube and YouTube TV open in Cobalt, the TV's own program for them. Pluto TV opens in the TV's browser.
- Protected films in the browser do not start with this package: the TV does not mount `/protected`, and the code that does came later, with `049e1ab2`. [`look`](../streaming/src/look.rs) lets somebody who
  cannot see the TV read the browser's messages and see the page.

Base, Hub, Player, `lumo-net`, `lumo-start`, `lumo-update` and `lumo-streaming` changed. Everything else is byte for byte as installed, `lumo-web` too, so an entry for
Lumo's own engine stays hidden. The folder `streaming` beside the package has 33 links. YouTube and YouTube TV also need Cobalt's image, which
a new file of `tools/streaming_parts.py` brings back through `lumo-start parts`. Without the image they are not in Hub.

In closed guests a film from USB showed Info and played on, and the new page and its choice worked with a hundred made-up apps, both with the
same Player and Hub built from `738dd495`. The package itself then started, and a page of our own opened in the TV's browser from the new page,
took three keys, played a film and closed after 0.7 s. No protected film and no page of YouTube has run with it. The guest had none of the maker's
signed programs.

**Replaced** `b3b4855222ae`, on the TV since December 31, 00:39, before it `c7db3b347bfb`, with the new Web Engine `1f6ad788b166`. Built from `f9a02515`. Only for the reference TV,
because it has Add a Phone. New since `c7db3b347bfb`:

- Prime Video and Tubi open from Hub in the TV's own browser, which Lumo closes in. For this the TV also needs two things that no
  release has: the folder `streaming` beside the package as `/data/lumo-extras/streaming`, and the parts of the original that are gone from
  the TV, through `lumo-start parts` with the file of `tools/streaming_parts.py`. Without the browser and its libraries, Hub shows no such app.
- The Web Engine can open the website of a web app, and `lumo-net` keeps such a website and the streaming browser away from the home network.

Base, Phone Control, `lumo-start`, `lumo-net`, `lumo-web` and the program of Lumo Desktop changed, and `lumo-streaming` is new. Everything else is
byte for byte as installed. In a closed guest the package started, paired a virtual phone, installed the new engine and opened a streaming
app from Hub, with the first picture after 2.5 s. Home closed it after 0.7 s. The page itself stayed black there: the test page was on
the TV's own address, and by its rules the new `lumo-net` keeps the browser from there. So keys, a film and a page from the network have not run
with this package. Keys and a film without protection ran in an earlier guest with the older `lumo-net`. No protected film has run.

Seen on the TV with the page of each service, without an account: Prime Video had its first picture after 3.5 s and then asked for Amazon's
own player at port 4567, which nothing serves yet. Tubi had its first picture after 3.3 s, played its opening video (720p, 24 pictures per
second, 71 of 72 shown) and, after OK, a second one at 480p, with the keys of the remote. Changing the input ended it and Cast came back. What
the pages look like was not seen, because nobody was at the TV and Lumo has no picture of its screen.

**Switch the TV on before every update**, with `lumo-cli key power-on`. In standby the release stays on trial, and `web/install.py` then refuses the
engine with "expected the matching settled Hub release".

A release with a new engine goes on with `start/alone.sh root@TV update FOLDER`, without `--from`, and then `web/install.py root@TV FOLDER
--upgrade`. Without a new engine it is `start/alone.sh root@TV update FOLDER --from INSTALLED/release.tar`, where `INSTALLED` is the folder of the
release on the TV, and nothing for the engine. The folder `streaming` beside it has 11 links that have to come along.
`tools/streaming_put.sh root@TV FOLDER/streaming` brings it, and an open Hub shows new apps only when it opens again. In a closed guest that
was enough for the two apps to stand in Hub.

**Installed and kept** `c7db3b347bfb` with the same Web Engine `6e339987bf8d` and the same desktop image, December 30, 2026, 22:52 PST.
Built from `0ceef73a`. The release before it is `39fe327d0157`. The fixed fallback remains `2f4561eaaa97`. HDMI-5 came back by itself, with
1080p120 12.9 s after the start. Only for the reference TV, because it has Add a Phone. New since `39fe327d0157`:

- [Web apps start faster](changes/web.md#where-the-start-of-a-web-app-goes), because the Web Engine is checked and read when Hub opens.
  To be read on the TV: "Web apps got ready ahead" and "Web app: first picture after" in the log.
- [A paused desktop leaves the memory](desktop.md#leaving-the-memory) when it gets short, instead of closing. Base and `lumo-desktop`
  belong together for this. To be read on the TV: Base's lines "Desktop has left the memory" and "Desktop is back in the memory", with MiB and ms.
- [An update closes a desktop](desktop.md#turning-the-tv-off) without unsaved work by itself, and only unsaved work refuses it. This needs
  the new Base and `lumo-start`, so it works from the next update on.

Base, `lumo-desktop`, `lumo-start`, `lumo-update` and `lumo-web` changed. Everything else is byte for byte as installed. In a closed guest the package
opened HDMI-5, paired a virtual phone, installed and verified the same engine, and played a film from USB in Player with a pause of ten seconds,
a jump and the end. Input, Menu and the page Web Apps opened. A small web app of our own opened from Hub, 1.8 s after OK the first time and
0.8 s the second. The guest started directly with the new version. The update from `39fe327d0157` ran on the TV at the first try and took 82 s.
A second closed guest ran the package with the real desktop image and [a whole `deploy` while the desktop had left the memory](desktop.md#checked-so-far).
Unsaved text refused it and was still there. Without unsaved text the desktop came back, closed, and the next release ran 17 s after the order.

**Replaced** `39fe327d0157` with the same Web Engine, on the TV from 21:57 to 22:50 PST on December 30, 2026. Built from `22a74d41`.
The release before it is `9aa2726e6e5c`. The fixed fallback remains `2f4561eaaa97`. HDMI-5 came back by itself, with 1080p120 13.2 s after the start.
The TV first refused the update because Lumo Desktop was paused, and took it after the owner had closed it.
[Six 4K films](lumo-player.md#a-check-of-4k-on-the-tv) in HEVC and VP9, up to 60/s with HDR10 and 80 Mbit/s, then played from USB in Player with no picture left out.
Only for the reference TV, because it has Add a Phone. New since `9aa2726e6e5c`:

- [Web apps from a USB drive](../web/README.md#install-an-app-from-a-usb-drive), under System, Apps, Web Apps. Base and `lumo-web` belong together for this.
- Player offers ChaCha20 first for films over HTTPS (the owner's Jellyfin server still chooses AES), keeps up to 48 MiB ready, and a pause no longer ends a film with a very high bitrate.
- Player accepts a 4K film whose encoder filled up the last rows, 2160 visible of 2176 coded.
- [Player's title page](lumo-player.md) says what picture will arrive when the server converts it.
- The menu keeps its first page ready on HDMI and Chromecast, and the page for the order of a library fits without scrolling.

Base, Player, `lumo-web` and `lumo-desktop` changed. Everything else is byte for byte as installed. In a closed guest the package opened HDMI-5,
paired a virtual phone and played a film from USB in Player, with a pause of ten seconds, a jump and the end. Its `lumo-web`
installed the same engine and verified it, and Input, Menu and the page Web Apps opened. A film in 4K, a film over HTTPS and Lumo Desktop did not
run with the package. The guest started directly with the new version. The update from `9aa2726e6e5c` ran on the TV at the first try and took 81 s.

**On `main` and in no package yet:**
A web app's package can name [the website of a service](../web/README.md#install-an-app-from-a-usb-drive) with `opens`. The menu shows
it before the installation. The viewer goes there with [the next engine](changes/web.md#the-page-process-starts-early-and-an-app-can-open-a-website). No package has it so far.

The TV can get [web apps from the Internet](../web/README.md#get-an-app-from-the-internet): a signed list, under System, Apps,
Web Apps and in Hub's App Store. The rows are only there while the list has something for this TV, and the TV asks when somebody
opens one of the two pages. The list has no app yet. Base, `lumo-web` and Player belong together for this. Before the first package
with it, the key of the list has to be made and its public half committed in `web/list.pub`, which is still empty. Nothing is published yet.
In a closed guest with a throwaway key, a small app of our own and a local server in GitHub's place, the store had no such row without
a network, with a list of another key and with an empty list. It appeared with the first app in the list. The TV installed the app,
updated it, opened it both times, refused an older list, and said that it can't reach the apps when the network was gone.
The download itself also worked from GitHub, on the computer. A full storage was not tried with it.

**Replaced** `9aa2726e6e5c` with the same Web Engine, on the TV from 18:32 to 21:56 PST on December 30, 2026. Built from `ce4c60fa`.
The release before it is `def49b8095b7`. The fixed fallback remains `2f4561eaaa97`. HDMI-5 came back by itself, with 1080p120 13.1 s after the start.
Only for the reference TV, because it has Add a Phone. It took the place of `da87d665e288`, which was never installed.
The owner's episode of 1920x804 with such dots, refused before, played 47 s from Jellyfin in Player with no picture left out.
The owner then watched a full show in Player without a fault, and the new order of a library works with the real server.
**Lumo Desktop is installed** since 21:09 PST, with the image `774d467ac60d`. It went over the owner's SSH instead of a USB drive: the image first,
its stamp last, and `desktop_verify` found every byte right. The owner opened it from Hub at the first try. It used 290 MB of its 482 MB with
programs open, and 373 MB of the TV's memory stayed free. **Install From USB** itself has not been used on the TV yet.
The owner's Bluetooth keyboard, which was refused before, pairs and types.
In a closed guest the package's own programs opened HDMI-5, paired a virtual phone and played a film with such dots from USB in Player, with
pause, a jump and the end. The desktop part [passed with `da87d665e288`](desktop.md) and is the same here. Both guests started
directly with the new version. The update from `def49b8095b7` ran on the TV without a retry.
Player's new lists have not run in a guest. On the page for the order, one choice is below the fold until `2b5e6d63`.
New since `def49b8095b7`:

- [Films whose dots are not square](changes/player-install.md#a-film-whose-dots-are-not-square) play. The owner's episode of 1920x804 was refused before.
- Player shows [a whole library as one list](lumo-player.md), and sorts films and shows like Jellyfin.
- [Lumo Desktop](desktop.md)'s program, for the first time. The desktop's image is not in a release and is installed separately.
- A sentence with the way back for [a cast film that shows no picture](changes/cast.md#a-film-that-never-begins) for 30 s.
- Phone Control asks a phone to send its text again when too much is waiting.

Base, Player and Phone Control changed, and `lumo-desktop` was added. The starter differs only in shared code for very long
answers, which it never sends. Everything else is byte for byte as installed.

**In `39fe327d0157`:** [web apps from a USB drive](../web/README.md#install-an-app-from-a-usb-drive), under System, Apps,
Web Apps. Base and `lumo-web` belong together for this (`PART=web` for the second), and the engine stays. One guest start with virtual
drives and a small app of our own refused a foreign signature, then installed, opened, updated, turned off, turned on and removed the app.

**Replaced** `def49b8095b7` with the same Web Engine, on the TV from 17:03 to 18:31 PST on December 30, 2026. Built from `42f6eda0`.
The release before it is `2bed783b341e`. The fixed fallback remains `2f4561eaaa97`. HDMI-5 came back by itself, with 1080p120 13.0 s after the start.
Only for the reference TV: the owner allows Add a Phone in its builds (`897e67fc`).
**Not seen on the TV yet:** whether HDMI-5 answers a computer that starts beside another input (`051b`), the owner's Bluetooth keyboard,
and an upright film on the real graphics chip. New since `2bed783b341e`:

- HDMI-5 leaves a computer 60 s to start and answers it while the TV shows something else.
- Bluetooth mice and keyboards with descriptions that were refused, one more try for a lost link, and the reason of a failed pairing in the log.
- Films that were filmed upright, turned by the graphics chip. Base, Player and the Web Engine's renderer belong together for this.
- System with eight rows, and everything about phones on one page.
- For the desktop, which is not in it: the question about unsaved work, installing it from the menu, and the phone's touchpad and keyboard.

The starter, the USB updater, Hub and Cast are byte for byte as installed. One guest start with the package's own programs opened the menu
and System, changed between HDMI-5 and Hub, and answered a phone. Another showed the code
of Add a Phone and paired a virtual phone. No faults in the kernel logs. The new renderer was not run in them. It drew
a turned film in the earlier guest of `442ba85f`, on a stand-in for the graphics chip.

**Replaced** `2bed783b341e` with Web Engine `564b79e5e363`, on the TV from 15:32 to 17:03 PST on December 30, 2026.
The release before it is `0eedca2cfeaf`. The fixed fallback remains `2f4561eaaa97`. HDMI-1 came back
at 4K60. Built from `729cd16` and the exception of `6b5c32c`. Only for the reference TV, because it has
Set Up a Phone. The first pairing with the owner's phone worked at 15:51, with Wi-Fi off on the phone. The Library Access question
and page still need a look on the panel. New since `9ac5c264bc1b`, whose trial a full restart had ended:

- An update keeps itself after ten minutes with two of picture.
- A device that sends no picture gets its cards again, and the input stays over a restart.
- Set Up a Phone over Bluetooth.
- The rules of `lumo-net` for the desktop's users, and the Network page without a drop counter.
- The desktop's card and page, out of sight without a desktop.

One guest start with the package's own programs showed Hub and a code, and paired a virtual phone.
No faults in the kernel log.

**Not kept** `9ac5c264bc1b` from `31aa927`, a Base update for
`0eedca2cfeaf`. It adds the permission question as the headline, shorter
hints (`59cea4f`) and [updates that confirm themselves](alone.md#an-update-from-the-menu)
(`a8c635b`, `f7d44dc`). Base, the starter and the USB updater changed.
Everything else is byte for byte as installed. Built with
`PART=base-phone-updater BLUETOOTH_ACTION=update`.

- Trial timer — the real path ran once in a throwaway guest with patched
  times of 72 s and 3 s. The starter's own child, on its private mount,
  kept the trial at 72 s. The new release became current, the old one was
  gone and Software Update showed no trial. The full 24 hours and the
  hour of picture have not been run anywhere.
- The package started once in a closed guest. The standby update took
  73 s, 80 s including checks. The page said "On trial · about 24 h left"
  with **Confirm Now** and **Go Back**. The question filled the headline
  and **Not Now** left access off. No faults in the kernel log. HDMI signal,
  soundbar, sign-ins, Bolt and the Wi-Fi transfer were simulated.
- A full restart during the trial at 14:00 on December 30 brought back `0eedca2cfeaf`.
- Web Engine — engine `564b79e5e363` came to the TV with `2bed783b341e`. It adds the
  [new library, the launcher and the fonts](changes/web.md#the-next-engine) to `ccfba74798db`.
  Its guest passed with system `13731e8ae058`. It did not open apps or scroll faster there. No film was played. Without
  the base's film socket a page has [no video element](changes/web.md#the-next-engine), also on the TV's engine. It stays like this.
- WebKit — the recipe gave the [earlier library on the TV](../web/gpu/tests/wpe-build/README.md#the-library-on-the-tv)
  `339cff2b…` byte for byte from an empty folder. The one in `564b79e5e363` is `39709566…`,
  which adds the [Dolby Vision limit](../web/movie/webkit-vision.patch) for profile 5 and the
  [start change](../web/gpu/tests/wpe-build/webkit-network.patch) that the desktop browser needs.
- Bluetooth QR pairing — works on the TV with the owner's phone since December 30, 2026, 15:51: code at 1150 s after
  the start, question at 1193 s, allowed at 1205 s. Then 696 requests got 696 replies over Bluetooth (4 unsupported), the slowest in 218 ms.

**Reference TV.** Check the current owner instructions and the
[board procedure](board.md#when-a-change-is-allowed) before any
hardware access. Keep the guest headless and use silent fixtures
during quiet tests. Session permissions stay in the private log.

**Installed before** `0eedca2cfeaf` from `c3fd2cd`, December 30, 2026.
The standby update from `565e769e8095` took 84 s, 96 s including checks.
One wake and manual confirmation. All 24 files and three links matched.
All three sign-ins stayed in place. No faults appeared in the available log.
The TV stayed awake on HDMI-5 at 1080p120 SDR with low latency on.
Both Bluetooth switches ended off. Volume and mute were unchanged.
The fixed fallback remains `2f4561eaaa97`. Web Engine did not change.

**Input on the reference TV.** The test mouse delivered 618 of 618 reports.
The longest sender and receiver gaps were 17.604 and 59.914 ms.
In a separate search with a 16-byte test name, the reader discarded
363 single bytes after full packets and none elsewhere. Across 2,266
events there were no length mismatches, partial records or retries.
The receiving endpoint still reads 16 bytes at a time.

**[Touchpad](phone-api.md#touchpad) on the reference TV.** One request at
a time. Each drag lasted ten seconds. Gaps in ms are median / p95 / longest.

| Link | Moves delivered | Sender | Reply | Displayed position |
| --- | ---: | --- | --- | --- |
| Wi-Fi | 160/160 | 62.579 / 62.595 / 62.603 | 60.362 / 90.148 / 90.720 | 19.991 / 39.995 / 50.187 |
| Bluetooth | 100/100 | 91.033 / 134.992 / 155.969 | 91.031 / 134.993 / 155.972 | 20.009 / 50.009 / 89.977 |

**[Library Access](lumo-player.md#library-access-for-phones).** In the isolated
guest the app exercised permission, an early OK, lists, search, covers,
resume, replacement, albums and revocation. A lost reply or a closed app
still produced one start. On the TV the test stopped before the question
and permissions page because a temporary Bluetooth entry outlasted the
24 s check. It cleared on its own. Allow up to 40 s next time. Both pages
still need a look on the real panel. No playback on the TV in this visit.

**Earlier release** `04bb6f53ec57` from `94dc30b` updates
the Player movie reader. [Thirteen Immich titles](changes/player-install.md#checking-thirty-home-videos)
passed the container check and stopped at later checks. Four of
30 offer Play. Both sign-ins saved, Web Engine `ccfba74798db`
unchanged. No pending trial. HDMI-5 1080p120 SDR, low latency on.

**Previous release** `2c7267c6f9cb` from `23efc89`. On the TV,
[Jellyfin](changes/player-install.md#browsing-and-playing-from-a-signed-in-jellyfin-library)
opened films, shows, seasons, episodes and album tracks. A short
film played at 1080p24 with 901 pictures shown and zero left out
before Back. Large music libraries hit the item or time limit.
The [HDMI-1 count](hardware.md#first-recognition-on-the-main-chip)
rose during the first successful signal query. No further timing
work unless picture problems arise. The ARM guest checked
[SubRip](changes/player-install.md#subrip-files-beside-usb-movies).

**Previous release** `bb682e393827` from `6c4f5c8`. The
[USB guide](lumo-player.md#usb-drive) shows the picker and folder
controls. A [4K PNG](changes/player-install.md#fitting-a-4k-png-from-usb)
opened in the ARM guest. Physical USB file playback needs separate
media. The [first guard count](hardware.md#first-recognition-on-the-main-chip)
preceded recognition of HDMI-1. No playback on the reference TV
in this check. Back on HDMI-5 at 1080p120 SDR with low latency on.
Both sign-ins retained, Web Engine `ccfba74798db` unchanged.
No pending trial.

**Previous release** `84e9ca364d32` from `99751bd` includes
[USB albums with subfolders](changes/player-install.md#usb-albums-with-subfolders)
and [the first signed-in Jellyfin page](changes/player-install.md#receiving-the-jellyfin-shelves-together).
Continue Watching opened in 1,223 ms. Back restored the source.
Both accounts saved, Web Engine `ccfba74798db` unchanged. HDMI-5
1080p120 SDR with low latency on, no pending trial. A separate
media drive is still needed for physical USB file playback.

**Previous release** `0b869a9e010c` from `1eaf959` includes
[progress on covers and numbered USB files](changes/player-install.md#progress-on-player-cards).
The guest opened JPEGs on [four older formats](changes/player-install.md#older-usb-formats).
[Continue Watching](changes/player-install.md#the-progress-pages-on-the-reference-tv)
opened and both Back steps restored focus. Both sign-ins remain.
Starter, USB update option, Web Engine and fallback unchanged.
No pending trial. The [first HDMI-1 guard count](hardware.md#first-picture-after-starting-on-hdmi-5)
came before the stable signal report. HDMI-5 1080p120 SDR, low
latency on. Use a separate drive for physical media checks.

**Previous release** `c4087d252c5a` from `126831c`. Player adds
[JPEG orientation and compatible MOV files](changes/player-install.md#camera-media-in-the-arm-guest-and-on-the-tv).
Both accounts retained. A real photo opened in Immich and Back
restored the tile. The guest took 118 of 120 decoded MOV pictures.
The same video sent to Cast on the TV showed 120. Use a separate
drive for physical file tests. HDMI-5 1080p120 SDR low latency on,
Web Engine unchanged, no trial pending.

**Previous release** `8ef7fd46b6e7` from `c34927c`. Player adds
[USB music formats](changes/player-install.md#music-files-on-usb).
Guest playlist completed. TV kept the update, both sign-ins
and Web Engine. No trial pending. HDMI-5 1080p120 SDR low latency
on. The TV still needs a separate media drive to check file playback.
The [paused VP9 jump on Cast](changes/movie-completion.md#the-paused-vp9-jump-on-cast)
finished with the same one-millisecond shortfall as the previous
Player timeout. Check the title's final action separately.

**Previous release** `d5470c83c14f` from `ac4761f`. Player and
Base changed. [USB Drive](changes/player-install.md#usb-drive-as-a-source)
appeared after Jellyfin and Immich. One FAT32 drive, four categories,
zero writes. Back released it. No file opened on this drive.
[VP9 end comparison](changes/movie-completion.md#an-isolated-final-timestamp)
included. Both accounts saved,
Web Engine `ccfba74798db` unchanged. No pending trial. HDMI-5
1080p120 SDR low latency on.

**Previous release** `05f2243f755e` from `d3b9e51`. Only Player
changed. The [previous sample refusal](changes/player-install.md#returning-to-three-previously-refused-titles)
reached Play after the timing fix. One AVC film was too tall
for the chip, and one MP4 failed to open. Title checks only.
Both accounts saved. No pending trial. Web Engine `ccfba74798db`
unchanged. HDMI-5 1080p120 SDR low latency on.

**Previous release** `0bc0712791bb` from `1d58081`. Only Player
changed. A [real Immich video](changes/player-install.md#one-home-video-through-the-last-picture)
finished with 95 of 95 pictures counted in Play Without Sound.
Ten other titles stopped before Play. Five sizes, four containers
and one sample check. The memory guard rose once during the visit.
Both sign-ins and Web Engine `ccfba74798db` remain. HDMI-5
1080p120 SDR low latency on. No pending trial.

**Previous release** `6ee0ad6602b4` from `695fe97`. Player opens
at [Choose a source](changes/player-install.md#source-selection-with-two-real-servers).
Jellyfin and Immich opened on the first try. Album browsing and
a real full-screen photo worked. Five short videos stopped before
Play. Check what prevented the title from opening. Both sign-ins
and Web Engine `ccfba74798db` retained, no pending trial. HDMI-5
1080p120 SDR with low latency on.

**Previous release** `2f897d4258f1` from `28f9818`. The
[reference TV](changes/player-install.md#two-signed-in-libraries)
uses Lumo Player for Jellyfin and Immich. Both are signed in.
Keep both accounts intact. Use disposable accounts only in the lab.
Litefin and Immich Lite were removed. The installed list shows two
apps. Web Engine `ccfba74798db` and the other Web app remain.
HDMI-5 1080p120 SDR, low latency on. No pending trial.

**Previous release** `d3581bef086b` from `00f4d15`. Base changed.
On the [VP9 seek](changes/movie-completion.md#vp9-pictures-before-the-seek-target),
the display reported one waiting and the last timestamp one
millisecond below the submitted time. The title still offers
Resume after the end. The previous `95079e2568e0` required
zero waiting. The Web Engine remains `ccfba74798db`. HDMI-5
1080p120 SDR low latency on. No pending trial.

**Previous release** `d64ff51d8f74` from `6f961f1`. Only Player changed.
The [last position on the TV](changes/player-install.md#saving-the-last-media-time)
is now 18.000 s on an 18 s movie. The previous release reported
18.233 s. Chapters and HDMI returned to the requested position.
Test viewer signed out. HDMI-5 1080p120 SDR, low latency on. No
pending trial. [HDMI-2 with no signal](hardware.md#first-picture-after-starting-on-hdmi-5)
left the guard count at zero. Live 4K on HDMI-1 raised it to one.

**Previous release** `b8738c5a531c` from `6b30f17`. Only the
Web controller changed. [Litefin was then updated](changes/web.md#updating-litefin-on-the-existing-web-engine)
with the existing engine, server and login policy. Verified
all three Web apps and the paired list of four apps. Litefin
and native Lumo Player are both enabled. HDMI-5 1080p120 SDR,
low latency on. No pending update. No Litefin account or playback test.
Native [Player chapters and HDMI](changes/player-install.md#chapters-and-hdmi-on-the-tv)
returned to 11 seconds exactly on a temporary server.
The [first HDMI-1 visit](hardware.md#first-picture-after-starting-on-hdmi-5)
raised the memory guard count once. A later first Cast visit
left it at one.

**Previous release** `8f89b7892d3d` from `85f9066`. The new
[Player catalog checks](changes/player-install.md#choosing-the-jellyfin-picture-before-requesting-it)
can skip an unsuitable edition before the first stream request.
Base uses the earlier menu writer with the fast Settings opening.
The installed list reported all four apps. Player is enabled
and unlocked. HDMI-5 1080p120 SDR, low latency
on. No pending update. Cast and Web stayed the same.

**Previous release** `41dabb806673` from `9a7e72b`. The
[packed writes](changes/menu-rows.md#result-with-packed-driver-calls)
had three long intervals on the second Down. All targets and
1,440 movie frames counted. The next update restored the previous
writer. HDMI-5 1080p120 SDR low latency on,
no pending trial. No change to the Web controller.

**Previous release** `92df3b35e5df` from `3463f74`. [First Settings
opening](changes/menu-rows.md#the-first-separate-frames-on-the-tv)
during 4K60 playback waited 17 ms for rows, previously 235 ms.
All 15 opening steps took one refresh. Seven of 17 took two
on the first two Down presses. All 18 targets and 1,440 movie
frames counted. Input and Exit twice on HDMI-5 gave 40/40 single
steps. No panel timing yet. The memory guard rose once on the
empty Cast page and stayed there. HDMI-5 1080p120 SDR, low
latency on. No pending trial or Web package change.

**Previous release** `bf8762814b4a` from `0600ff9`. Player now
offers **Find Servers → Use Litefin Address** when Litefin is
enabled, unlocked and configured for HTTPS. The [actual TV](changes/player-install.md#the-configured-choice-on-the-tv)
showed the offer, retry and manual entry in order by focus read.
The isolated HTTPS check reached a signed-in library. The TV
remains signed out. HDMI-5 restored, 1080p120 SDR, low latency on.
Base is back to one pixel comparison path. No Web package change.

**Previous release** `d659bb402b6c` from `6d24113` used normal
AVC reporting. The [menu comparison](changes/menu-rows.md#first-4k-visit-with-whole-block-comparisons)
counted all 18 keys and 1,440 pictures. The first two movements
remained slow. The independent writer experiment ended there.
[Find Servers](changes/player-install.md#finding-a-server-behind-a-proxy)
received a local reply with a test responder. Without it the TV
found no local servers. Review of a Litefin address passed the
isolated library visit.

**Previous release** `b23a9ba462ec` from `3a0729d` kept the
picture in place through the [seek and return](changes/cast-presentation.md#a-single-placement-through-the-seek-and-return).
The one unaccounted picture out of 240 spanned the 12 s quality
change. Zero marked omitted. The regular menu write threshold is
back. The private timing option was removed in `d659bb402b6c`.
HDMI-5 restored at 1080p120 SDR, low latency on.

**Previous release** `ef73e1adf61a` from `f750810` removed a
174.594 ms placement at a forward seek. A [new placement on the
return](changes/cast-presentation.md#the-return-from-the-higher-resolution)
and five omissions occurred on that build. [Sharing more menu writes](changes/menu-rows.md#result-on-the-tv-with-shared-writes)
showed no clear gain over 4K playback. All 1,440 pictures and
the four keys counted. The set returned to HDMI-5 at 1080p120 SDR
with low latency on.

**Previous release** `eb5d6195f17a` from `a1a020e` keeps the
last accepted movie position during small page movements.
[Four resolution switches](changes/cast-presentation.md#the-page-and-the-decoder-change-size-at-different-times)
on the TV needed no placement calls. Both clips finished with 432
decoded and 430 shown, no reported omissions. Two pictures per
clip remain unaccounted for.

**Previous release** `1e5b2454a487` from `8eadb1e` kept movies
in place across small changes in the fitted picture. On the TV
[the page moved earlier](changes/cast-presentation.md#the-page-and-the-decoder-change-size-at-different-times).
The [shorter buffer test](changes/cast-streaming.md#a-shorter-forward-buffer-on-our-own-page)
removed two repeat downloads in the guest. Playback still stalled.

**Previous release** `8debfe12f36f` from `8d2444b` limits the
area repainted when Settings help fades. All 1,440 video frames
and all 18 keys counted on the [4K60 walk](changes/menu-rows.md#first-4k60-visit-with-letter-bounds).
The first two Down presses still missed refreshes. Earlier than
five seconds, the opening also waited for rows. The set returned
to HDMI-5 at 1080p120 SDR, low latency on.

**Previous release** `c4b5ddbd0bcd` from `910cbea` added
[protected sound](changes/cast.md#first-licensed-test-with-an-aac-track).
In the one silent licensed visit the playhead reached 25.133 s
and stereo frames queued advanced. Five pictures omitted, no
reported clock waits. Appearance, audible quality, sync and
subscriber playback remain open. Use video-only fixtures while
quiet testing continues.

**Earlier release** `3b77b8530a63` includes the [narrow strip
comparison](changes/cast-portrait.md#comparing-a-narrow-strip)
from `6970533`. The short and long upright films still missed
pictures in software. A silent 606 × 1080 version reached 240/240
on the hardware decoder.

**Paired app list.** The Android remote and a fresh
[read-only CLI session](phone-api.md#installed-apps-in-lumo-cli)
each found Player and three Web apps on this TV.

**Previous release** `0b708a46137f` includes the [decoder handback
fix](changes/cast.md#when-the-helper-exits) and [Cast overlay
measurements](changes/cast-portrait.md#the-last-visible-controls)
from `1b49783`. The TV kept the update and returned to HDMI-5 at
1080p120 SDR. Web Engine `ccfba74798db` remains enabled.

**Earlier release** `c692b4831a3e` includes Base and Cast from
`7c6d926`. The TV played [a licensed H.264 test film](changes/cast.md#first-licensed-test-film)
through its existing receiver with a public test licence. The clock
and decoder advanced. Panel appearance, protected sound and subscriber
playback still need verification.

**Earlier release** `08c2aaaacdfc` installed matching Base, Player
and both update programs. [Back while signing in](changes/player-install.md#back-while-a-code-is-pending)
passed with a slow server in the ARM guest. The set kept the update
and listed Player with three Web apps. The owner's Jellyfin setup
remains unconfirmed.

**Earlier release** `141d1880ebd3` includes the [Player setup and
paired app list](changes/player-install.md#opening-player-from-installed-apps).
The reference phone opened Player from Installed apps on the TV. Web
Engine `ccfba74798db` remains enabled.

**Earlier release** `6c2cc6636c3c` adds the [Resume
selection](changes/player-install.md#resume-on-return-to-a-title),
[one OK to confirm a suggested address](changes/player-install.md#confirming-a-discovered-address),
mixed folders, rear Input dismissal, Cast timings
and [conversion during a film](changes/player-install.md#a-larger-sequence-after-playback-begins).
The ARM guest [recovered a converted film, skipped an unreadable song
and resumed a book](changes/player-install.md#interrupted-films-albums-and-audiobooks).
This build also includes posters, automatic picture selection on
inputs without a saved mode and TV settings repairs. It includes [picture tips for the current input](changes/menu-rows.md#picture-tips-for-the-current-input)
and [Cast audio after quick seeks](changes/cast.md#arm-check-of-cast-audio-after-seeking).
[Phone Control](phone-api.md#a-temporary-error-reading-paired-devices)
now retries a temporary failure to read the saved phones. It also
refreshes discovery when the subnet changes. Base includes [Set Up a
Phone](phone-api.md#pairing-a-phone) and keeps [HDMI format checks](changes/film-sound.md#repeated-hdmi-format-changes)
active on return from Player. The [music test](changes/film-sound.md#switching-between-a-film-and-a-song-in-player)
checked both virtual outputs. [Hub](changes/hub.md#recognizing-an-installed-package-and-its-update)
identifies the installed app and the offered update separately.
A paired virtual phone saw all five app states across installation
and removal. Player [reopened a shortened conversion](changes/player-install.md#a-conversion-that-ends-cleanly-but-too-soon)
and saved the display time after the interruption. The
single update from `141d1880ebd3` changed Base, Player, Hub, Phone
Control and the Cast launcher and library. The TV kept it on December 29
after one restart. HDMI-5 returned at 1080p120 SDR. The paired client
read a complete list with Player and three Web apps in 55 ms.
Web Engine and the installer stayed in place. The [Web viewer changes](changes/web.md#a-key-or-a-sign-in-crosses-a-reload)
have host evidence only. Physical checks remain open.

**The Player update** includes Jellyfin chapters, watched
state and Recently Added, plus [Navidrome and Immich](lumo-player.md#a-music-server-in-development).
The [matching update](lumo-player.md#matching-the-player-update)
also adds [Skip Intro](lumo-player.md) and
[return to a film after HDMI](changes/player-install.md#returning-after-a-change-of-input).
[Profile 5 films](changes/player-install.md#dolby-vision-through-jellyfin)
now use a compatible edition or server conversion in Player.
The [Jellyfin version checks](changes/player-install.md#saving-a-position-from-another-client)
also cover a position saved on another client and the selected
audio and subtitles. These results are from an isolated server.
The [longer wait for a Web app to start](phone-api.md#waiting-for-a-web-app)
has passed on the computer. The [Shortcuts page](phone-api.md#apps-on-the-shortcuts-page)
also shows apps from the TV directly below saved buttons. Later
Android work recognizes [services seen running](phone-api.md#smartcast-after-hdmi).
The [partial list repair](phone-api.md#when-part-of-the-app-list-is-missing)
has the matching Base on the set. The new phone changes await installation. [MP4 timing and seeks](changes/player-install.md#seeking-inside-the-last-image),
[HEVC changes during a film](changes/movie-completion.md#hevc-color-processing-across-a-format-change)
and the [first Settings and Input openings](changes/menu-rows.md#first-use-of-the-lower-frame)
have development checks only.
[Last Search](changes/player-install.md#returning-to-the-last-server-search)
keeps Jellyfin results after a failed connection. The
[Quick Connect check](changes/player-install.md#a-server-with-quick-connect-turned-off)
also covers a server that cannot issue a code. The development
[keyboard](changes/player-install.md#replacing-a-server-address)
can clear a suggested address before a paste.
[Original VP9 pictures in Player](changes/player-install.md#original-vp9-in-player)
passed file and server checks. Verify playback on the TV.

**Litefin** has browser checks for
[Back through track menus](changes/web.md#back-from-a-litefin-track-menu),
[Pause during audio changes](changes/web.md#keeping-pause-when-switching-litefin-audio),
[caption changes on a held picture](changes/web.md#changing-subtitles-on-a-paused-picture-in-litefin)
and [converting Dolby Vision](changes/web.md#dolby-vision-in-litefin).
[Earlier AVC conversion](changes/web.md#checking-the-avc-listing-in-litefin)
passed an isolated server test with accurate reference counts.
Back needs a later viewer. The other changes are in the installed
app and still need playback checks on the set.
The [native Player completion check](changes/player-install.md#finishing-a-film-after-a-jump)
uses a separate Jellyfin client and a test display clock.

**Fixed fallback** `2f4561eaaa97` is the known-good release for the
reference TV. Keep it across updates until the owner names another.
Use the [project rule](../AGENTS.md#one-guest-start-and-one-fixed-fallback).
Earlier release pairs below are historical measurements.

**Earlier Cast build** `52b9ec5eabc8` added [graphics supervision](changes/cast.md#graphics-supervision-after-startup).
Only the outside Cast supervisor still runs as root. Base manages
[the Cast visit](changes/cast.md#a-failed-cast-title-and-back).
The [draw timing trial](changes/cast-portrait.md#measuring-a-new-picture-with-and-without-controls)
is installed. The [first physical run](changes/cast-portrait.md#timing-on-the-reference-tv)
found the overlay in use even late in a twenty-second clip.

The [brief optical startup pause](changes/film-sound.md#optical-startup-pause-on-the-tv)
is a known issue. The viewer found both playback orders in sync
and deferred the pause. The signed first installer remains off the TV.

## Earlier playback control on December 28

The TV kept `912e792d46c0` at 06:08 UTC. Its exact rollback was `d19c101b0936`.
Only Cast changed. Sharing the controls buffer reduced time on the
socket to 32 microseconds. The TV drew 201 distinct pictures out of
240 on the upright film with AAC, up from 188 and short of the 230
target. The silent film has its own control of 204 on `00d2c3286dea`.
Web Engine `e349537def3c` remains enabled. HDMI-5 returned at 1080p120
SDR with low latency on and the original sound settings.

The [release issues](issues.md) distinguish guest tests, TV
counters and what was seen. On the December 28 run at 06:34 UTC the
owner filmed both VP9 clips through their ends. The [panel comparison](changes/movie-completion.md#panel-check-on-912e792d46c0)
matched both halves and the last pictures at 1440p60 and 2160p30.
Eleven early 4K motion comparisons were inconclusive. The recording
and all analysis copies were deleted. The [streaming comparison](changes/cast-streaming.md)
and [upright films](changes/cast-portrait.md) are still open. One
memory guard interrupt came on the empty Cast page before any test
film played. Older notes below apply to the versions they name.

## Playback work since December 28

The private handover records release sources, test commands and
outstanding work on the firewall, service permissions, menu updates
and settings. The December 27 handoffs below are historical records.
Check the current test slot before reaching the reference TV.

* **The chip's own video decoder is a requirement.**
  It [took 4K at 60 pictures per second on
  the TV](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard)
  at 16:25 UTC. Since 17:09 UTC the installed release plays Cast movies
  with it, H.264 up to 1080p60. The first real Casts from a PC at 17:18 UTC
  [showed every picture](changes/graphics-review.md#the-first-real-casts), also
  at 1080p60. HEVC with 10 bits and HDR10 are clean on the panel, too, with
  two switches of the decoder that Lumo sets since 20:27 UTC. Without
  them all counts were right and the picture was scrambled. So look at the
  picture and do not trust the counts alone.
* **60 pictures per second** is the owner's goal for the menu and Lumo Hub.
* **Emulator discrepancies** belong in the emulator checkout. Its decoder
  now includes the handoff patches. All previous sessions have stopped.
* **All the hardware.** The owner wants the whole chip put to use. See
  [the parts and what is still unused](hardware.md). The full list with its
  evidence is in `lumo-tv-vizio/docs/chip-hardware.md`.
* **The processor stays at 800 MHz.** The original never ran faster. Its
  video came from the chip's decoder. Lumo has to work well at this speed
  first. A higher one is [planned for later](roadmap.md#running-the-processor-faster).
* **The menu's timing is our own, not a copy.** The driver's waiting call
  reports a shown picture up to 10 ms late. The original hid that with a
  third picture buffer, which can show a key one refresh later. Lumo uses
  the call that returns at once, keeps the panel's time itself and asks
  the chip whether the picture was taken. Two buffers are enough.

The following observations describe the December 28 handover at 03:00 UTC. **A format counts
as good only when somebody or the camera has seen it.** On December 28 the owner
filmed eight films, and two of them that our counters called perfect had no right
picture:

* **4K Cast decoder counts** cover these streams. The owner's film with
  4K, 60 pictures per second, HDR10 and 28 Mbit/s: every picture and no wait,
  since 02:10 UTC also not in its first seconds. A film like a copied 4K disc, HDR10
  with 67 Mbit/s: 960 of 960 without a wait. HEVC with 24, 30 and 60, also in
  HLG, and VP9 with 2160p at 24 came without a lost picture.
* **Seen by the owner's camera and right:** 4K at 60 in HDR10 and HLG, 4K at 30, 4K
  at 24 in HDR10, and Dolby Vision in 4K at 24, which begins too bright for a
  second. The first picture of a film stands still for 0.3 to 0.6 seconds.
* **Dolby Vision above 30 pictures per second shows half a picture.** For a film the
  internal path has a measured ceiling of 30. The installed version now
  declines higher rates. Check that the sender offers a supported alternative.
* VP8 plays in the chip up to 1080p30. With 60 it shows every second picture and
  stays at most 0.3 seconds behind.
* DASH and HLS play, with changing sizes and rates, since 00:32 UTC also HLS with
  HDR10: 192 of 192 pictures.
* **Web playback counters progressed** for HDR10, HLG and Dolby Vision in HEVC,
  VP9 in 4K at 24 and VP8 in 1080p at 24, with counters only. Nobody has looked
  at them yet. See [what plays there](../web/movie/README.md#what-plays).
* **Films with sound in 5.1 play over Cast**: AAC, Dolby Digital, Dolby Digital
  Plus, Opus and WAV. The TV was muted, so nobody has listened to them yet.
* YouTube keeps every picture when an advertisement with 30 per second comes
  between a video with 60.
* **Earlier YouTube trials.** In 20 seconds at 1440p60 the TV skipped
  three groups of 19 to 30 pictures. Disabling the noise store alone
  produced green and gray even with 1,183 of 1,189 pictures counted.
  Lumo now pairs that change with the picture chip's low latency path.
  The local Cast tests above use this pair. Long playback in the
  actual service remains open.
* HDR10 and HLG over Cast showed every picture in 4K, with 24 and with 60 per second, as
  files and in lists.
* The Chromecast page is visible before the first movie. A cast changes the TV
  to Chromecast after 0.1 seconds and gives the input back 5 seconds after its
  end. It wakes the TV in Quick Start. Each has a switch in the menu.
* **Earlier interaction counters** varied with the page and startup load.
  Over HDMI 338 of 338 steps took one refresh, the menu over the Hub 216 of
  216, the Hub 724 of 726. Over a film in 4K with 60 and HDR10 it was 290 of
  294 for Settings and its pages, 90 of 90 for a single picture level and 60 of
  60 for the choice of the input. Settings [comes up from
  below](changes/graphics-review.md#menus-over-a-cast-movie) for that, as the
  owner chose. **The owner's recording says something else about the opening:** over
  his 4K film with 60, about 8 seconds after its start, Settings came up in six places
  instead of 14, with stops of 0.03 to 0.07 seconds. The base was late itself, while it
  still wrote the page into the screen memory. Nobody had read its counter in that run.
  The page is now [ready before the key](changes/menu-rows.md#the-first-page-ready-on-hdmi-and-chromecast), also after Hub. That is not on the TV yet.
* Cast movies change their size without black and seek in 35 ms. Cast pages
  move at 59.5 to 59.9 over a movie, 30 before.

Known faults of that release:

* **Dolby Vision in 4K at 60 is wrong**: the upper half of the panel shows raw colors, and
  the lower half keeps the last picture of the film before. The chip has no time for more
  at this rate, and the original accepted Dolby Vision only up to 30 per second.
* **H.264 with 16 reference pictures at 1080p** gave no picture in a TV
  probe. The installed Web fix declined it in the guest, where Litefin
  asked for conversion. The on-set refusal test was inconclusive.
* **HLS at 67 Mbit/s with six-second parts** stalled at 24 s.
  With [the same fragmented MP4](changes/cast-streaming.md#two-ways-to-play-exactly-the-same-fragments)
  the TV decoded 582 pictures via HLS byte ranges and 960/960
  when asked for the file directly. Seeking into the busiest
  part of the direct file led to eight clock stops in Base.
  The Cast page reported PLAYING throughout those stops.
* **Paid services over Cast remain unverified.** The first public
  film advanced with the licensed video path. Netflix and Disney+
  need their own [playback evidence](issues.md#release-blockers-and-hardware-limits).
* **No HDR from YouTube on the built-in Chromecast.** YouTube sends it as VP9 with
  10 bits, and the chip's decoder for VP9 has 8 (tried on the TV). HDR comes with
  HEVC and Dolby Vision, or from a player on HDMI.
* **Known limit:** in the first ten seconds of a Cast film in 4K with 60, the
  menu's focus on the page "Picture" moves at 60 only for half of its steps (38 of
  75), because the start of the film needs the processors and the memory.
* A film that changes its rate inside, for example from 24 to 60 with an advertisement,
  keeps the rate of its beginning and shows 24 of 60 pictures.
* H.264 films that stand upright (1080 x 1920, from phones) play since 02:47 UTC, with
  pictures left out: 198 of 240 in the emulator, not counted on the TV. The chip takes
  1088 rows at most, so the processors decode them. In VP9 and HEVC they play.
* Dolby Vision in 4K at 24 is too bright for its first second, and again after each
  jump. The cause is not known.
* YouTube's Cast page forgets a sign-in by its own rule. The phone hands its
  account over with each video.
* A cast needs up to 18 seconds from the change of input to the first picture.
  2.4 of them are Lumo's. The owner wants the formats finished first.

The [30 fps handoff](changes/30-fps-handoff.md) records the earlier
menu experiment. Use the [TV measurements](changes/menu-rows.md)
and the [open issues](issues.md) for the current work.

**December 26, 2026** · Build Lumo TV [from the ground up](board.md#from-the-ground-up)
in the emulator. Read the [project rules](../AGENTS.md) and [what may change and
when](board.md) first. Leave existing USB storage and the bootloader alone.

## Start here

This section records the December 26–28 work. Use the [current release](#lumo-tv-handoff)
and [issue register](issues.md) for the active build and outstanding checks.

The owner reports that the M60-D1 runs [Lumo as the only system](alone.md).
Use [the base](../base/README.md) for all current development.
`make test-base` checks it on a PC. The [order of the work](roadmap.md#finish-line)
names what is missing.

**Read the [graphics review](changes/graphics-review.md) before the next Cast or
menu change.** The [first step timings](changes/cast.md#reading-controls-outside-the-presentation-thread)
are now available. Do not treat the earlier 260–300 ms estimate as
a measurement of an individual page.

**The [CPU menu walk](changes/graphics-review.md#cpu-baseline-on-the-m60-d1)
is recorded.** Two focus moves missed no refreshes over 29 measured
intervals. Opening and closing the menu missed a refresh on all seven
intervals. The two page changes missed nine out of 20. Keep small updates
on the CPU and compare large animations separately. Use the private
`lumo-base graphics` read to measure changes without a helper on the TV.

**The [installed GPU panel](changes/web-graphics.md#settings-over-hdmi-5)
cut late opening intervals from 13 of 20 to one of 16** in the later
ten-key walk. Focus moves still missed none. Picture and Back used the
CPU and missed 12 of 16. Closing needs a separate check. The PC HDMI
sink and optical soundbar were muted and the TV speakers were off.

**The TV kept the [shared Cast picture transfer](changes/cast.md#shared-pictures-on-the-tv).**
The PC sent identical silent clips before and after one launcher update.
At 720p60 fresh exchanges rose from 285 to 370 of 600, or 19.86 to
28.17 per second. The last picture still arrived about three seconds
late. At 720p30 the player exchanged 247 of 300, up from 202.
The Web and GPU menu updates stayed installed. Both external outputs
remained muted at handback and the TV speakers stayed off.
Keep decoder lag and the cost of updating the controls separate.
The tests did not measure sound in the room or actual panel cadence.
The [Cast handoff at the owner stop](changes/cast-handoff-2026-12-27.md)
lists the unfinished control transfer and resolution checks.

The working Cast source also includes [earlier uploads and a second
set of textures](changes/cast-presentation.md#uploading-while-the-previous-picture-finishes).
The mixer saw 594 of 600 numbers in one disconnected guest. All 571
numbers shared with its control matched in the sampled pixels.
The player also [checks pending timing replies](changes/cast-presentation.md#which-clock-applies-to-a-newly-submitted-picture)
before deciding whether to ask the decoder to skip a disposable picture.
A timed-out display request prevents another page from being submitted.
These later changes stay separate from the transfer trial.

In the [native 720p guest trial](changes/cast-presentation.md#what-happens-after-picture-selection)
all 300 deadlines were regular at 29.97 fps, yet eight picture
intervals at the mixer lasted only one refresh. Keep the earlier
offer experiment out of a release. It could queue one extra picture
before Pause, seek or stop. The [rejected page check](changes/cast-presentation.md#keeping-a-rejected-picture-off-screen)
and the native windows were tested in disposable guests only.

HDMI-5 at 1080p, owner login, remote pairing and both Web apps were
verified afterwards. The PC clip server is closed. The standing rule
limited to this TV remains in place at the owner's request.

**Offline review, December 27.** Keep the existing Cast capability
answer. The [Level 3.1 trial](changes/graphics-review.md#level-31-in-the-disconnected-receiver)
blocked a working 720p30 MediaSource stream. A separate
[decoder test](changes/graphics-review.md#how-many-late-pictures-can-the-decoder-skip)
found that up to 199 of the 600 pictures can be skipped. Compare the
late-picture Pause fix independently of transfer and decoder timings.
For Web video, host tests cover dismissing overlays and returning from
Menu when the next picture is already waiting. These tests do not
establish playback in the installed Web apps.

The [first software trial](changes/cast.md#software-playback-on-the-tv)
finished with quiet audio and skipped pictures. The owner described
the sound as “Normal and clear” on the [audio replay](changes/cast.md#sound-level-correction).
The receiver starts normal media at 1.0. Sender changes last until the
receiver restarts.

In the guest, a [local stream](changes/cast.md#continuing-through-a-change-of-resolution)
reached 1080p and the last picture past six seconds. The working tree
also includes separate changes for [scaling](changes/cast.md#widescreen-scaling-in-the-emulator),
[smaller pictures](changes/cast.md#smaller-streaming-pictures) and
[late video fragments](changes/cast.md#waiting-for-video-at-startup).
Those experiments are separate from the installed
[graphics launcher](changes/cast-presentation.md#starting-graphics-with-the-receiver).
The GPU handles presentation. The decoder and sound path are unchanged.

The base also [logs what kind a restart was](changes/graphics-review.md#6-the-unexpected-restart),
see `base/src/restart.rs`. At each start it switches on
[protections of the kernel](roadmap.md#protecting-the-old-kernel), see `base/src/shield.rs`.
Both are on the TV since December 28, 2026. In a private guest a Cast playback with the
protections drew 298 of 300 pictures with both sounds right, against 297 without them.

`lumo-net` has a [firewall and fewer rights](../base/README.md#who-can-reach-the-tv), on the TV since
December 28. **A new Lumo program that listens on a port needs a line in `net/src/firewall.rs`,** or
nobody reaches it. The login, `lumo-cli`, the search for the TV and films cast from the PC work through
it. Lumo Remote, Home Assistant and a real phone's Cast have not been tried. If something cannot be
reached, the switch **Firewall** on the page **Network** or `touch /data/lumo-net/firewall-off` over the
login opens everything.

The [update from the menu](alone.md#an-update-from-the-menu) works in closed guests: refusing a missing
drive and a foreign signature, installing, discarding, one trial start, going back and keeping.
The program is `first/src/bin/lumo-update.rs` and the page is `start/src/update.rs`.
`start/alone.sh ... drive FOLDER RELEASE` signs a prepared release for the drive. Page and program are on the
TV since December 28, 2026. **No update has been made there from the menu,** and no real USB drive has been tried.

[Locked inputs](../base/README.md#locked-inputs) have a PIN in the menu under **Inputs**. That is in
`base/src/lock.rs`, `base/src/tv/locks.rs`, `base/src/settings/locks.rs` and `base/src/menu/lock.rs`, and
the keyboard has a layout for digits. It passed in a closed guest, also after power off. **Whatever
changes the input has to go through `Tv::show` or `Tv::wake`,** or it leads past the PIN. The apps in
Hub and Web have no lock yet, and nobody works on that. On the TV since December 28, 2026, where nothing is
locked until somebody chooses a PIN.

**To bring one of these to the TV by itself,** use `make build-base-update` or
[`make build-part-update`](alone.md#changing-one-part) with `PART=hub`, `network`, `phone` or `updater`. All start
from the release that the TV runs and keep everything else byte for byte. In four closed guests with
that release, `alone.sh ... update` installed each part, and `lumo-base` on top of the other three.

In development Lumo [chooses the picture mode](../base/README.md#automatic-picture-modes) on inputs
without a saved choice. It uses Calibrated for films with 24 pictures per second, Game above 60 and Computer
for computer resolutions. A saved choice, including Standard, still wins.
The rules are `Signal::purpose` and `Mode::for_purpose`, and `Looks` has the looks for all of them. **A
comparison of pictures needs a chosen mode,** or `Automatic Mode` turned off. In a guest beside the
installed release, all changes took as long as before but one: from a computer's picture to a film in 4K
took 4.2 s instead of 3.4 s, in one run. The TV received the switch on December 28, 2026. The owner's
new default is in the prepared update. The physical result is pending.

`lumo-base` now ends `lumo-net` or `lumo-phone` [when one hangs](../base/README.md#how-the-tv-stays-on), and
neither can have more than 64 MB. That is in `base/src/parts.rs` and `base/src/parts/hearing.rs`. In closed
guests both were frozen. They answered again after 84 to 94 seconds. Without this they stayed silent for the
whole trial.
**A program with a `Limit` has to answer at its socket within a minute,** whatever else it does.
The [Hub update](changes/player-install.md#watching-the-services)
on December 29 added a 64 MiB address limit on the reference TV.
Since December 30 the source gives Player 128 MiB, because it keeps up to 48 MiB of a film ready.
The guest also exercised recovery after a missing socket. Phone and network
limits reached the TV on December 28, 2026. In the first 17 minutes there neither was ended without a reason,
and nobody has frozen one on the TV. The 64 MB themselves were never reached: in a guest the limit was lowered
from outside, and a `lumo-phone` without memory ended and was back at once.

`lumo-base` now takes from each program [only the orders that it needs](../base/README.md#who-can-reach-the-tv).
That is in `base/src/clients/rights.rs`. **A new order, or a new program that is not root, needs a line there,**
or the base refuses it. The tests of `lumo-phone` check its orders against that list. In a guest beside the
installed release a taken-over `lumo-net` could no longer press keys, change settings or open the pages of
`lumo-phone`. On the TV since December 28, 2026.

The [Cast settings reader](changes/cast.md#settings-and-the-parent-of-the-receiver)
now opens the file once and bounds the read. The launcher in
`52b9ec5eabc8` also waits five seconds after an error before retrying.
Only the guest exercised a failed save. The identity stayed constant
across the later physical updates.

**Spanish and French** for the menu and messages are on the TV since December 28, 2026, under **System,
Menu Language**, with English as the default. In a closed guest both worked. Nobody who speaks them has
read them yet.

`lumo-phone` no longer ends if another program has port 9000. That is in `phone/src/{server,service}.rs`, and on
the TV since December 28, 2026. In a guest phones came in at port 7345 meanwhile, and `lumo-phone` had port 9000
back 25 seconds after it was free. On the TV nobody has taken the port yet.

Check the live release against the private record before preparing an update.
Keep the matching base, player and receiver library together. The
disconnected guest covers controls, playback and rollback. Phone
playback and sign-in remain unverified.

The earlier [chip decoder test](changes/cast.md#on-the-tv) restarted the
TV unexpectedly. The [likely cause](changes/graphics-review.md#the-chips-decoder-and-the-memory-guard)
is a cached mapping. The [rollback](changes/cast.md#verified-rollback)
preceded the software update. Never use that chip player build again.

The owner's [standing permission for TV testing](board.md#when-a-change-is-allowed)
applies only to the designated set during the current testing stage.
Coordinate a single slot before connecting and make one change at
a time. The owner waived advance notices for planned restarts and
input changes. Respect sound and screen limits. A hold suspends all
access, including status reads, until the owner releases the TV. Restore
the original input and hand back the verified state and outstanding issues.

The optional [Lumo Hub](../hub/README.md) input runs on that base.
Start with the [guest results](changes/hub.md) and `make test-hub`.
The [first page](roadmap.md#lumo-hub) shows Player when enabled, then
installed apps, App Store and Inputs. Down selects the Settings button.
Of the streaming apps it has only the ones that
[somebody chose](../base/README.md#lumo-hub-as-an-input). The card after
them opens all of them.
Favorites changes the order of the cards. Home and Exit stay in Hub.
Closing an app returns to its card. Home on a phone is independently
assignable. Choose an input explicitly to leave Hub.

The [host review](../hub/examples/review.rs) walks actual Hub pages with
synthetic inputs and no media account. Its last frame is the page in the
[project screenshot](../site/lumo-hub.png). Check a new build on the guest and
TV separately. The [app timer](../hub/README.md#automatic-power-off)
allows a clock or frame to stay on only while displayed.

The [Web and GPU handoff for December 27](changes/web-handoff-2026-12-27.md)
records the last installed viewer, the interrupted repaint comparison,
the guest playback experiments and the limits of the measurements.

Earlier the reference TV had [Web Engine](../web/README.md), Immich Lite
and Litefin under **Watch → Apps**. The runtime and each web package
are removable. Start with [the bench record](changes/web.md),
`python3 -B web/trials.py --list` and `make test-web`. The trials used
[private server presets](../web/README.md#set-a-server-for-each-visit).
Litefin fetched the Jellyfin sign-in list. Immich Lite reached its
server through a dedicated HTTPS path. Neither check used a household
account. On the set, the [candidate](changes/web.md#release-files-on-the-tv)
verified both packages in memory. With temporary test servers, Litefin
completed Quick Connect and showed a twelve-film row and details.
Immich Lite showed a timeline and a photo. Both reopened with their
own saved session. Back from a movie or photo returned to its row.
In that earlier layout, Back at the top returned to the Apps tile and
Exit restored the previous input. Both trial apps have since been removed.

Start with the [plan](web-engine-plan.md), [TV platform comparison](changes/web-platforms.md),
[on-set measurements](changes/web.md#real-tv-rendering-and-media-checks)
and [Web graphics results](changes/web-graphics.md). Viewer 3 uses the
Mali window on the set. In a disposable M60 guest the Litefin player
played a generated local movie with GPU presentation and both
virtual audio outputs. The [Web playback controls](changes/web-streaming.md)
cover resume and fragmented video. A [shared picture test](changes/web-graphics.md#sharing-the-final-picture-buffer)
also checked every pixel against the socket path. These experiments
use separate disposable builds. A [combined guest](changes/web-graphics.md#switching-titles-with-page-animation)
animated Litefin pages, switched movies and resumed the first title
in one visit using the same 1080p GPU window.
The set kept both graphics updates on December 27. The first updated
Web support, with a separate viewer 3 engine for scrolling and fades.
Both configured apps were updated and verified separately. The second
changed only Base and its version for GPU Settings transitions. In a
[fresh visit](changes/web-graphics.md#silent-checks-on-the-reference-tv)
Litefin took 5.53 s to first frame. Down then OK opened the TV keyboard.
No account or personal library was used. The
[comparison](changes/web-graphics.md#the-effect-of-a-connected-input)
exercises the menu over an active input, before and after a Web visit.
Both kits exclude the experimental Web player.

Do not reuse the [withdrawn hardware player](changes/cast.md#on-the-tv).
The Web release built on it is superseded.

Use the installed software receiver's matching base sources with the
selected Web changes. Set `HUB_BASE` to the installed archive and
use `WEB_SCOPE=runtime make build-web-release` to preserve unrelated
programs, including the current receiver. The earlier Watch-only
archive predates the Web Engine. A fresh build includes other work in
progress. Check the current version before preparing another update.

**Everything below describes the work beside the stock programs** up to December 23,
2026. It stays as a record, and nothing new is built that way.

[Lumo TV installation](install.md) targets an already rooted M60-D1
running its stock firmware. USB and existing SSH access are two ways
to deliver one app package. The project provides neither rooting help
nor device recovery. Plan app rollback independently of Home.

Run `make test-home` and `make check-home-rollback` to exercise
[Lumo Home](../home/README.md) and app rollback offscreen.
Home takes all navigation from Lumo Remote. Retain the [existing client
contract](remote.md), keep accessories inside their apps and use rear
buttons only for initial setup. The [replacement record](changes/home.md)
lists which parts of the manager run in the disconnected guest and what
remains before a real deployment. Test the original and the replacement
separately. Co-installation is optional.

In the guest, the [Apps layout over HDMI-1](changes/home.md#apps-selected-over-hdmi-1)
can leave the previous physical input visible in one API reading.
Keep ordinary input validation strict. Verify the requested layout,
the displayed local page and the return to HDMI independently.
[Remote guide](changes/home.md#remote-guide-in-the-stock-guest) passed
both Back and Exit. [Switching to Signal info](changes/home.md#switching-between-local-apps)
required a new display receipt and no second source command. The guest
reported no app before each presentation or after dismissal and
returned to HDMI-1 without an input key. In a separate [independent
input test](changes/home.md#leaving-an-app-from-another-control),
selecting HDMI-1 cleared the guide from the app readback while
Home still held its previous frame. A late presentation receipt
after the switch also left the app reading empty.

The [lost-phone rehearsal](bluetooth.md#replacing-a-lost-phone)
removed the application grant while the virtual link stayed up.
Fresh pairing succeeded. [Restarting the service](bluetooth.md#service-restarts)
kept the new phone paired, the old phone blocked and prior input
commands invalid. Two [complete TV restarts](bluetooth.md#complete-tv-restarts)
kept the same result from stored key, generation and bonds alone.
The phone and accessories resumed without pairing. A save the
supervisor never recorded was recovered, and a replayed record was
refused.
The owner action exists only in the lab. No new phone commands or
physical controls were added.

Leave the original API manager on the physical TV. In the guest the
replacement passes the [volume comparison](changes/home.md#volume-in-the-stock-guest)
since December 22. All thirteen controls match the original manager.
Settings, keys, power and apps [answer a phone](phone-api.md) like the
original in the same guest. [One manager](../home/service/README.md) now joins
them with Home, inputs, pairing and the optional parts. Some of what
[streaming apps and the TV itself ask](roadmap.md#what-the-tv-asks-of-the-manager)
is still open.

The [PC status viewer](../manager/README.md#pc-status-view) is
installed for the owner. Open **Lumo TV Status** in Applications or
run `lumo-tv-status --text`. Refresh is manual. A separately approved
[observer trial in TV RAM](changes/manager.md#physical-observer-trial)
passed on HDMI-5. The process and temporary directory were removed.
The TV keeps all its services, launchers and existing startup behavior.

Keep this observer separate from Home. A read-only selection cannot
establish that a replacement can control the TV or recover it. No
physical input change or replacement test is pending.

## Existing physical baseline

**Keep changes 1 and 2 installed.**
The [physical follow-up](changes/observations.md#measured-on-the-tv)
is complete. On active HDMI-5, the background thread used 0.127% of
all four cores in two samples about 28 minutes apart. Exit and Back each restored the
picture and each was followed by two UI ticks. The manager and two
servers were stable. Six more storage readings found one unchanged
pair and no sleep child. [Remaining experiments](changes/next.md)
are on hold. All five [file checks](changes/observations.md#installed-files)
matched, with the system read-only. No third installation is proposed.

The [PC controller update](remote.md#faster-pc-commands) is active.
The new `status` checks all six output fields in 305 ms at the median
from a fresh process. Use `status --full` for the original information
page or `input` for just the source. In a connected client, Menu
completed in 26.5 ms and Exit in 29.2 ms. The PC web remote was
restarted and checked. The TV was left on HDMI-5 with no value changes.
Those command measurements ended at the PC.

The [camera comparison](changes/observations.md#fresh-and-connected-menu)
is complete. The phone first saw Settings past halfway at 120–168 ms
connected and 404–457 ms fresh. Both Exit presses restored the card.
One earlier pair failed its final return check and stays excluded.
The temporary app was removed. Run `python3 -sB tools/m60_menu_pair.py`
to verify the comparison offline.

The earlier [timed opening](changes/observations.md#opening-delay)
used a static card after movement invalidated a previous capture.
All five strips crossed halfway on frame 34, **573–630 ms** after
the PC started Menu. One Exit restored the card. The temporary app
was removed. The earlier motion failure stays excluded.

The owner stopped the emulator series after 29 measured cases. Use
brief, safe direct observations when they answer the question. No
guest queue is active. The 63 other cases have no accepted result.
Keep the timer, startup and service-interruption experiments off the
physical set. Confirm with the owner before another change.

The Settings resource matched all 608 installed bytes
[after one restart](changes/settings.md#after-a-normal-restart). On
HDMI-5 at 1080p120 the [three new recordings](changes/settings.md#camera-check-after-restart)
showed the panel appearing at full width. The prior five-position
slide was gone. Exit and Back restored video. The static card tests
bounded the delay from the PC request. No further restart
is needed.
The private record holds the measurements, backup, exact digests
and reversal procedure.

The [storage launcher comparison](changes/storage.md#with-one-step-settings-installed)
kept change 1 in both guests. It eliminated ten sleep processes in the
control interval. Both launchers passed the [client and standby checks](changes/storage.md#storage-sessions-and-standby).
On the first original-launcher attempt the daemon disappeared and was
replaced. The earlier 100 ms cleanup fix remains
in the daemon.

For [change 2 on the TV](changes/storage.md#physical-installation),
the owner approved just the launcher and one normal restart.
The file changed before the shell reported a busy system mount.
The restart restored read-only mode. Check the actual bytes before
interpreting any error during reversal. On HDMI-5 at 1080p120,
the physical checks saw four distinct sleep processes before and
none after, with one stable daemon in each 15-second sample.
Use the installed launcher and shorter panel as the new baseline.

The [Exit follow-up](remote.md#exit-on-the-m60-d1) confirmed the
correct code on this model. The PC and Android remotes now use it
and keep screen wake separate. A successful request alone cannot
establish that Settings disappeared.

Start with the [reproduction guide](reproduce.md) and the
[one-at-a-time records](changes/README.md). From this checkout run
`make reproduce`, `make review`, `make review-changes`,
`make review-candidates` and `make test`.
These local reports need no build, guest boot, login,
device access or network connection. The [input guide](build.md)
explains how to review another redacted capture.

## Decisions and open questions

| Area | Current evidence | Next useful check |
| --- | --- | --- |
| Settings on HDMI-1 | The shorter transition reduced the emulator's repeat median by 41.8%. The source returned on both runs. | Rapid Menu and Down reached Audio 17.4% sooner on repeats with video. The empty input had a 74 ms first-use penalty. Recheck first use separately. |
| Focus and volume | Original and shorter panels matched at nine screen stops. Back restored the input row, then video. Mute and volume ended unmuted at 80. | Keep the stock controls. Speaker sound, remote phone operation and Cast remain separate questions. |
| Settings on HDMI-5 | The [second visit](hdmi.md#revisiting-hdmi-5) showed video before Menu and after all four dismissals on both boots. Reopening was 42.4% quicker. | The [original overlay](hdmi.md#why-the-hdmi-5-preview-went-black) turned black before Menu in single-visit checks, even at the same time since startup. Record the input sequence alongside each observation. |
| Idle UI | The earlier extra work after Exit did not recur in the [camera-confirmed pair](changes/observations.md#dismissals-on-the-tv). | Keep native Exit and Back and the original timer. The samples could miss brief bursts. |
| Home input changes | In the [disconnected guest](changes/home.md#interrupted-switches-on-the-stock-guest), a lost reply caused no retry and two independent selections took priority. [Signal info](changes/home.md#disconnect-and-reconnect-on-hdmi-1) cleared and recovered on HDMI-1. | Check automatic refresh separately from the fixture's requested readings. |
| Idle manager in the guest | The read-only Lumo manager and bridge used [625 KiB of PSS](changes/home.md#idle-cost-before-opening-home) over one ten-second window. The original manager used about 45.3 MiB. | Include the bridge, keep the web pair separate and repeat as more API functions are added. |
| Storage | The [first control](changes/storage.md#following-the-first-retry) lost its child within 611 wall ms. A [separate diagnostic](changes/storage.md#a-second-early-exit) returned 139 after a similar loss. | Keep that emulator failure separate from the observed reduction in polling. The cause of the exit and the sustained CPU saving remain unknown. |
| Process cleanup | [Changing startup](changes/startup.md) removed one exit record. Both modes retried failed launches and passed controlled restarts. Both kept the original server after a normal exit request. | Keep the original parent. Crash behavior is unknown and no speed or memory improvement was measured. |
| Resident services | [Seven processes](changes/services.md) shared 0.019% of total CPU in the saved TV sample. | Leave them running. Keep provisioning, controllers and playback working. |
| Background periods | The [named-worker experiment](changes/timer.md#restricting-the-adjustment-to-one-worker) kept ordinary callback counts in an ARM client. Shorter jobs could still lose calls on the same worker. | Neither active HDMI-5 observation reproduced the old load. Keep the original periods and shared timer. |
| App rollback | Twelve Home package restorations passed, including two display timeouts. In the [running guest](install.md#usb-delivery-in-the-running-guest) an owner request, an expired trial and an undo over a [fresh SSH login](changes/home.md#rollback-in-the-running-guest) each restored the original manager after Home exited. Its saved data stayed the same. | Keep the supervisor independent of Home and retain the fixed fallback. |
| Root access | The guest refused an approval over an old connection and accepted one from a [new login](../home/package/README.md#approval-from-a-new-login). The key-only [backup login](../home/fallback/README.md) passed 44 lab checks and worked while the owner's own login was blocked. [One command](../home/package/README.md#starting-the-backup-login-with-the-tv) added it to the running guest and removed it again, and the TV started it by itself. No recorded moment of a power cut left a damaged partition. | Meet [keeping root access](install.md#keeping-root-access) in an installer. |
| Start with the TV | In the guest the [starter](../home/starter/README.md#in-the-running-guest) ran Lumo's manager with the TV, also at the start after a power cut. After two power cuts in a row, a program that ended at once and one that hung, the original manager ran by itself. | Let one installer add the program, the starter and the backup login, and keep an approved trial across a restart. The login's command must first accept other files in `/system/lumo`. Programs [the TV needs to stay on](board.md#replace-these-last) need a test of their own. |
| Optional parts | The [Home Assistant part](../home/assistant/README.md) is the first [extra](board.md#the-base-and-the-extras). In the lab, Home Assistant's own library controlled the TV through it. A phone noticed no difference while the part was missing, on, off, failing or removed. Its keys turned the part off and removed it on [a page of Home](changes/home.md#what-changed-and-why). In the running guest that choice survived a restart. | Build every later extra the same way. |
| Phone keys after Home closes | The guest matched [six Settings frames](changes/home.md#settings-through-the-phone-api) through the Lumo service. Infrared navigation still worked. A separate check [grouped all 19 refused reads](changes/home.md#local-requests-while-switching). | Validate focus changes and the effects of refusing pairing and information requests. Preserve authentication. |
| Input changes | Lumo [switched inputs directly](changes/home.md#direct-hdmi-switching) in two boots. The HDMI-1 chart at 1080p120 returned after the round trip and after Settings. | Check independent changes, audio and interrupted commands. The HDMI-5 destination was empty both times. |

## Coordinate work

- **Public project** owns the Rust manager, comparison tools, examples, tests
  and the guides here. Check new results against the input contract and
  update the measured table and examples together.
- **Stock research** owns the original OS harness, native Settings
  experiments, service comparisons and private evidence. Keep patches,
  vendor files, raw traces, identifiers and backups in that checkout.
  Exchange only reviewed measurements, units and caveats.
- **Emulator** owns device behavior, the display viewer and virtual
  remote. A black viewer overlay should first be checked there.
- **Remote** owns the Android client. A remote-control observation does
  not establish an active Cast session or working administrative access.

The work requires no new equipment or external support. Use existing
evidence before scheduling a test. Stop a run if it cannot distinguish
the proposed outcomes. A failed control or incomplete capture belongs
in the limitations, outside the comparison.

[Roadmap](roadmap.md) · [What may change and when](board.md) ·
[Application and service findings](apps.md)
