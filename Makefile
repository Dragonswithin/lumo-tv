# SPDX-License-Identifier: GPL-2.0-or-later
SHELL := /bin/bash
.DEFAULT_GOAL := help
.PHONY: help fetch build test run check-panel check-switch check-hold check-wifi check-bluetooth check-fallback check-corrupt check-unmarked
help:
	@echo 'make fetch              Download and verify the public build inputs'
	@echo 'make build              Compile the isolated M60-D1 components'
	@echo 'make test               Run the Rust host checks'
	@echo 'make run                Open the virtual TV and phone together'
	@echo 'make check-panel        Check Volume +, Volume - and Input'
	@echo 'make check-switch       Cancel and switch between the two links'
	@echo 'make check-hold         Reopen setup and keep the existing phone'
	@echo 'make check-wifi         Pair over the isolated LAN in a disposable test build'
	@echo 'make check-bluetooth    Pair over LE with the LAN disconnected'
	@echo 'See docs/build.md for individual boot checks. No physical TV targets.'

fetch build test run:
	@bash tools/lab.sh $@

check-panel check-switch check-hold check-wifi check-bluetooth check-fallback check-corrupt check-unmarked:
	@bash tools/lab.sh $(@:check-%=%)
