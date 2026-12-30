#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# The production layout with tiny nonfunctional programs and synthetic owner files.
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")/.." && pwd)
cd "$1"
mkdir -p programs
for name in net phone cast start fallback hostkey Dropbear-LICENSE musl-COPYRIGHT; do
    case "$name" in
        *-*) file=$name ;;
        *) file=lumo-$name ;;
    esac
    printf '%s\n' "$name" > "programs/$file"
done
printf '%s' "$2" > programs/lumo-base
if [[ ${TEST_ADDITIONS:-} == yes ]]; then
    mkdir programs/additions
    echo player > programs/additions/lumo-player-2
    echo licence > programs/additions/Codec2-LICENSE
    echo rights > programs/additions/lumo-extra-COPYRIGHT
fi
hub=()
if [[ -n ${TEST_PLAYER:-} ]]; then
    mkdir -p programs/{additions,catalog}
    echo offer > programs/catalog/first.lumo
    echo hub > programs/lumo-hub
    [[ $TEST_PLAYER == nohub ]] || hub=(--hub)
    if [[ $TEST_PLAYER != old ]]; then
        printf '%s' "$TEST_DOOR" >> programs/lumo-base
    fi
    case "$TEST_PLAYER" in
        mismatch) echo /tmp/lumo-base/player-9000.sock >programs/additions/lumo-player ;;
        missing) ;;
        *) echo "$TEST_DOOR" >programs/additions/lumo-player ;;
    esac
    if [[ $TEST_PLAYER == ambiguous ]]; then
        echo /tmp/lumo-base/player-9000.sock >>programs/additions/lumo-player
    fi
    if [[ $TEST_PLAYER != nonotice ]]; then
        echo rights >programs/additions/Player-CA-COPYRIGHT
    fi
    # Actual C file names in the program and the removal list in the starter.
    case $TEST_PLAYER in
        music|more) printf 'music.json\0' >> programs/additions/lumo-player ;;
        photos) printf 'photos.json\0' >> programs/additions/lumo-player ;;
        access|short) printf 'music.json\0access.json\0' >> programs/additions/lumo-player ;;
    esac
    names='session.json session.new music.json music.new photos.json photos.new'
    case $TEST_PLAYER in
        more|removed|short) echo "$names" >> programs/lumo-start ;;
        access|all-removed) echo "$names access.json access.new" >> programs/lumo-start ;;
    esac
    if [[ $TEST_PLAYER == removed || $TEST_PLAYER == legacy-removal || $TEST_PLAYER == all-removed ]]; then
        rm programs/additions/{lumo-player,Player-CA-COPYRIGHT}
        rmdir programs/additions
    fi
fi
parts=()
if [[ $# == 3 ]]; then
    mkdir -p parts/wifi
    printf 'test %s\n' "$3" > parts/authorized_keys
    echo stub > parts/wifi/bcm43569a2-firmware.bin
    echo stub > parts/wifi/bcm43569a2.nvm
    parts=(parts)
fi
bash "$here/tree.sh" "${hub[@]}" programs tree "${parts[@]}"
tar --format=ustar --numeric-owner --mtime=@0 --owner=0 --group=0 --sort=name -cf - tree
