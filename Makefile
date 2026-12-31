# SPDX-License-Identifier: GPL-2.0-or-later
SHELL := /bin/bash
.DEFAULT_GOAL := help
CHECKS := panel switch hold wifi bluetooth focus hdmi hdmi5 motion audio restart reconnect remote clip hd tracks stream transcode jellyfin-tv sender uhd uhd-long uhd-seek apps login offline app-exit fallback corrupt unmarked
.PHONY: test-apps help fetch fetch-jellyfin fetch-sender build test run run-jellyfin run-transcode run-sender run-uhd check-jellyfin check-cast-release $(addprefix check-,$(CHECKS))
.PHONY: reproduce review review-changes review-candidates test-stock test-lab
.PHONY: manager-demo manager-replay test-manager check-manager-arm
.PHONY: manager-status manager-view install-manager-view remove-manager-view
home_tasks := test-home check-home-arm check-home-remote check-home-rollback \
              fetch-home-radio check-home-accessories check-home-phone check-home-phone-arm \
              fetch-home-fallback check-home-fallback check-home-starter check-home-service \
              fetch-home-assistant check-home-assistant
base_tasks := fetch-base fetch-bluetooth fetch-cast-media build-cast-media build-cast-release test-cast-player check-line-users test-base test-web test-player check-player-server check-player-mp4 check-player-versions check-player-vp9 check-player-uhd check-player-conversion check-player-portrait check-player-discovery check-player-service check-player-change check-player-interruption check-player-seek check-player-access check-player-hub check-player-captions check-player-library check-player-music check-player-books check-player-pictures fetch-player-navidrome check-player-navidrome check-player-immich check-player-files fetch-player-roots check-player-arm build-player check-player-release build-player-release check-desktop-release build-base build-player-inspector build-web-inspector check-base-remote check-first-phone check-base-rights \
              test-hub check-hub-assistant check-hub-core check-hub-arm check-hub-rights \
              build-hub build-hub-catalog build-hub-inspector build-hub-release check-hub-release build-base-update build-part-update
.PHONY: test-desktop build-desktop build-desktop-helper
.PHONY: $(home_tasks) $(base_tasks) build-web-release check-release-assets
help:
	@echo 'Lumo TV development checks for the existing M60-D1 firmware'
	@echo 'make test-base        Check format, lints and tests of the base on this computer'
	@echo 'make check-release-assets   Test source selection and the two signed delivery records'
	@echo 'make fetch-base       Get the dependencies of the reversible first build'
	@echo 'make build-base OUT=FOLDER   Build the programs of the base for the TV'
	@echo 'make build-base-update HUB_BASE=ARCHIVE OUT=NEW_FOLDER   Change only lumo-base in a saved release'
	@echo 'make build-part-update PART=hub|network|phone|updater HUB_BASE=ARCHIVE OUT=NEW_FOLDER   Change only that part'
	@echo 'make test-cast-player    Test the Cast decoder, playback controls and video output offline'
	@echo 'make fetch-cast-media    Fetch the Rust target for the optional Cast library'
	@echo 'make build-cast-media CAST_LIB=FOLDER OUT=FOLDER   Link the receiver library against a private copy of /lib'
	@echo 'make build-cast-release HUB_BASE=ARCHIVE CAST_LIB=FOLDER OUT=NEW_FOLDER   Prepare a private Chromecast playback update'
	@echo 'make check-first-phone   Pair and replace a phone on bare Base with virtual rear keys and Bluetooth'
	@echo 'make check-base-remote   Run the tests of Lumo Remote against the phone control'
	@echo 'make check-base-rights   Check that the phone control gives up root and keeps its files'
	@echo 'make test-hub         Test the optional Lumo Hub input, its store and local apps'
	@echo 'make test-web         Check the Web Engine controller, packaging and stdio MCP'
	@echo 'make test-desktop     Check the program of the optional Lumo Desktop'
	@echo 'make check-desktop-release   Check adding, updating and removing that program offline'
	@echo '    build-base-update and build-part-update take DESKTOP_ACTION=add|update|remove, also PART=desktop'
	@echo 'make build-desktop OUT=FOLDER   Build that program and its stand-in for Base for the TV'
	@echo 'make build-desktop-helper IMAGE=FILE OUT=FOLDER   Build the program inside the desktop image'
	@echo 'make test-player      Test Lumo Player and its stand-in server on loopback'
	@echo 'make check-player-vp9         Check original VP9 packets, seeks and ten-bit conversion'
	@echo 'make check-player-portrait    Compare rotated and upright phone pictures from Jellyfin'
	@echo 'make check-player-conversion  Check AVC fallback on a temporary Jellyfin'
	@echo 'make check-player-hub   Visit Player from Home with a temporary Jellyfin'
	@echo 'make check-player-captions  Change captions on a paused Jellyfin picture'
	@echo 'make check-player-library  Find home videos behind photos and read odd subtitles'
	@echo 'make check-player-music  Go through artists and albums and play one on a temporary Jellyfin'
	@echo 'make check-player-books  Go on in audiobooks of one and of many files on a temporary Jellyfin'
	@echo 'make check-player-pictures  Get posters and covers from a temporary Jellyfin'
	@echo 'make fetch-player-navidrome  Fetch the Navidrome release for the next check'
	@echo 'make check-player-navidrome  Hear music from a temporary Navidrome, alone and beside Jellyfin'
	@echo 'make check-player-immich  See photos from a temporary Immich, if Docker has its images already'
	@echo 'make check-player-access   Check Player MCP permissions with Jellyfin'
	@echo 'make check-player-discovery  Find and sign in to Jellyfin on an isolated LAN'
	@echo 'make check-player-service  Check a private Player visit with Jellyfin'
	@echo 'make check-player-interruption   Resume after losing a Jellyfin conversion'
	@echo 'make check-player-change  Recover from a larger AVC sequence during playback'
	@echo 'make check-player-seek  Jump in a Matroska file without a cue index'
	@echo 'make check-player-files    Compare the Player reader with ffprobe'
	@echo 'make check-player-uhd      Check the silent 4K video track from PLAYER_UHD=FILE'
	@echo 'make check-player-mp4      Check direct MP4 and fallback on a temporary Jellyfin'
	@echo 'make check-player-versions Resume the version selected on another Jellyfin client'
	@echo 'make check-player-server   Check Player with a temporary Jellyfin and silent video'
	@echo 'make build-web-release OUT=NEW_FOLDER   Prepare Hub and its optional WebKit runtime'
	@echo 'make fetch-player-roots    Fetch just the trusted public roots used by Player'
	@echo 'make check-player-arm      Start a private ARMv7 Player and read its sample MCP'
	@echo 'make check-player-release   Check Player install, replacement and removal offline'
	@echo 'make build-player-release PLAYER_ACTION=add|update|remove HUB_BASE=ARCHIVE OUT=NEW_FOLDER'
	@echo '    PLAYER_WITH_BASE=only includes Base and keeps the installed starter and USB updater'
	@echo '    PLAYER_WITH_BASE=1 includes Base, starter and any installed USB updater on add or update'
	@echo 'make build-player OUT=NEW_FOLDER   Build the optional ARMv7 Player twice'
	@echo 'make build-player-inspector OUT=FOLDER   Build the offline Player MCP for development'
	@echo 'make build-web-inspector OUT=FOLDER   Build the read-only release MCP on the PC'
	@echo 'make check-hub-assistant   Pair the Home Assistant library and select Hub on loopback'
	@echo 'make check-hub-core HASS_PYTHON=PATH   Test with a disposable Home Assistant Core'
	@echo 'make check-hub-arm    Compare native and ARMv7 Hub screens in private scratch'
	@echo 'make check-hub-rights   Check private Hub access and an install without its catalog'
	@echo 'make build-hub OUT=FOLDER   Build the optional ARMv7 Hub separately from the base'
	@echo 'make build-hub-release OUT=NEW_FOLDER   Prepare a private update from the saved Lumo release, offline'
	@echo 'make check-hub-release    Test the update package with a simulated owner and TV'
	@echo 'make build-hub-catalog OUT=FOLDER   Prepare an independent catalog from HUB_CATALOG or hub/catalog'
	@echo 'make build-hub-inspector OUT=FOLDER   Build the read-only sample catalog MCP for development'
	@echo 'make test-home        Test Home navigation and idle behavior offscreen'
	@echo 'make check-home-arm   Compare complete native and ARM frames'
	@echo 'make check-home-remote   Check Lumo Remote compatibility on the JVM'
	@echo 'make check-home-rollback   Rehearse app transfer and rollback in private scratch'
	@echo 'make fetch-home-radio   Fetch only the virtual Bluetooth dependencies'
	@echo 'make check-home-accessories   Pair three virtual Bluetooth devices with the app test'
	@echo 'make check-home-phone   Pair, control Home and reconnect with three accessories'
	@echo 'make fetch-home-fallback   Fetch only the backup root login sources'
	@echo 'make check-home-fallback   Build the key-only backup login and test it on loopback'
	@echo 'make check-home-starter   Test starting with the TV and the return to the stock program'
	@echo 'make check-home-service   Run the manager with a made-up TV, break its parts and restart it'
	@echo 'make fetch-home-assistant   Fetch only the library that Home Assistant uses'
	@echo 'make check-home-assistant   Control the lab with that library, then turn the extra off and remove it'
	@echo 'make check-home-phone-arm   Run the same phone test with an ARMv7 service'
	@echo 'make manager-demo     Simulate switching, launching an app and returning to HDMI'
	@echo 'make manager-replay   Observe saved Lumo CLI status JSON on standard input'
	@echo 'make test-manager     Test the Rust manager and its idle behavior on Linux'
	@echo 'make check-manager-arm   Run the same cases on an emulated ARM CPU'
	@echo 'make manager-status   Read one input and signal snapshot using paired Lumo CLI'
	@echo 'make manager-view     Open the read-only desktop window (PySide6)'
	@echo 'make install-manager-view   Add Lumo TV Status to the current Linux desktop'
	@echo 'make remove-manager-view    Remove only the desktop viewer and its command'
	@echo 'make reproduce        Compare Settings, Exit, storage, PC commands, camera results and guest timings'
	@echo 'make review           Compare saved Settings timings and visible HDMI return'
	@echo 'make review-changes   Check navigation, controls, storage sessions and rollback'
	@echo 'make review-candidates  Compare CPU, callbacks and first and repeat openings'
	@echo 'make test             Run the offline userspace checks'
	@echo 'See docs/build.md for saved process reports. No TV connection is needed.'

$(home_tasks):
	@bash tools/home.sh $@

check-release-assets:
	@python3 -BI tools/test_release_assets.py
	@python3 -BI tools/test_unreleased.py
	@python3 -BI tools/test_streaming_put.py
	@python3 -BI tools/test_device_number.py

test-desktop:
	@bash desktop/build.sh test

build-desktop:
	@bash desktop/build.sh arm "$(OUT)"

build-desktop-helper:
	@bash desktop/build.sh helper "$(OUT)" "$(IMAGE)"

build-web-release:
	@bash web/build.sh

$(base_tasks):
	@bash tools/base.sh $@

manager-demo manager-replay test-manager check-manager-arm manager-status manager-view install-manager-view:
	@bash tools/manager.sh $@

remove-manager-view:
	@python3 -Bs manager/install_view.py --remove

reproduce:
	@python3 -sB tools/m60_results.py

review:
	@python3 -sB tools/stock_review.py settings

review-candidates:
	@echo 'Physical M60-D1 on HDMI-5, 1080p120 SDR with both accepted changes'
	@python3 -sB tools/m60_latency.py examples/m60-tv-menu.json
	@echo
	@python3 -sB tools/m60_menu_pair.py
	@echo
	@python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-idle.csv
	@python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-repeat.csv
	@python3 -sB tools/m60_windows.py examples/m60-tv-hdmi5-exit.csv --versus-back examples/m60-tv-hdmi5-back.csv
	@echo
	@echo 'Read-only observer in a guest with no source'
	@python3 -sB tools/m60_windows.py examples/m60-guest-ui.csv
	@echo
	@python3 -sB tools/m60_trials.py
	@echo
	@python3 -sB tools/m60_trials.py --infrared
	@echo
	@python3 -sB tools/m60_trials.py --rapid
	@echo
	@python3 -sB tools/m60_trials.py --scheduler
	@echo
	@python3 -sB tools/m60_trials.py --worker
	@echo
	@python3 -sB tools/m60_trials.py --ordinary
	@echo
	@python3 -sB tools/m60_trials.py --reversals
	@echo
	@python3 -sB tools/m60_services.py
	@echo
	@python3 -sB tools/stock_review.py controls examples/m60-controls.csv
	@echo
	@echo 'Saved physical HDMI-5 observation, including the seven processes under review'
	@python3 -sB tools/stock_review.py runtime examples/m60-residents.csv --total-ticks 242597

review-changes:
	@python3 -sB tools/m60_manager_idle.py
	@echo
	@python3 -sB tools/stock_review.py quick
	@echo
	@python3 -sB tools/stock_review.py controls
	@echo
	@python3 -sB tools/stock_review.py controls examples/storage-controls.csv --candidate wait
	@echo
	@python3 -sB tools/stock_review.py sessions
	@echo
	@python3 -sB tools/stock_review.py rollback

test: test-stock

test-stock:
	@python3 -sB tools/test_stock_review.py
	@python3 -sB tools/test_m60.py
	@python3 -sB tools/test_m60_observe.py
	@python3 -sB tools/test_m60_manager_idle.py
	@python3 -sB tools/test_m60_latency.py
	@python3 -sB tools/test_m60_trials.py
	@python3 -sB tools/test_m60_services.py
	@python3 -sB tools/test_m60_sources.py
	@python3 -sB tools/test_cast.py

test-lab:
	@bash tools/lab.sh test

test-apps:
	@bash tools/lab.sh apps-test

fetch fetch-jellyfin fetch-sender build run run-jellyfin run-transcode run-sender run-uhd:
	@bash tools/lab.sh $@

check-jellyfin $(addprefix check-,$(CHECKS)):
	@bash tools/lab.sh $(@:check-%=%)

check-cast-release:
	@python3 -sB tools/check_cast.py
