# Who does each job on Lumo TV

December 28, 2026 · M60-D1 · 11.0.120.1-1

The [survey](index.md#the-program-inventory) describes the earlier
SmartCast system. The [reference TV](../handoff.md) now starts Lumo
alone. The two systems have different process boundaries. This audit
follows a job from its input to the program responsible for its result.
A source link establishes an implementation. Only a named observation
establishes what ran on the TV. The [issue register](../issues.md)
owns outstanding checks and the [installation guide](../install.md)
describes the separate path for new owners.

## Controls and hardware

| Earlier role | Responsibility on Lumo | Evidence and remaining work |
| --- | --- | --- |
| `sysapp` | [Base](../../base/src/tv.rs) selects sources and owns settings, volume, screen blanking and the menu. The [keyboard](../../base/src/keyboard.rs) accepts remote and rear buttons. | HDMI-5 and the return from Cast work on the reference set. Check persistence, all timing and wake paths, missing settings, accessibility and caption controls. |
| `amapp` | [Keys](../../base/src/keys.rs) route to the current visit. [Parts](../../base/src/parts.rs) starts and watches optional services. [Hub locks](../../base/src/tv/hub/locks.rs) cover app entry. | Test lost focus, failed start, lock on resume and a clean return to the prior input. A selected source alone cannot prove that an app opened. |
| `plfApp` | Base handles the [panel](../../base/src/panel.rs), [input capabilities](../../base/src/edid.rs), [picture](../../base/src/picture.rs), [CEC](../../base/src/cec.rs) and [sound](../../base/src/sound.rs). | See [hardware](../hardware.md). Confirm each HDMI port, actual HDR, cable fallback, room-light response, optical, ARC, analog and the internal speakers separately. Analog video remains open. |
| `RS232Server` | The [controller](../../base/src/controller.rs) accepts the TV's own buttons and IR. Base also handles CEC. | The [rear-button lab](../bluetooth.md#first-use-and-replacement-on-bare-base) paired and removed a phone, then reconnected its replacement. Verify physical button timing and network pairing. Leave physical Bluetooth untouched. |
| `viziosdkd` | [Base client rights](../../base/src/clients/rights.rs) restrict local operations. [Line](../../line/src/lib.rs) defines the exchanges between Lumo programs. | Review each caller, denied operations, recovery after a broken socket and independence of network and login. Third-party SDK clients have no implied access. |
| viziondk libs | The same typed interfaces carry settings, keys, pages and movie messages. [Media](../../line/src/cast/media.rs) separates the decoder from clients. | A matching Base is required for the current [Player protocol](../lumo-player.md). Check changes with their inverse. No general compatibility layer for stock middleware is provided. |
| bluetooth.remote image | [Virtual accessory and pairing labs](../bluetooth.md) model the remote, focus and replacement. | The full Wi-Fi and Bluetooth first screen is still in the earlier virtual Home setup. Transfer its behavior to Base. Keep Bluetooth virtual, with the TV advertising and the phone connecting. |

## Local network and phone

| Earlier role | Responsibility on Lumo | Evidence and remaining work |
| --- | --- | --- |
| `manage` | [Phone Control](../../phone/src/api.rs) provides pairing, keys, device and power state, menus and foreground app readback. [Paired devices](../../phone/src/pages.rs) supports review and removal on the TV. | [Current API](../phone-api.md#phone-control-on-the-bare-system). Check app reporting, missing values, original Android meanings, replacement and Home Assistant together. |
| `lighttpd` | [Phone server](../../phone/src/server.rs) and [HTTP reader](../../phone/src/http.rs) handle local requests directly. | Keep permissions separate for ordinary remotes and assistants. Check unpaired, deleted and revoked controllers and reconnection after an address change. |
| `viziomDNSApp` and `mdnsd` | Phone Control [announces](../../phone/src/announce.rs) and [answers](../../phone/src/responder.rs) discovery. The optional receiver owns Cast discovery. | [Home Assistant Core](../changes/hub.md#finding-lumo-tv-in-home-assistant) discovered the TV and paired in isolation. Test discovery and control on the home network with the firewall on. |
| `sigma_sntpd` | [Network time](../../net/src/clock.rs) supplies time samples for the [Base clock](../../base/src/tv/clock.rs). | Check automatic sync, loss of sync, manual time, zone and daylight changes. A device on HDMI has its own clock. |
| Cirrent agent suite | [Network pages](../../net/src/menu.rs) let the viewer select a network and enter a password locally. | Complete first setup without a provisioned phone. Do not depend on an external provisioning service. |
| `dhcpcd` | [Network](../../net/src/dhcp.rs) handles addressing with [cable](../../net/src/cable.rs), [leases](../../net/src/lease.rs) and [manual settings](../../net/src/fixed.rs). | Check renewals, DHCP failure, link changes, address conflicts and reachability of the owner's login. |
| `wpa_supplicant` | [Wi-Fi station](../../net/src/station.rs) and [network selection](../../net/src/network.rs) handle connections. | Qualify real networks, protected management and reconnect. Keep unsupported Wi-Fi modes visible. |
| `iperf` | The [connection check](../../net/src/check.rs) is an explicit local diagnostic. | No resident bandwidth server is needed for ordinary TV use. Keep performance tests separate. |

## Programs, data and playback

| Earlier role | Responsibility on Lumo | Evidence and remaining work |
| --- | --- | --- |
| `install_manager` | [Start](../../start/src/lib.rs) validates system packages. [USB update](../../first/src/drive.rs) and [Hub packages](../../hub/src/package.rs) are separate flows. | Signed first trials ran over SSH and a virtual drive. Physical staging, independent undo on a dual installation, key rollover, publisher identity and app permissions still need proof. |
| `storaged` | [Base settings](../../base/src/store.rs) and private per-service folders keep state. [Reset](../../base/src/reset.rs) coordinates cleanup with the services stopped. | Guest interruption checks preserved administrative access and kept old sessions closed. Exercise the packaged reset only on disposable data. Check install, update, sign-out and removal separately. |
| `cast_control_app` | [Base Cast selection](../../base/src/tv/casting.rs) controls input choice, wake and return. [Cast launcher](../../cast/src/main.rs) manages the optional receiver. | A guest receiver failure returned to HDMI in 5.24 s. Qualify the corresponding build on the TV, including loss of network, locked inputs and failures during a film. |
| `/system/chrome` | Google's existing owner-local receiver remains an optional extra. Lumo provides its [media path](../../base/src/media.rs) and settings. | [Picture and timing evidence](../issues.md) differs by codec and sender. Large HLS segments stall. Require two independent senders, streaming service acceptance and verified owner controls over state and updates. |
| conjure / cobalt | The optional [Web Engine](../../web/README.md) hosts selected web apps under Hub. [Player](../lumo-player.md) handles a separate native Jellyfin session. | Check Litefin and Immich Lite separately through navigation, presentation, lost connections, return and logout. A browser opening a login page cannot establish playback. |
| `amazonHawaiiServer` | No compatible official client has been demonstrated. Lumo does not redistribute or implement a publisher's service. | Keep unsupported services absent. Netflix and Disney+ require their own authorized Cast and TV app checks. |

## Other duties at startup

* The [locked components](../board.md#never-change) retain startup,
  device events, drivers and chip firmware. New-owner trials preserve
  the existing startup path and the owner's login. A key-only fallback
  is independent of a working menu.
* Local [logging](../../base/src/log.rs) and [restart handling](../../base/src/restart.rs)
  support diagnosis. The old reporting clients have no role in Base.
  Audit each optional publisher's separate network behavior. Preserve
  consent, disable and removal choices.
* USB update delivery and USB movie playback are different jobs.
  A successful update proves nothing about showing files from a drive.
  Check media files, high-resolution photos and caption sources separately.
* Optional programs must release movie resources when leaving,
  return focus to the intended input and leave the core usable after
  removal. Verify both process exit and what appears on the panel.
