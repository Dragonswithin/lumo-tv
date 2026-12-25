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
base_tasks := test-base build-base check-base-remote check-base-rights
.PHONY: $(home_tasks) $(base_tasks)
help:
	@echo 'Lumo TV development checks for the existing M60-D1 firmware'
	@echo 'make test-base        Check format, lints and tests of the base on this computer'
	@echo 'make build-base OUT=FOLDER   Build the programs of the base for the TV'
	@echo 'make check-base-remote   Run the tests of Lumo Remote against the phone control'
	@echo 'make check-base-rights   Check that the phone control gives up root and keeps its files'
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
