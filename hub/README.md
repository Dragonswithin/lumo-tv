# Lumo Hub

**Lumo Hub is an optional input for Lumo TV.** Select **Lumo Hub** in
Inputs or use the TV's Home command. Lumo Remote can still assign its
Home button to another destination. Selecting Hub stops the HDMI picture
and sound. To watch a connected device, select its input.

The TV remembers the input across standby and restart unless you choose
a startup input. If the saved Hub is unavailable, the TV asks you to
choose an input.

Hub is built for [Lumo TV as the only system](../docs/alone.md). The base
supplies the display, inputs and remote controls. Hub is an optional
package. See the [Hub checks](../docs/changes/hub.md) and the
[Web Engine checks](../docs/changes/web.md).

## The first screen

The first page shows Lumo Player when enabled, then installed apps,
App Store and Inputs. Left and Right move along the cards and scroll
to more apps. Press OK to open a card. Down selects Settings and Up
returns to the same card. The page works offline.

| From | What to do |
| --- | --- |
| Another input | Press Input, select Lumo Hub and press OK. Or select Lumo Hub in the phone's input list. |
| Settings → Favorites | Select a card, press OK and move it with Up or Down. OK saves the order. Back cancels the move. Restore defaults asks first and keeps installed apps. |
| Settings → Manage apps | Check app locks and sign-ins. Open App Store to manage local packages. |
| Settings → TV settings | Adjust the picture, sound and other TV settings. Remote guide and Home Assistant are also available in Settings. |
| Inputs | The dot marks Lumo Hub as the current input. Select a visible HDMI input by name or choose Chromecast when available. |
| In an app | Back moves up a page. Closing an app returns to its card, including after a phone launch. |
| Any page | Home or Exit goes to the first page. Back on the first page stays there. |

Menu, volume, mute, power and the pairing PIN stay with the TV. A Cast
session that automatically changed inputs can return to the previous
input, including Hub. Selecting another input yourself takes precedence.

The base draws [Hub](../base/src/view/hub.rs) on its existing 1920 × 1080
canvas, using the same cards and lists as Player. Inside a page, the
selected row appears on the right and the picture and explanation on
the left. These illustrations require no downloads. At rest the renderer
asks for no more frames.

## Web apps

With [Lumo Web Engine](../web/README.md) installed, choose **Settings →
Manage apps → Lumo Web Engine** for a local screen check. Enabled web
apps appear on the first page. Choose **Done** to replace a field after
typing with the TV keyboard. Back leaves the app at its card.
Exit opens the first page. The TV discards local browser data when the app closes.
See [the third-party app list](../web/README.md#find-an-app) for the
reviewed downloads and server requirements.

## Automatic power off

Hub pages and ordinary idle apps follow the TV’s no-signal timer. Pressing
a key or using a pointer or controller in an app counts as activity.
A local clock or photo frame can keep the TV on while it is in front.
Add `"keep_awake": true` alongside `"version": 1` in its package. The
store discloses this before installation. For a [Web app](../web/README.md),
include an empty file named `lumo-keep-awake` beside `index.html` before
packaging. Leaving the app restores the usual timer. The separate sleep
timer and the Power button still work.

## Local App Store

The store accepts small applications made for this remote. The sample
[catalog](catalog) contains three independent packages.

| App | What works | Session data |
| --- | --- | --- |
| [Scoreboard](catalog/scoreboard.lumo) | Award and correct points for two teams. Starting again asks first. | Two scores from 0 to 99 |
| [Quick Count](catalog/quickcount.lumo) | Five questions, a score, answers and replay | Current question and score |
| [Lantern Bay](catalog/lanternbay.lumo) | Choose a path through a lighthouse mystery with three endings | Current scene |

Select an offer to see its publisher, purpose, version, size in bytes
and permissions. The heading describes the installed copy when there
is one. Highlight **Update** to review the new package separately,
including a change of name. Install writes a verified copy. Open starts the first
screen. Each remote choice advances the app. Leaving ends that play
session. A higher offered version can replace an installed copy. Turn off
hides an app and removes it from the saved order. Remove asks separately with **Keep app**
focused. Removal deletes the installed package, including its position, even
when the original catalog is gone.

The [Hub update](../docs/alone.md#preparing-an-update-with-lumo-hub)
includes these three offers. They appear in the store as available to
install. The lab can also supply a [catalog separately](catalog.md).
The default location is
`/system/share/lumo-hub`, or the supervisor can pass `catalog=DIR`.
The catalog is read once when Hub starts. Restart the extra for a new
catalog. The source packages remain with their supplier. The store does
not copy the entire catalog into its data directory, scan the TV or a USB
drive, or fetch anything from the internet. A phone or USB catalog delivery
flow and online distribution are still open. With no catalog, you can
open and manage your installed apps.

These are deliberately small [data packages](src/package.rs). A package
has a versioned graph of at most 32 screens, up to four choices per screen
and two optional counters. Each transition needs a remote press. There
is no access to files, network, shell, credentials, TV commands or other
apps. Hub checks names, fields, lengths, destinations, duplicate choices
and reachability before accepting an offer. The publisher is **Lumo TV**
only for a complete match with one of the three apps built into this
version of Hub. A new version with the same ID, a changed choice or a
different title shows **Publisher unverified**. This tells you who
made the app as defined here. It cannot tell who delivered the file.
Use a known catalog. Android, browser, streaming
and arbitrary Linux binaries are outside this format. None of those is
presented as working here.

The maximum is 16 KiB per app and 12 installed apps, including disabled
ones. This keeps both the install and its temporary replacement small.
The displayed size is the compact package payload before library metadata
and filesystem allocation. A [single private library](src/library.rs)
holds installed packages, card order and AI permission. Changes stage,
sync, verify and rename that file. An uncommitted stage is discarded at
open. A damaged library is left untouched and Hub stays unavailable.
With default preferences, removing the last app leaves no library file.

### What else could run on this TV?

The [full catalog test](../docs/changes/hub.md#a-full-app-store) exercises
storage and navigation with all 12 slots filled. Only one app is in use
at a time. The limit belongs to this package format. It says nothing
about how many video players the M60-D1 could run.

| A viewer wants… | How it could work | What we know |
| --- | --- | --- |
| A game, quiz or step-by-step guide | A small local package, with each action driven by the remote | All three examples ran on the ARM guest. |
| An existing TV web app | The owner can install the optional Web Engine and a reviewed app package. | [Immich Lite and Litefin](../docs/changes/web.md#browsing-on-isolated-servers) opened on the TV. The guest displayed a full-screen photo through a test proxy and browsed a Jellyfin library. |
| Home Assistant to operate the TV | Pair through Phone Control. Keep the integration on the Home Assistant server. | Core discovered and controlled the lab TV. There is nothing to install from the store. |
| Films from a personal server | Choose [Lumo Player](../docs/lumo-player.md) on the first page. | Player offers Jellyfin, Navidrome, Immich and USB when installed. |
| A third-party streaming service | Evaluate each provider's TV player, sign-in, playback requirements, remote controls, memory use and removal independently. | No third-party player has passed those checks on this base. |

## Home Assistant

Start from **Settings → Home Assistant**. **Phone Control**
opens the same pairing controls as the TV menu. The other rows guide
setup with Up, Down or OK.

1. Connect the TV and Home Assistant to the same home network. Enable
   Network and Phone Control in System.
2. Select **Find this TV** in Hub. Look for the TV's network name
   below **Home Assistant**. It starts as **Lumo TV** and follows a
   rename. If the font cannot show the name, the subtitle stays
   **Control this TV**. In Home Assistant, open **Settings → Devices & services**
   and select the TV by name from the discovered devices.
3. For a new pairing, leave the access token blank. When the PIN appears
   on this TV, enter it in Home Assistant. If the TV is already paired,
   skip to the next step.
4. Select **Lumo Hub** from the media player's source list. Use the remote
   entity for arrows, OK, Back and Exit.

If the TV does not appear, check the network, Phone Control and device
discovery in Home Assistant. Lumo's own Phone Control handles the
connection. It works even when Hub is off. You need no add-on or Home
Assistant password on the TV. This setup lets Home Assistant operate
the TV. It gives the TV no access to lights, cameras or dashboards.

## Boundaries and rollback

The [base](../base/src/tv/hub.rs) selects the internal display path for
Hub. It handles all keys, timers, rendering and source changes. The
optional process supplies [bounded pages](../line/src/hub.rs) over a
private local socket. A worker asks for each page away from the
TV loop. A delayed answer cannot reclaim the screen. Only after a frame
and its focus have been drawn, clear of a departing menu, does OK act.
The [phone API](../phone/src/inputs.rs) exposes `lumohub` in both source
lists. The selected source is **Lumo Hub** from the moment the TV changes
inputs, including startup, menus and app playback. The phone waits for
the first Hub page before confirming a selection. The foreground app
is reported separately once its picture is visible.

The process runs as a separate unprivileged user. It has no network at all
and can never get more rights. The base also gives it a
[limit for its memory and starts it again if it hangs](../base/README.md#how-the-tv-stays-on).
The [supervisor](../base/src/parts.rs) adds the input only after Hub has
opened its library and socket. A stop, missing program or failed start
leaves the base usable. A lost page request times out after 2.5 seconds.
Choosing another source always cancels the visit.

**Turn off from outside Hub** with **Menu → System → Apps → Lumo Hub**. This
stops the process and removes the input. The base still has the switch
and ordinary input cards. Turning it back on keeps the owner's installed
apps and card order. A lab build without the extra needs no Hub files. Its only
program is `/system/bin/lumo-hub`, its own run directory is `/tmp/lumo-hub`
and its data is in `/data/lumo-hub`. A complete uninstall must also account
for an independently provided catalog. There is no second startup path,
saved firmware or device recovery here.

## AI tools

Each package is an extension of Hub. Its choices are available through
the same [stdio MCP server](src/mcp.rs). No package gets an independent
process. For the development catalog, use the host-only inspector.

```json
{
  "mcpServers": {
    "lumo_hub": {
      "command": "/absolute/path/to/lumo-hub-mcp",
      "args": ["/absolute/path/to/hub/catalog"]
    }
  }
}
```

The TV program also has `lumo-hub mcp catalog=DIR` for a read-only sample.
Only an explicit `lumo-hub mcp run=DIR` attaches to the private socket of
a particular running instance. It never looks for another TV. All paths
are absolute. There is no new network listener.

| Tool | Result |
| --- | --- |
| `hub_status` | Read the Hub input ID and name, sample or local scope, layout, default cards, permissions, saved favorites and revision. For the TV's actual selection use Phone Control's `tv_status`. |
| `hub_catalog` | Separate titles, versions, publishers and sizes for installed copies and offers. A null publisher for a listed version means unverified. Also reports permissions and skipped packages. |
| `hub_app` | Inspect a package by ID, including its publisher, permissions and first screen. |
| `hub_preview` | Follow numbered choices in a fresh, isolated session. Try `{"id":"quickcount","choices":[2,1,3,2,1]}`. |
| `plan_favorites` | Review one ordered replacement with its undo and a ten-minute lifetime. A null list restores the defaults. |
| `apply_favorites` | Requires the latest plan, unchanged state and `confirm: true`. A successful plan is used once. |

Favorite IDs are `tv.player`, `app.<package>`, `web.<package>`, `store`
and `inputs`. Saved cards come first in the specified order. Other cards
follow in their usual order. The TV supplies the actual Web app inventory
and hides unavailable cards. Settings stays separate.

Only the first four tools are advertised by default. **System → Apps → Lumo Hub**
shows the local AI client count and offers **AI edits** and **Disconnect
AI clients**. The owner controls edits. Refresh tool discovery after a
permission change. No tool installs or removes packages or controls a
physical device through this interface. The [TV remote tools](../docs/assistants.md)
and Home Assistant have their own pairing and permissions.

## Development checks

Run from the repository root with the locked dependencies available.
Use private SSD scratch for output and discard it when done.

| Command | Checks |
| --- | --- |
| `make test-base test-hub` | Base behavior, Hub, package tests, virtual remote, frame comparisons and a real process pair using stdio |
| `make check-base-remote` | Lumo Remote's released client against disposable TV services, including Home remapping and a full Scoreboard install, play, disable, re-enable, removal, exit to the first page and explicit HDMI selection |
| `make check-hub-assistant` | Home Assistant's pinned client on loopback after `make fetch-home-assistant` |
| `make check-hub-core HASS_PYTHON=/absolute/path/to/venv/bin/python` | Full Core discovery, PIN setup, source switching and remote keys on an isolated network. Use Python 3.14 and the [test dependencies](tests/core-requirements.txt). It creates a fresh configuration, uses no home network and installs nothing. |
| `make check-hub-arm` | Pixel identity of the host and ARMv7 renderers across the Hub pages and focus positions. No additional draws at rest. |
| `make check-hub-rights` | Private user and socket, catalog access, restart without the catalog and empty directories after removal. Requires user namespaces with subordinate IDs, `setpriv` and `jq`. |
| `make build-hub OUT=FOLDER` | Static ARMv7 binary and separate sample catalog for a lab build |
| `make build-hub-release OUT=NEW_FOLDER` | Private update for an existing Lumo-only release. Builds the matching base, phone service, inventory tool and Hub. Set `HUB_CATALOG` to supply other local offers. |
| `make check-hub-release` | Simulated release, private files, app permissions, version checks and transfer to a local command recorder |
| `make build-hub-catalog OUT=FOLDER` | Only the validated catalog. Both build targets accept `HUB_CATALOG=SOURCE` for a supplied directory of packages. |
| `make build-hub-inspector OUT=FOLDER` | Development-only, read-only MCP inspector for the sample catalog |

These checks do not install anything on a TV. See the [observations and
remaining limits](../docs/changes/hub.md) before considering any trial.
