#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail
umask 077
ulimit -c 0
cd "$(dirname "$0")/.."
work=$(mktemp -d /var/tmp/lumo-tv.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
export TMPDIR="$work" PYTHONDONTWRITEBYTECODE=1
sources=${LUMO_SOURCES:-"$PWD/sources"}
emulator=${LUMO_EMULATOR:-"$PWD/../lumo-tv-emulator"}
mode=${1:-run}
case "$mode" in
    run|run-*) ;;
    *)
        unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
        export QT_QPA_PLATFORM=offscreen XDG_RUNTIME_DIR="$work"
        ;;
esac
products="$PWD/build/m60"
unset LAB_TEST_DIGITS
dependency=
case "$mode" in
    fetch-jellyfin|fetch-sender)
        python3 -B tools/sources.py "$sources" "$work" "--${mode#fetch-}" --fetch
        exit ;;
    jellyfin)
        python3 -B tools/sources.py "$sources" "$work" --jellyfin
        bash tools/jellyfin.sh "$work" "$sources"
        exit ;;
    fetch)
        python3 -B tools/sources.py "$sources" "$work" --fetch
        exit ;;
    run-jellyfin|run-transcode|run-sender|run-uhd|jellyfin-tv|apps|login|hd|tracks|stream|transcode|sender|uhd|uhd-long|uhd-seek)
        dependency=--jellyfin
        if [[ $mode == *sender ]]; then dependency=--sender; fi
        python3 -B tools/sources.py "$sources" "$work" "$dependency"
        if [[ $mode != run-* ]]; then
            python3 -B tools/sources.py "$sources" "$work"
        fi ;;
    build|test|apps-test|remote|wifi|bluetooth|focus|hold|hdmi|hdmi5|motion|audio|restart|reconnect|offline|app-exit|clip)
        python3 -B tools/sources.py "$sources" "$work" ;;
    run|panel|switch|fallback|corrupt|unmarked) ;;
    *) echo 'Unknown lab target' >&2; exit 2 ;;
esac

case "$mode" in
    remote)
        bash tools/namespace.sh "$work" "$sources" remote
        remote=${LUMO_REMOTE:-"$PWD/../lumo-remote"}
        cmp "$work/products/lumo-tv-v1.json" "$remote/app/src/test/resources/lumo-tv-v1.json"
        echo 'Lumo Remote JVM fixture matches both firmware transports.'
        exit ;;
    build|test|apps-test)
        bash tools/namespace.sh "$work" "$sources" "$mode"
        if [[ "$mode" == build ]]; then
            python3 -B tools/products.py "$work/products" --install
        fi
        exit ;;
    wifi|bluetooth|focus|hold|hdmi|hdmi5|motion|audio|restart|reconnect|offline|app-exit|clip|jellyfin-tv|apps|login|hd|tracks|stream|transcode|sender|uhd|uhd-long|uhd-seek)
        export LAB_TEST_DIGITS
        LAB_TEST_DIGITS=$(python3 -c 'import secrets; print(f"0{secrets.randbelow(1000):03d}")')
        bash tools/namespace.sh "$work" "$sources" fixture
        products="$work/products" ;;
esac

python3 -B tools/products.py "$products"
if [[ ! -f "$emulator/sim/engines.py" ]]; then
    echo 'Set LUMO_EMULATOR to the Lumo TV Emulator checkout.' >&2
    exit 1
fi
if [[ ! -f "$sources/phone/bumble/controller.py" ]]; then
    echo 'Prepare the virtual phone with make fetch.' >&2
    exit 1
fi
args=()
if [[ -n ${dependency:-} ]]; then args+=(--library "$sources"); fi
if [[ $mode == run-uhd ]]; then args+=(--uhd); fi
if [[ $mode == run-sender ]]; then args+=(--sender); fi
if [[ "$mode" == run-transcode ]]; then args+=(--transcode); fi
export PYTHONPATH="$emulator:$sources/phone"
if [[ "$mode" == focus || "$mode" == reconnect ]]; then
    for link in wifi bluetooth; do
        /usr/bin/python3 -sB lab/run.py "$products" --check "$mode-$link"
    done
else
    if [[ $mode != run && $mode != run-* ]]; then args+=(--check "$mode"); fi
    /usr/bin/python3 -sB lab/run.py "$products" "${args[@]}"
fi
