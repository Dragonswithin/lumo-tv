# Lumo TV roadmap

**December 25, 2026 · M60-D1 · SmartCast 11.0.120.1-1**

Build Lumo TV [from the ground up](board.md#from-the-ground-up) in a disconnected
emulator. The bootloader, Linux 3.10 kernel, base libraries, drivers and the
firmware of the chips stay as they are, and nothing else of the original does.
[What may change and when](board.md) sets the limits.

The [installation target](install.md) is a running M60-D1 with existing
root access and stock firmware. USB and SSH deliver the same package.
Lumo provides app rollback planning, no rooting assistance and no
device recovery. It must [keep the owner's root access](install.md#keeping-root-access),
add a key-only SSH fallback and accept a change only from a fresh root
login. The physical TV remains on its working software.

## Finish line

**The project is finished when nothing of the original runs after the locked start,
and Lumo does everything that a TV has to do.** The order is that of a house: each
row stands on the ones above it.

| Order | Part | State |
| --- | --- | --- |
| 1 | Stay on, answer the power controller, standby | [The base](../base/README.md) does it in the emulator, and it did so for 25 minutes on the TV. |
| 2 | Lumo's own picture and menu | Works in the emulator, and the menu moved smoothly on the TV. |
| 3 | The remote and the buttons on the TV | Works in the emulator, and on the TV with the small remote that comes with it. |
| 4 | HDMI inputs with picture and sound | Works in the emulator. On the TV, HDMI-1 and HDMI-5 were right in 4K, with sound at the optical socket. HDR10 in 4K came in at HDMI-1 as well. Surround sound has not been tried there. |
| 5 | Settings, clock and network | Works in the emulator. [Some settings](../base/README.md#what-works-in-the-emulator) are missing. |
| 6 | Phones, [Home Assistant](#home-assistant) and [AI assistants](#ai-control-for-every-lumo-app) | Works in the emulator, with [the interface](phone-api.md) that the TV has now. Lumo Remote also worked with it on the TV. |
| 7 | [Root access](#managing-root-access) with a login of Lumo's own | [The login](../base/README.md#two-logins) works in the emulator and on the TV. Its page in the menu is on the TV as well, but has only been tried in the emulator. |
| 8 | Installing the base, and the way back to the whole original | [Works in the emulator](../base/README.md#beside-the-original), also after failed starts, and one TV has had Lumo to stay since December 25, 2026. One command on a computer brings Lumo and its Wi-Fi network onto the TV, and another takes it away without a trace. Updates work the same way, with the version before as the first way back. Lumo Remote brings the owner's other settings along. An update from the menu is missing. |
| 9 | The built-in [Chromecast](#managing-cast-and-streaming-apps) | Begun. Google's own receiver is an input of Lumo, with its terms on the screen, and can be [brought](alone.md#chromecast) as an extra. Its page shows on the TV, and a phone can connect. There is no sound and no video yet. |
| 10 | [Lumo Home](../home/README.md), [Lumo Player](#lumo-player) and other extras | Home works beside the stock programs. It moves to the base last. |

Everything that Lumo adds beyond the base is
[an extra](board.md#the-base-and-the-extras) that can be turned off or removed.
Nothing in this table goes on a TV before rows 7 and 8 work there. A test is no
installation: the owner has approved it, it runs from memory or for a single start, and it
takes everything away again.

### Earlier: one program at a time

Until December 23, 2026 Lumo replaced single stock programs and lived beside the
others. **Nothing new is built this way.** The results stay useful: they show what
phones expect, how a signed package gets onto a TV and how it is undone. So the table
and the sections about the manager, Cast and the streaming apps are kept as they were.

| Order | Stock part | State |
| --- | --- | --- |
| 1 | SmartCast Home | [Lumo Home](../home/README.md) works in the guest. |
| 2 | [Phone API](apps/manage.md): `manage` and `lighttpd` | [One manager](../home/service/README.md) does it all in the guest: Lumo Home, [every phone request](phone-api.md), pairing, optional parts and the TV's announcement. The original one is not running then. [Apps on the TV](#what-the-tv-asks-of-the-manager) and the first setup still need answers. The web server is still the original. |
| 3 | Independent services: [storage](apps/storaged.md), [discovery](apps/mdns-app.md), [clock](apps/sntpd.md), [app installer](apps/install-manager.md), [first setup](apps/cirrent.md), [messages](apps/viziosdkd.md), logging | Not started. |
| 4 | [Web server](apps/index.md) and network programs | Not started. Build current open-source versions. Network programs wait for the [restore from USB](#restore-from-a-usb-drive). |
| 5 | [Settings](apps/sysapp.md), the [app manager](apps/amapp.md) and the script that starts them | Not started. The TV restarts endlessly without them. They need the [starter](board.md#replace-these-last) and a test of their own. |
| 6 | [Picture, sound and panel service](apps/plf-app.md) and the [controller link](apps/rs232-server.md) | Not started. The driver interfaces must be understood first. |

The locked start stays. The [page for extras](changes/home.md#what-changed-and-why)
works in the guest, and the choice survives a restart.

## First application — inputs and launches

[Lumo Home](../home/README.md) presents five HDMI inputs, Signal info
and Remote guide. Its [Rust manager](../manager/README.md) separates
a request, an acknowledgment and a fresh selection. An independent
input change takes priority. [Original observations](changes/manager.md)
and the [Home comparison](changes/home.md) document different stages.
The [direct switching check](changes/home.md#direct-hdmi-switching)
confirmed both directions between HDMI-1 and HDMI-5 in an offline
guest. The platform title and fresh readback agreed. HDMI-1 video
returned after the round trip and after leaving Settings. A separate
[Settings check](changes/home.md#settings-through-the-phone-api)
confirmed that Menu, navigation, Exit and Back reached the original
panel after Home closed. The [Signal info page](changes/home.md#signal-info-on-the-stock-guest-display)
showed 1080p120 SDR from the virtual chart and cleared the timing on
the empty input. In [interrupted switches](changes/home.md#interrupted-switches-on-the-stock-guest)
Home followed both independent input changes and ignored late replies.
The [Apps layout](changes/home.md#apps-selected-over-hdmi-1) in the
guest changed while the physical input still reported HDMI-1. Keep
source selection and visible app identity separate. The replacement
manager [switched from Remote guide to Signal info](changes/home.md#switching-between-local-apps)
with a single source selection. An [independent HDMI selection](changes/home.md#leaving-an-app-from-another-control)
cleared the active app before the presenter received the new input.
The same switch during launch kept the app empty even when the old
presentation receipt arrived. Check unsolicited changes and external
app readiness separately.

The [guest volume comparison](changes/home.md#volume-in-the-stock-guest)
passes since December 22, so the manager can be combined with an
installer. The [audio meter](changes/home.md#reading-the-audio-meter)
passed separate readback checks with a synthetic phone and in the
stock guest.

| Stage | Reason | Evidence to keep |
| --- | --- | --- |
| Observe | A stale app ID can survive a change to HDMI. | Match unique selections and discard ambiguous results. The earlier temporary physical observer passed and was removed. |
| Exercise Home | Every primary screen must work with Lumo Remote alone. | Reach and exit every tile with the existing handset keys. Never activate an unpresented selection. |
| Replace a whole program in the guest | The control API and UI cross several processes. | Verify the original program is absent during the trial. Confirm the new API, health responses, input readback, Settings, storage, display and disk restoration independently. |
| Preserve the full phone contract | A working Home key is a small part of the handset. | [Settings, keys, power, apps and pairing](phone-api.md) work like the original in the guest and pass the [client checks](remote.md#lumo-home-control-contract), all in [one manager](../home/service/README.md). Phones that were paired before Lumo stay paired. Next, a phone on a real network. |
| Validate app rollback | A broken app cannot undo its own changes. | The [independent supervisor](install.md#usb-delivery-in-the-running-guest) restored the original manager and a synthetic preference after a request or a timeout. The [public receiver](changes/home.md#rollback-in-the-running-guest) decided an undo in the guest. A [fresh SSH login](changes/home.md#rollback-in-the-running-guest) then requested an undo, a blocked login ended in expiry, and the original manager's saved data matched both times. The guest also accepted [approval only from a new login](../home/package/README.md#approval-from-a-new-login). |
| Keep root access | An owner who is locked out cannot undo anything. | The key-only [backup login](../home/fallback/README.md) worked in the guest while the owner's own login was blocked, and [one added line](../home/fallback/README.md#start-with-the-tv) starts it with the TV. [One command](../home/package/README.md#starting-the-backup-login-with-the-tv) added and removed it in the running guest, also after a power cut. |
| Start with the TV | Lumo must survive a restart and never keep the TV from working. | The [starter](../home/starter/README.md#in-the-running-guest) ran Lumo's manager with the TV, also at the start after a power cut. After two power cuts in a row, a crash and a hang the original ran again by itself. Next, let one installer add the program, the starter and the backup login, and keep an approved trial across a restart. After a [factory reset](#what-the-tv-asks-of-the-manager) the original must run. |

### Primary controls and accessories

- **Lumo Remote owns the primary UI.** Use Home, arrows, OK, Back and
  Exit. Keep existing API methods, paths, codes and response meanings.
  Do not require pointing, typing, a gamepad or a stock handset.
- **First pairing** happens before Home. Keep Wi-Fi and Bluetooth on the
  first setup screen. The rear Volume buttons move and Input selects.
  The virtual phone connects to the service advertised by Lumo TV.
- **App input** can include a Bluetooth keyboard, mouse and gamepad.
  The isolated [accessory test](../home/README.md#bluetooth-labs) models
  all three. Stop input on focus loss or disconnect. Check the actual
  Xbox controller's reported capabilities before supporting it.
- **Phone integration** belongs in the Android project when the TV service
  is ready. Keep the existing network remote usable independently.

### Remaining dependencies

The [service inventory](apps/index.md) maps the programs that still own
functions outside Home. Check one dependency at a time.

| Function | Current owner | Evidence needed for replacement |
| --- | --- | --- |
| Source, picture, audio and power | [Native controls](apps/sysapp.md) and [platform services](apps/plf-app.md) | Confirm the resulting source or value, playback and return after errors. |
| Focus, keys and launch supervision | [App lifecycle](apps/amapp.md) | Report a launch only when the intended UI is visible. Return on exit, offline errors and process loss. |
| Lumo Home without a phone | [Key routing](apps/amapp.md) | The Home key of the TV's own remote opens and closes it. Its arrows stay with the TV. A program can ask the TV for a copy of every key, which has not been tried yet. |
| Messages over the picture | The browser's [system UI page](apps/browser-stacks.md#remote-keys), off while Lumo's manager runs | Show a lost network and a Bluetooth remote's battery, pairing and update without it. |
| Content and receiver playback | [Browsers](apps/browser-stacks.md) and [Cast](apps/cast-control.md) | Exercise supported media, idle transitions and recovery. |
| Discovery, pairing and existing remotes | [API manager](apps/manage.md) | [Lumo's manager](../home/service/README.md) pairs phones with the TV's own PIN window and saves no key. [Owner changes](bluetooth.md#service-restarts) survived service restarts and [complete virtual TV restarts](bluetooth.md#complete-tv-restarts) on both links, including stored bonds and one unrecorded save. Verify Wi-Fi and Bluetooth transitions. |

### Home Assistant

**Works in the lab, with the library that Home Assistant uses.** Its built-in
[VIZIO SmartCast integration](https://www.home-assistant.io/integrations/vizio/)
needs no add-on and stays inside the home network. It uses the same phone API
that Lumo keeps for Lumo Remote.

**Lumo never depends on it.** Home Assistant is one more remote control, like a
phone, and [an extra](board.md#the-base-and-the-extras). What Lumo adds for it
is [a small program of its own](../home/assistant/README.md). The owner can turn
it off or remove it, and phones notice nothing.

| In Home Assistant | What Lumo must keep | In the lab |
| --- | --- | --- |
| The TV appears by itself | Its `_viziocast._tcp` name on the network | The TV announces the same name, model and serial number as with the stock manager. Home Assistant's own search has not run against it. |
| Pairing | The PIN on the screen and a separate permission for each client | Works |
| On and off, remote keys | The power state and the same key numbers | The right keys arrive |
| Volume and mute | The audio settings and their readback | Works, also with a volume number |
| Inputs and apps | The input list, the current input, app launch and the current app | Works. Lumo's own apps are missing from its list. |

1. **Try a complete Home Assistant server.** Its library controls the TV in the
   lab, and the TV's announcement and [answers](phone-api.md) work in the stock
   guest. Neither has a network with a real server in it.
2. **Offer Lumo's own apps.** Home Assistant downloads its list of apps from
   VIZIO, so Lumo Player will not be in it. Find a way that needs no add-on.
3. **Then consider the other direction.** A camera picture, a notification or a
   page with chosen devices on the TV. It would be an extra that the owner turns
   on. The scope of this part is still open.

### Managing Cast and streaming apps

**The built-in Chromecast has to come back.** A finished Lumo TV lets
a phone cast to the TV itself, as it does today and without a device at an HDMI socket.
It may come late, but the project is not finished without it. It has to be Google's own
receiver from the TV, because [phones accept no other](board.md#managed-not-rewritten).
The [bare system](board.md#from-the-ground-up) has none, and the base is not built around
it:

So far there is the [library](../cast/src/lib.rs) through which the receiver draws and will play sound
and video, the [program](../cast/src/main.rs) that shuts the receiver in and ends it, and an input
with the page for Google's terms. On the TV the receiver's page is on that input, and the owner's phone
has connected and opened YouTube. The library still plays nothing. What is left:

1. **Learn what the receiver still needs:** the video decoder, the sound and the
   programs that it talks to. The [program that controls it](apps/cast-control.md) is one
   that Lumo writes anew.
2. **Try it on the base in the emulator.** A phone there has to find the TV, start
   something, pause it and end it. The TV has to come back to its input afterwards.
3. **Make it an extra like the others.** An owner can [bring it, renew it and take it
   away](alone.md#chromecast), and the base works without it. Turning it off is part of the
   terms: without them it does not run.
4. **Play protected video on a TV,** because the emulator cannot.

**The other streaming apps are on hold.** Lumo does not write its own versions of them
either. If one comes back as an extra, the person using the TV decides about it on Lumo's
Apps page with Lumo Remote.

| Action | Result |
| --- | --- |
| Turn off | It stops, does not start with the TV and its tile is hidden. Its files and sign-in stay. |
| Turn on | It works as before. |
| Remove | Its files are deleted to free space. A checked copy allows it to be restored. |
| Update | The maker's newest version for this TV is installed and the result is shown. Automatic updates can be on or off for each one. |

1. **Learn each one first.** Record what starts it, where its files and
   sign-in are, what it shares with others and where its updates come from.
   Cast starts from a script on the system partition, which gives its switch a
   place.
2. **Protect the others.** Players share browser and protected-playback files.
   Removing one must not break another. Say so before the choice is made.
3. **Use only the maker's updates.** Check the signature or digest that the
   stock installer checks. A failed update leaves the old version working.
4. **Test each action in the guest,** across a restart and with a power cut.
5. **Check protected video on a TV,** because the emulator cannot play it. Play
   something in each app before Lumo is installed and again afterwards.

### Keep apps open

**Planned. Nothing is built.** Going back to an app should take a moment, not a
whole new start. The memory for that is there, but apps end early today:

- **Free memory.** With an HDMI input on the screen, 640 to 770 MB of the 1.25 GB
  that Linux has were free in several samples from the TV. All of its programs
  together used about 280 MB: the browser 96, VIZIO's manager 61 and Cast 57.
- **The browser** shows SmartCast Home and most streaming apps. By reading, it has
  one main page, which the next app replaces. In the emulator it also crashes when
  some apps close, and then has to start again. The TV has logged the same crash.
- **YouTube's player** closes itself as soon as another app takes the picture from
  it, by reading. It can also [sleep](https://cobalt.googlesource.com/cobalt/+/19.lts.2/src/cobalt/doc/lifecycle.md):
  it gives up picture and sound, waits without processor time, and later goes on where
  it left off. That is in the TV's version too, but the stock software does not use it.
- **Netflix** can already wait in the background, as seen on the TV.
- **The TV's kernel has two things that phones use for this.** It can freeze a group
  of programs, so that they take no processor time. It can also close the least
  important one when memory runs short. The stock startup files set up neither. It
  cannot compress memory as a phone does. Nothing of this has been tried yet.

| Question | Plan |
| --- | --- |
| What stays open? | The apps used last, as many as fit, also while an HDMI input is on the screen |
| What does an app do in the background? | Nothing. It is paused, takes no processor time, and leaves the picture decoder and the sound to the app in front. |
| When does it end? | When somebody closes it, and when memory runs short. Then the one that was used longest ago goes first, as on a phone. |
| Where can it be closed? | On a page that lists the open apps and the memory of each one. It works with Lumo Remote. |
| Can this be turned off? | Yes. An app then ends as it does today. |

1. **Measure first.** Most streaming apps open in the emulator without signing in,
   so this needs no TV. Take a web app, YouTube's player and an installed program.
   Record how much memory each one needs, how long it takes to open, and what it
   does when the [app manager](apps/amapp.md) tells it that it is no longer in front.
2. **Begin with Lumo's own apps.** Lumo Home already stays in memory.
   [Lumo Player](#lumo-player) has to pause and go on from its first version.
3. **Then YouTube.** Let its player sleep when another app comes to the front, and
   wake it up when somebody opens YouTube again. The stock app manager would still
   tell it that somebody else has the picture now, and then it closes.
   [Lumo's own app manager](#finish-line) could leave a sleeping player out. Find out
   whether that works without a change to the maker's program. Until then YouTube
   has to start again.
4. **Then web apps.** They need a second page or a second copy of the stock
   browser. The browser itself stays as it is.
5. **Keep a reserve.** The TV has no swap space. Find out what the largest app
   needs with 4K video, and close an older one before that memory is gone. Try
   whether the kernel can do that alone once it knows the order of the apps.
6. **Check protected video on a TV,** because the emulator cannot play it. An app
   that comes back must be able to go on with its film.

### Locked apps

**Planned. Nothing is built.** This will be Lumo's parental control. The original
software can only lock TV channels by age rating, and has no such menu on this
TV. Lumo locks apps instead, as phones and tablets do. It is
[an extra](board.md#the-base-and-the-extras): nothing is locked until the owner
chooses a PIN.

| Question | Plan |
| --- | --- |
| What can be locked? | Each app on Lumo's Apps page, casting, and inputs such as the one with a game console |
| What happens then? | A page asks for the PIN instead of opening the app. Lumo Remote enters it. |
| How long does it stay open? | Until the app is closed or the TV turns off |
| What else needs the PIN? | Changing a lock or the PIN, removing apps and turning off this extra |
| What if the PIN is forgotten? | The owner's root login can remove it. A lock never touches that login. |

**What streaming apps need.** Each app decides itself which film suits whom.
Its profiles, age limits and own PIN are part of the app or the account.
VIZIO's helper for apps has no question about them, and VIZIO's home screen only
shows an age rating. So the TV locks the whole app, the app limits what is
inside, and Lumo has to keep everything that the app has saved.

1. **Find every way in.** Lumo Home, phones, Home Assistant and the app buttons
   of the infrared remote ask the manager, which can refuse. A cast from a phone
   does not ask it, and neither does the TV when it brings back its last program.
   The TV reports each new app, so Lumo may still cover it. Try all of them in
   the guest.
2. **Tell a remote why.** The phone interface already has a word for "this needs
   the PIN". Lumo Remote needs a message for it.
3. **Give Lumo a PIN of its own.** The TV has one for its factory reset, but the
   original software keeps it in readable form and does not count wrong guesses.
   Lumo's cannot be read back. Each wrong guess makes the next one wait longer,
   also after a restart.
4. **Try each app's own limits.** A child's profile must be the same after a lock,
   a restart and an update.
5. **Say what it cannot do.** It keeps children out of an app. It does not stop
   anyone who plugs in another device or has the root login.

### What the TV asks of the manager

Phones are not the only ones that talk to the manager. Lumo's cannot take over on a
real TV before these work too:

| Who | What is missing |
| --- | --- |
| Streaming apps | They use a helper from VIZIO that can ask the manager for 82 things. Lumo has no answer for 37 of them, such as the sign-in token, what an app has saved, and consent and advertising. It also keeps a connection open, over which the manager reports changes and keys. Lumo has no such connection yet. The TV's own web server offers this helper to the apps and has to go on doing so. |
| Back and Exit in an app | The manager decides what these keys do if the app does not want them. The original one opens SmartCast Home. Lumo gives them back to the TV so far, and has to open Lumo Home. |
| The TV's own programs | The menus, the Bluetooth remote, VIZIO's helper for installed programs and the picture recognition sign in with a word that the manager leaves for them after each start. Lumo answers what the [network announcement](apps/mdns-app.md) needs. It does not know 25 other things that they ask for, and names each one in the TV's log. AirPlay and HomeKit, where they are installed, use the manager too. |
| The list of app addresses | Most streaming apps are web pages. The original manager downloads VIZIO's list of their addresses. With the current one Lumo finds 342 of the 353 apps in VIZIO's directory, with the one in the firmware 55. |
| The owner | The terms for apps are accepted on VIZIO's home screen, which Lumo replaces. Lumo Home needs a page for them. It never answers for the owner. |
| The first setup after a factory reset | VIZIO's setup pages ask the manager how far they are. A reset keeps Lumo's programs, because it does not touch the system partition. |

1. **Record what each program and app asks** in the guest, as for the phone.
2. **Answer it in Lumo's manager,** and only on the TV's own address. The sign-in for
   the TV's own programs [is there](../home/service/README.md#who-may-ask-what). Give
   the recognition nothing that the owner has not agreed to.
3. **Renew the list** only as far as the owner wants it, and keep the last good
   one if a download fails.
4. **Let a factory reset bring back the TV's own software.** The reset empties
   `/data`. If Lumo only starts while a file from its installer is there, the TV
   sets itself up as when it was new, and the owner turns Lumo on again.

### Lumo Player

**Planned. Nothing is built for the TV.** One player for films, music and
audiobooks from the owner's own server. It is a TV program, not a web page in
the TV's old browser. It adds to the streaming players above and does not
replace them.

| Service | Used by | For | Sign-in |
| --- | ---: | --- | --- |
| Jellyfin | 61% | Films, series, music | [A code](https://jellyfin.org/docs/general/server/quick-connect/) on the TV, confirmed on a phone or computer |
| Plex | 30% | Films, series, music | [Through plex.tv](https://developer.plex.tv/pms/). Its rules for other players still need a check. |
| Audiobookshelf | 21% | Audiobooks, podcasts | [Name and password](https://api.audiobookshelf.org/). The server keeps the position. |
| Navidrome | 16% | Music | [The Subsonic protocol](https://www.navidrome.org/docs/developers/subsonic-api/), which other music servers share |
| Emby | 4% | Films, series, music | [Name and password](https://dev.emby.media/doc/restapi/User-Authentication.html) |

The shares come from a [2025 survey](https://selfh.st/survey/2025-results/) of
4,081 people who run their own servers. They could name more than one.

1. **Prove playback first.** The stock USB player hands an address to a shared
   media service, which uses the decoder chip. The program files show open,
   play, pause, seek, stop, audio tracks and subtitles. Nobody has tried them
   from Lumo yet. Check them, and that the input returns afterwards. The guest
   can check the requests. The picture needs a TV.
2. **Finish one service.** Start with Jellyfin. The earlier
   [lab app](../apps/jellyfin/main.js) already lists films, resumes them and
   offers a quality choice in the emulator.
3. **Add the others one at a time.** The player and its controls stay the same.
   A connector only signs in, lists titles and returns an address to play.
4. **Let the server convert** a file that the TV cannot play.
5. **Keep the sign-in on the TV,** where only Lumo can read it. The owner can
   add several servers, sign out and remove each one.

### Protecting the old kernel

**Planned. Nothing is built.** The TV's kernel is part of the
[locked start](board.md#never-change), so Lumo cannot update it. It reports
itself as Linux 3.10.0, the first release of its series. That series received
[108 updates](https://cdn.kernel.org/pub/linux/kernel/v3.x/) with about 6,700
fixes until 2017. VIZIO may have added some of them without changing the number.

**No service can add those fixes.** Linux can replace kernel code while it
runs only [since version 4.0](https://kernelnewbies.org/Linux_4.0), and still
not on 32-bit ARM like this TV. This kernel does allow small hooks, but a
wrong one crashes the whole TV. Keep that for one serious, well understood
fault, if ever, and only in the emulator until then.

**A service can keep attacks away from the old code.** The first three steps
use features that this kernel already contains:

| Step | What it does |
| --- | --- |
| Firewall | Only the home network reaches the few ports that the phone, Cast and SSH need. The kernel has one built in. The TV has no tool to set it up. |
| Stricter settings | After startup, allow no further drivers and hide the kernel's internal addresses. These settings end with a restart. |
| Fewer rights | Give each Lumo program its own user and only the access it needs. In a saved list 38 of 72 stock programs run as root. |
| Newer programs | Replace what touches the internet first: the encryption library from 2016 and the Wi-Fi software. The browsers of the streaming apps [stay as they are](board.md#managed-not-rewritten). |
| Stability | Restart a program that hangs, and limit the memory that one program can take. |

1. **Measure first.** Record which ports, drivers and settings the stock
   software uses in every state, or a rule will break Cast, updates or SSH.
2. **Build it as a separate service** after the
   [starter with a way back](board.md#replace-these-last). If it fails, the TV
   continues without it.
3. **Add one rule at a time in the emulator,** which runs the same kernel. The
   owner's SSH login must stay open under every rule.

This lowers the risk. It does not make the kernel current. Keep the TV behind
the home router and never open its ports to the internet.

### Managing root access

**The login and its page work in the emulator, the login also on the TV.** Lumo TV keeps the owner's root access. The owner
can also manage [Lumo's own login](../base/README.md#two-logins) on the TV itself, turn it on and
off as needed and see who may use it. It accepts only keys, never a password.

| Question | Answer |
| --- | --- |
| Where is it? | In the menu: System, Root Access. The remote is enough to use it. |
| What does off mean? | The login stops, opens no port and stays off after a restart. The saved keys are kept. |
| How does it come back? | With the same switch, without a network or a computer. |
| Who may log in? | The page names each computer with a saved key and can remove it. |
| What if Lumo has a fault? | The login starts on its own. It does not need the picture, the menu or the phone control. |

1. **Have it before the stock startup goes.** An owner's present login can depend
   on a script of the system partition. Lumo's own login must have worked from
   another computer before that script is replaced.
2. **Say what remains.** Before it turns off the last way in, the page says so.
3. **Decide what a fault may do.** If Lumo fails to start several times while
   the login is off, it could open the login by itself, still only for the
   saved keys. The owner chooses this before it is built.
4. **Test it in the guest.** Done: on and off across a restart, an update and standby, a login
   without `lumo-base`, a lost network, a full disk and a damaged key file.

### Restore from a USB drive

**Built, and tried on one TV.** A TV with nothing but Lumo has [restore mode](alone.md#restore-mode).
The owner holds a Volume button while the TV starts, and a small program that needs neither the
network nor the rest of Lumo takes a signed release from a USB drive. On December 26, 2026 it
brought the release back on the owner's M60-D1, with the drive in from the start.

It cannot help a TV whose system partition cannot be read.

### Updating Lumo TV from GitHub

**Planned. Nothing is built.** An owner who has installed Lumo TV should
be able to move to a newer version published in the
[project's GitHub releases](https://github.com/Dragonswithin/lumo-tv/releases).
An update is another app change. It uses the same package, trial,
[approval from a new login](install.md#keeping-root-access) and
[rollback](install.md#rollback-plan) as the first installation.

1. **Publish a release.** Attach the signed package, its version and
   its notes to a GitHub release. Lumo trusts the release signature.
   A download from GitHub is not proof that a package is genuine.
2. **Update through the owner's computer first.** The owner downloads
   the release and sends it over SSH or USB. This needs no new network
   code on the TV.
3. **Then let the TV fetch it.** The owner starts the check. It downloads
   to a staging area, verifies the signature and stops on any mismatch.
   Confirm secure connections, a wrong clock, a lost connection and a
   full disk in the guest before relying on it.
4. **Keep the way back.** Save the running Lumo version before the trial.
   Undo returns to it, and the original app remains available. Refuse an
   older or repeated package unless the owner asks for that version.

Lumo does not check for or install updates on its own unless the owner
turns that on. It leaves stock firmware updates and their settings alone.
This work depends on a permanent release key, the installer and keeping
Lumo across a restart.

### AI control for every Lumo app

**Lumo CLI and the emulator have a server. Lumo TV itself gets one with its
first complete version. That one is not built yet.** An AI assistant should be
able to use each Lumo app through a built-in
[MCP](https://modelcontextprotocol.io) server.
The model is the ArtCraft desktop apps, such as
[PhotoCraft](https://github.com/storytold/photocraft). Every action there is
a named command, and the app, its command line and its MCP server all run
the same commands.

1. **Name every action once.** Give each command an ID, a description and
   typed parameters. The screen, scripts and the MCP server use that one
   list, so an assistant can do what a person can and nothing hidden.
2. **Put a server on the TV.** It belongs to the phone control and uses the same
   encrypted connection and port, so Lumo TV opens no new one. An assistant is
   paired with the number on the screen, like a phone. The TV lists it and can
   remove it.
3. **Connect it from a computer.** [`lumo-cli mcp`](https://github.com/Dragonswithin/lumo-cli#use-lumo-cli-from-an-ai-agent)
   runs there over standard input and output, which every MCP client can use.
   Today it has tools of its own for status, inputs, keys, apps, volume and
   settings. With Lumo TV it should find the TV, check that it is the right one
   and pass on the TV's own tools, so that they always fit its version.
4. **Say enough to do it right.** Each setting comes with its values, what it
   does and why it has no effect at the moment. A change reports what the TV
   confirmed and the value from before, not only what was sent.
5. **Begin with reading.** A new assistant can only look. The owner allows it on
   the TV to change things and can take that back. With that right an assistant
   can do everything that a person can do with the remote control.
6. **Work without a TV too.** Let the same server use the development
   emulator, so an assistant can try something and see the screen safely.

The TV works the same without an assistant, and the owner can turn this off.
Text shown on the TV is content, never an instruction to the assistant.

Lumo Player and the other apps on the TV come next, then the Android client.

### Settings that choose themselves

**Planned and important. Nothing is built as a whole.** Work with a few users showed
that most people do not know how to set up a display, what its settings do or which
of them fit what they watch. So Lumo TV should find out what is connected and what is
playing, and choose the best settings by itself. That is the default. Everything can
still be changed.

| What Lumo notices | What it could choose |
| --- | --- |
| A computer | Every color of each pixel, the whole picture without cut-off edges, little delay |
| A game console | The shortest delay, and HDR if the console sends it |
| A film with 24 pictures per second | Natural colors and no added motion |
| Television, streams and old devices | The usual picture, and less noise where the signal is weak |
| HDR | Light and colors that are made for it |
| A bright or a dark room | More or less light |
| A sound bar | Sound from the bar, and none from the TV's speakers |

1. **Find out what the TV can know.** A device tells its size, its rate and HDR, often
   its name and kind, and sometimes whether it shows a film or a game. Write down what
   of that each socket passes on. HDMI-5 has a chip of its own and may tell less.
2. **Follow the content, not only the socket.** One streaming player shows menus, films
   and sports. A change must not turn the screen black or jump in the middle of a
   scene. If Lumo is not sure, it takes the usual picture.
3. **Say what was chosen, and why.** A short line on the screen and in the menu is
   enough, such as "Film: natural colors, no added motion".
4. **Let the person win.** What somebody changes stays for that input and that kind of
   picture. "Automatic" brings Lumo's choice back. No setting is hidden or locked
   because of it.
5. **Help with the other device, too.** Often the TV is not the problem: the device is
   in a socket that can do less, sends a small picture or has HDR turned off. Say in one
   sentence what would look better, and where to change it.
6. **Write for people who do not know displays.** Each setting says what will look
   different. The first page has the few that matter, and the others are one step away.
7. **Try it with such people.** They get the TV without an explanation. Watch what they
   still have to change, and where they give up.

### Themes and skins

**Planned as one of the last steps. Nothing is built.** People should be able
to make skins that give Lumo TV any look they like, and to share them. The
work starts once the menu, the settings and their words are finished.

| Part | What a skin can change |
| --- | --- |
| Menu | Its size, its shape, its place on the screen and the order of its pages |
| Words | The language, and the wording of every text |
| Settings and options | Which ones are shown and which are hidden |
| Look | Artwork, icons, colors, fonts and motion |

1. **Make Lumo's own look the first skin.** Then everything that Lumo can draw
   is open to every other skin, too.
2. **Keep programs out of it.** A skin is a folder of text files and pictures.
   It cannot run anything, use the network or reach the TV's chips, so trying
   somebody else's skin is safe.
3. **Never lose control of the TV.** Check a skin before it is used, and go
   back to Lumo's own look if a part is missing, damaged or too large. One
   fixed way back works with the remote and with the buttons on the TV, even
   if the skin shows nothing at all.
4. **Hide a setting without changing it.** It keeps its value, and a phone can
   still read and change it. Lumo Remote works the same with every skin.
5. **Make sharing easy.** Describe the format, offer a skin to start from and
   show the result on a computer without a TV. A skin that this project offers
   has only artwork and words that its author may share, and
   [nothing of VIZIO's](../AGENTS.md#our-own-work).

Skins are extras. Without any, the TV has Lumo's own look.

### Calibrating the screen

**Planned as an app on Lumo TV and a part of Lumo Remote. The method worked on one
TV, and neither app is built.** The TV shows test pictures, a phone's camera measures
them, and Lumo corrects the grays and the sharpness. The person compares before and after
and decides. [How it works, what it found and what is open](calibration.md).

### Help for an older screen

**Planned for much later. Nothing is built.** An LED screen changes over the
years. It gets dimmer, its white drifts, and some places become brighter,
darker or browner than the rest. Lumo TV should make up for a part of that.
The work starts once the picture itself is finished, HDR included.

| What age does | What Lumo can try | What remains |
| --- | --- | --- |
| The lamps get dimmer | Count how long and how brightly they were on, and turn them up slowly | Lamps that are at their limit already |
| Dark and bright pictures look flatter | Adapt the brightness steps, and dim the lamps behind dark areas | The contrast of the panel itself |
| White gets warmer or cooler | Correct red, green and blue, for dark and for bright shades | Light that the lamps no longer give |
| Spots, strips or corners stand out | A fine mask over the whole picture that darkens the brighter places | The darkest place sets the limit, so an even screen is a little dimmer |
| Light leaks through in dark scenes | Dim the lamps behind that place | A mask cannot be darker than black |

1. **Find the spots without special tools.** The TV shows plain gray and white
   pictures, and the person evens out one place after the other with the
   remote. A phone's camera can [make a map of them](calibration.md#the-test) in
   less than a minute. A color meter can help and is never required.
2. **Show the difference.** One key switches between with and without the
   correction. Its strength can be chosen, because a perfectly even screen can
   cost more brightness than somebody wants.
3. **Do not wear the TV out.** The lamps stay within the limits that they have
   today. Lumo draws the mask itself and writes nothing into the memory of the
   picture chips, so without Lumo the screen is as before.
4. **Keep the values on their TV.** Every screen ages in its own way. A mask
   and its measurements never go into a download, and a reset removes them.
5. **Test it on real hardware first.** A mask must not delay games, and it has
   to fit in 4K, at 120 Hz and in HDR. The emulator has no aging screen, so it
   can only show that the mask is drawn in the right place.

This is an extra. A spot can also be a fault, such as a dead lamp or pressure
on the panel. Lumo can hide it, but not repair it.

## Baseline to preserve

Review the [per-change records](changes/README.md) before comparing a
new candidate. Test each change against its own control. Keep the live
baseline unchanged throughout these emulator trials.

The [prepared comparisons](changes/next.md) keep the one-step Settings
resource and waiting storage launcher together as the reference.
The [active HDMI-5 reading](changes/observations.md#measured-on-the-tv)
showed 0.127% background CPU over 15.87 seconds. Exit and Back both
restored the picture with the same UI tick count. The storage pair
was stable with no recurring sleep child. No third installation is
scheduled.

## 1. Make Settings feel faster

**Shorter transition verified on one M60-D1.** After a normal restart,
the [HDMI-5 camera check](changes/settings.md#camera-check-after-restart)
showed the panel appearing at full width on three openings. The prior
five-position slide was gone. Exit and Back both restored video.
A [separate timed opening](changes/observations.md#opening-delay)
first showed all five sampled strips past halfway 573–630 ms
after the PC started Menu. A single opening includes controller
overhead and cannot quantify how much faster the TV became.
Keep the installed resource in the baseline.

The [PC remote comparison](remote.md#faster-pc-commands) reduced
median Menu completion from 164.7 to 26.5 ms by keeping the client
connected. In one [matched camera pair](changes/observations.md#fresh-and-connected-menu)
the first sample past halfway arrived at 120–168 ms connected and
404–457 ms fresh. Keep the client open for consecutive keys. Both
openings used the same installed Settings file.

In paired emulator observations on HDMI-1, the median repeat opening
fell by 775 ms. On HDMI-5 the menu also opened sooner. On the
[second visit](hdmi.md#revisiting-hdmi-5) to the empty port, both
panels returned to visible video and the repeat median fell by 800 ms.
Three single-visit pairs showed a black overlay on both panels.

- Compare the same input, signal, service versions and clock settings.
  Record whether the source returns after both Exit and Back.
- On active HDMI-1, [rapid Menu and Down](hdmi.md#reaching-audio-quickly)
  reached Audio 648 ms sooner on first use and 17.4% sooner on repeats.
  With no signal the repeat gain was 12.5%, but the first trip took
  74 ms longer. Keep both results visible.
- Both panels passed [all seven rows](changes/settings.md#all-seven-rows)
  and returned to No Signal twice with the original services. Keep
  other animations unchanged. The current-service pair
  [restored focus and video](remote.md#back-from-the-input-list)
  across two Back presses. [Selecting HDMI-5 first](hdmi.md#selecting-hdmi-5-before-attaching-the-source)
  did not clear the black overlay. Keep that display issue separate.

The [offline review](build.md) reproduces the timing comparison. The
[HDMI guide](hdmi.md) defines what remains unresolved. A faster median
alone cannot establish an improvement on the physical TV.

## 2. Reduce unnecessary background work

**Storage launcher installed as change 2.** The [emulator pair](changes/storage.md#with-one-step-settings-installed)
kept the accepted Settings file and matched on all 13 inputs. Waiting
removed ten polling processes in the guest observation. The physical
CPU saving from those children is bounded by about 0.10 percentage
point in the saved sample. The [first control](changes/storage.md#following-the-first-retry)
lost its original daemon and launched a replacement. The [client
pair](changes/storage.md#storage-sessions-and-standby) saved and
reopened the test data before requested standby. A [separate loss](changes/storage.md#a-second-early-exit)
returned status 139. Its cause remains open. The owner approved
the [launcher change on one TV](changes/storage.md#physical-installation).
Preserve the existing daemon and its 100 ms cleanup fix.
See the [service notes](apps.md#storage-supervision).

**SmartCast supervision.** The [startup change](changes/startup.md)
removed one exit record in the guest. Both versions returned to one
manager and two servers after a controlled restart. A local client
could read the guest power state before and after. The original
records used no CPU or resident pages. Keep the original startup
script. The proposed version changes who supervises the server
without a measured performance benefit.

**Background CPU.** Keep the [shared timer](changes/timer.md) unchanged.
Two direct idle checks each measured 0.127% background CPU with
active HDMI-5. A matched row comparison showed two UI ticks after
each dismissal. Neither result justifies changing a period. Two
app-only experiments reduce how often one job can respond. Several
shared alternatives increase voluntary switches or reduce callback
counts in [fast timer tests](changes/timer.md#separate-arm-client-check).
The guarded alternative kept the tested counts but changes a shared
system library. No hardware benefit is established.

## 3. Keep local control and privacy intact

Review the work each resident service performs during idle viewing,
remote use, input changes, casting and playback. Preserve the existing
privacy and update choices. Check dependencies before proposing changes
to an optional component. Zero CPU in one idle sample cannot establish
that a service is dispensable.

The [saved costs](changes/services.md#saved-hdmi-5-cost-on-the-physical-tv)
for two diagnostics, the provisioning launcher and its child,
the Amazon helper and its launcher, and the serial bridge totalled
0.019% of the four cores. Preserve those functions. Compare their
identities without stopping them on the TV.

Keep the stock receiver and compare [Cast and playback](playback.md)
and [remote behavior](remote.md) independently. Continue to support the
owner's existing controls. Keep Android client work in Lumo Remote.

## How a change advances

1. Identify a viewer-visible problem or a measurable cost in redacted
   records. Label the input, build and conditions.
2. Compare one candidate against its control on a disposable stock OS.
   Use a short focused check. Stop when the result answers the question
   or a prerequisite is missing.
3. Record regressions, confounders and unknowns alongside any improvement.
   Check that discarding the experiment restores the known state.
4. Keep hardware conclusions separate. Work that could prevent normal
   startup stays off the physical TV. A lab pass alone does not authorize
   rollout. After a separately approved installation, verify the live
   file and ask the owner to confirm the result before the next change.

The [handoff](handoff.md) lists the current decisions. The [system
boundaries](board.md) explain why changes to the boot path, a replacement
kernel and a blanket swap of runtime libraries are out of scope.
