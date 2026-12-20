# SPDX-License-Identifier: GPL-2.0-or-later
SHELL := /bin/bash
.DEFAULT_GOAL := help
CHECKS := panel switch hold wifi bluetooth focus hdmi hdmi5 motion audio restart reconnect remote clip hd tracks stream transcode jellyfin-tv sender uhd uhd-long uhd-seek apps login offline app-exit fallback corrupt unmarked
.PHONY: test-apps help fetch fetch-jellyfin fetch-sender build test run run-jellyfin run-transcode run-sender run-uhd check-jellyfin check-cast-release $(addprefix check-,$(CHECKS))
.PHONY: reproduce review review-changes test-stock test-lab
help:
	@echo 'Lumo TV for the existing M60-D1 SmartCast system'
	@echo 'make reproduce        Review Settings, Exit, storage and the emulator timing'
	@echo 'make review           Compare saved Settings timings and visible HDMI return'
	@echo 'make review-changes   Check navigation, controls, storage sessions and rollback'
	@echo 'make test             Run the offline userspace checks'
	@echo 'See docs/build.md for saved process reports. No TV connection is needed.'

reproduce:
	@python3 -sB tools/m60_results.py

review:
	@python3 -sB tools/stock_review.py settings

review-changes:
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
