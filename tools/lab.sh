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
products="$PWD/build/m60"
unset LAB_TEST_DIGITS
case "$mode" in
    fetch)
        python3 -B tools/sources.py "$sources" "$work" --fetch
        exit ;;
    build|test|wifi|bluetooth|hold)
        python3 -B tools/sources.py "$sources" "$work" ;;
    run|panel|switch|fallback|corrupt|unmarked) ;;
    *) echo 'Unknown lab target' >&2; exit 2 ;;
esac

case "$mode" in
    build|test)
        bash tools/namespace.sh "$work" "$sources" "$mode"
        if [[ "$mode" == build ]]; then
            python3 -B tools/products.py "$work/products" --install
        fi
        exit ;;
    wifi|bluetooth|hold)
        export LAB_TEST_DIGITS
        LAB_TEST_DIGITS=$(python3 -c 'import secrets; print(f"0{secrets.randbelow(1000):03d}")')
        bash tools/namespace.sh "$work" "$sources" fixture
        products="$work/products" ;;
esac

python3 -B tools/products.py "$products"
if [[ ! -f "$emulator/sim/engines.py" ]]; then
    echo 'Set LUMO_EMULATOR to the Lumo TV Emulator checkout. See docs/build.md.' >&2
    exit 1
fi
if [[ ! -f "$sources/phone/bumble/controller.py" ]]; then
    echo 'Prepare the virtual phone with make fetch.' >&2
    exit 1
fi
args=()
if [[ "$mode" != run ]]; then args+=(--check "$mode"); fi
PYTHONPATH="$emulator:$sources/phone" /usr/bin/python3 -sB lab/run.py "$products" "${args[@]}"
