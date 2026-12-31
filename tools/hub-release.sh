#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Assemble a private Lumo-only update. No network, device, USB drive or
# signing key is involved. Run from tools/base.sh after both builds agree.
set -euo pipefail
umask 077
export LC_ALL=C
saved=$1 parts=$2 binaries=$3 catalog=$4 out=$5 mode=${6:---hub}
[[ $mode == --base || $mode == --base-hub || $mode == --hub || $mode == --hub-web || $mode == --web || $mode == --cast || $mode == --cast-receiver ||
    $mode == --cast-library || $mode == --cast-launcher || $mode == --network || $mode == --base-network || $mode == --phone || $mode == --updater ||
    $mode == --base-hub-network || $mode == --base-phone-network || $mode == --base-phone-updater || $mode == --bluetooth || $mode == --desktop ||
    $mode == --hub-program || $mode == --web-controller || $mode == --player-add || $mode == --player-update || $mode == --player-remove ||
    $mode == --player-add-with-base || $mode == --player-update-with-base ||
    $mode == --player-add-with-base-phone || $mode == --player-update-with-base-phone ||
    $mode == --player-add-with-base-hub || $mode == --player-update-with-base-hub ||
    $mode == --player-add-with-base-only || $mode == --player-update-with-base-only ]] || exit 2
work=$(mktemp -d "${TMPDIR:-/var/tmp}/hub-release.XXXXXXXX")
publish=
cleanup() {
    rm -rf -- "$work"
    if [[ -n $publish ]]; then rm -rf -- "$publish"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
stop() { echo "$*" >&2; exit 2; }
[[ ! -e $out && ! -L $out ]] || stop 'Use a new directory for this release.'
[[ -s $parts/authorized_keys && -d $parts/wifi ]] || stop 'Missing saved TV parts.'
# Check both the name the owner selected and the file a link points to.
# A dangling marker also withdraws a release.
check_release_files() {
    local file marker
    for file in "$@"; do
        marker=$(dirname -- "$file")/SUPERSEDED
        [[ -f $file && ! -e $marker && ! -L $marker ]] ||
            stop 'Use a current, verified release.'
    done
}
source_archive=$(realpath -e -- "$saved")
check_release_files "$saved" "$source_archive"
files=$work/programs
mkdir "$files"
[[ $(stat -c %s -- "$source_archive") -le 67108864 ]] || stop 'Oversized release.'
head -c 67108865 -- "$source_archive" > "$work/saved.tar"
python3 -BI start/release.py "$work/saved.tar" --save-additions "$files/additions" >/dev/null
tar -tf "$work/saved.tar" > "$work/list"

# Take only known regular files, never extract paths or links supplied by
# the archive. Rebuilding the input below checks the entire inventory,
# settings for the owner, links, modes, version and bytes before proceeding.
take() {
    tar -xOf "$work/saved.tar" "tree/$1" > "$files/${1##*/}"
    [[ -s $files/${1##*/} ]] || stop 'A saved program or license is missing.'
}
for name in base phone start net hostkey fallback cast; do take "bin/lumo-$name"; done
# Keep the installed USB updater across unrelated changes. Earlier
# releases have no updater, and only --updater adds one.
if grep -qxF tree/bin/lumo-update "$work/list"; then
    take bin/lumo-update
fi
if grep -qxF tree/bin/libcast_lumo.so "$work/list"; then
    # The withdrawn chip player also has a bridge, but no software
    # decoder notice. An older archive may have no SUPERSEDED marker.
    grep -qxF tree/etc/licenses/FFmpeg-LICENSE "$work/list" ||
        stop 'Refusing a withdrawn or incomplete Cast player.'
    take bin/libcast_lumo.so
fi
for name in Dropbear-LICENSE musl-COPYRIGHT; do take "etc/licenses/$name"; done
if grep -qxF tree/etc/licenses/FFmpeg-LICENSE "$work/list"; then
    take etc/licenses/FFmpeg-LICENSE
fi
extra=()
if grep -qxF tree/bin/lumo-hub "$work/list"; then
    extra=(--hub)
    take bin/lumo-hub
    if grep -qxF tree/bin/lumo-web "$work/list"; then
        extra=(--hub-web)
        take bin/lumo-web
        [[ $mode != --hub ]] || stop 'Use the Web Engine release builder to retain installed web apps.'
    fi
    mkdir "$files/catalog"
    while IFS= read -r entry; do
        [[ $entry =~ ^tree/share/lumo-hub/[a-z0-9]{1,22}\.lumo$ ]] || continue
        tar -xOf "$work/saved.tar" "$entry" > "$files/catalog/${entry##*/}"
    done < "$work/list"
fi

pack() {
    bash start/tree.sh "${extra[@]}" "$files" "$work/tree" "$parts"
    tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 \
        --numeric-owner --file "$work/$1" --directory "$work" tree
}
pack rebuilt.tar
cmp -s "$work/saved.tar" "$work/rebuilt.tar" ||
    stop 'Saved release does not match the expected TV files and layout.'
before=$(<"$work/tree/etc/version")
rm -rf -- "$work/tree"

# The program of Lumo Desktop can go with every kind of update. Without an action an installed
# one stays as it is. start/release.py refuses it beside a Base with other messages. Its image
# and files are in no release, so they stay on the TV.
desktop=$files/additions/lumo-desktop
case ${DESKTOP_ACTION:-keep} in
    keep) [[ $mode != --desktop ]] || stop 'Missing Desktop action.' ;;
    add) [[ ! -e $desktop ]] || stop 'Use update for an installed Desktop.' ;;
    update|remove) [[ -s $desktop ]] || stop 'No Desktop is installed.' ;;
    *) stop 'Unknown Desktop action.' ;;
esac
case ${DESKTOP_ACTION:-keep} in
    add|update)
        [[ -f $binaries/lumo-desktop && -s $binaries/lumo-desktop && ! -L $binaries/lumo-desktop ]] ||
            stop 'Expected a fresh Desktop program.'
        mkdir -p "$files/additions"
        install -m 755 -t "$files/additions" -- "$binaries/lumo-desktop" ;;
    remove)
        rm -- "$desktop"
        if [[ -z $(find "$files/additions" -mindepth 1 -print -quit) ]]; then
            rmdir -- "$files/additions"
        fi ;;
esac

# The launcher of the streaming apps can go with every kind of update, too. tools/streaming.sh builds
# it. An installed one stays as it is. Its folder on the TV is in no release.
if [[ -n ${STREAMING_PROGRAM:-} ]]; then
    [[ -f $STREAMING_PROGRAM && -s $STREAMING_PROGRAM && ! -L $STREAMING_PROGRAM ]] ||
        stop 'Expected a fresh program for the streaming apps.'
    mkdir -p "$files/additions"
    install -m 755 -- "$STREAMING_PROGRAM" "$files/additions/lumo-streaming"
fi

# The optional program and its notice always travel together. A combined
# update preserves every other addition, including the installed Player.
if [[ $mode == --bluetooth || $mode == --base-hub-network || $mode == --base-phone-network || $mode == --base-phone-updater ]]; then
    bt=$files/additions/lumo-bluetooth
    notice=$files/additions/Embassy-LICENSE
    case ${BLUETOOTH_ACTION:-keep} in
        keep) [[ $mode != --bluetooth ]] || stop 'Missing Bluetooth action.' ;;
        add) [[ ! -e $bt && ! -e $notice ]] || stop 'Bluetooth is already installed.' ;;
        update|remove) [[ -s $bt && -s $notice ]] || stop 'Bluetooth is not installed.' ;;
        *) stop 'Unknown Bluetooth action.' ;;
    esac
    case ${BLUETOOTH_ACTION:-keep} in
        add|update)
            mkdir -p "$files/additions"
            install -m 755 "$binaries/lumo-bluetooth" "$bt"
            install -m 644 bluetooth/LICENSE-Embassy "$notice" ;;
        remove)
            rm -- "$bt" "$notice"
            if [[ -z $(find "$files/additions" -mindepth 1 -print -quit) ]]; then
                rmdir "$files/additions"
            fi ;;
    esac
    if [[ $mode == --base-hub-network ]]; then
        [[ -s $files/lumo-hub ]] || stop 'Install Hub before updating its program.'
        install -m 755 -t "$files" -- "$binaries"/lumo-{base,hub,net}
    elif [[ $mode == --base-phone-network || $mode == --base-phone-updater ]]; then
        [[ $mode == --base-phone-network || -s $files/lumo-update ]] || stop 'Install the USB updater before updating it.'
        if [[ -e $bt && ${BLUETOOTH_ACTION:-keep} == keep ]]; then
            stop 'Include the installed Bluetooth worker with its matching phone transport.'
        fi
        if [[ $mode == --base-phone-network ]]; then
            install -m 755 -t "$files" -- "$binaries"/lumo-{base,phone,net}
        else
            install -m 755 -t "$files" -- "$binaries"/lumo-{base,phone,start,update}
        fi
    fi
elif [[ $mode == --desktop ]]; then
    : # Nothing else changes.
elif [[ $mode == --base ]]; then
    # The existing extras, including their launchers and catalog, stay intact.
    install -m 755 -t "$files" -- "$binaries/lumo-base"
elif [[ $mode == --player-* ]]; then
    [[ -s $files/lumo-hub ]] || stop 'Install a compatible Base and Hub before Player.'
    if [[ $mode == --player-add* ]]; then
        [[ ! -e $files/additions/lumo-player ]] || stop 'Use update for an installed Player.'
    else
        [[ -s $files/additions/lumo-player ]] || stop 'No Player is installed.'
    fi
    if [[ $mode == --player-remove ]]; then
        rm -- "$files/additions/lumo-player" "$files/additions/Player-CA-COPYRIGHT"
        if [[ -z $(find "$files/additions" -mindepth 1 -print -quit) ]]; then
            rmdir -- "$files/additions"
        fi
    else
        if [[ $mode == *-with-base* ]]; then
            # A page or phone control change keeps the installed starter and updater.
            # Both release readers still check account cleanup and the
            # two ends of the visit protocol.
            programs=(lumo-base)
            if [[ $mode == *-with-base-hub ]]; then
                programs+=(lumo-phone lumo-hub)
            elif [[ $mode == *-with-base-phone ]]; then
                programs+=(lumo-phone)
            elif [[ $mode == *-with-base ]]; then
                programs+=(lumo-start)
                if [[ -f $files/lumo-update ]]; then programs+=(lumo-update); fi
            fi
            for name in "${programs[@]}"; do
                [[ -f $binaries/$name && -s $binaries/$name && ! -L $binaries/$name ]] ||
                    stop "Missing fresh $name for the matched Player release."
                install -m 755 -t "$files" -- "$binaries/$name"
            done
        fi
        mkdir -p "$files/additions"
        install -m 755 -t "$files/additions" -- "$binaries/lumo-player"
        install -m 644 "$binaries/ca-certificates-COPYRIGHT" "$files/additions/Player-CA-COPYRIGHT"
    fi
elif [[ $mode == --hub-program || $mode == --base-hub ]]; then
    [[ -s $files/lumo-hub ]] || stop 'Install Hub before updating its program.'
    [[ -f $binaries/lumo-hub && -s $binaries/lumo-hub && ! -L $binaries/lumo-hub ]] ||
        stop 'Expected a fresh Hub program.'
    install -m 755 -t "$files" -- "$binaries/lumo-hub"
    if [[ $mode == --base-hub ]]; then
        [[ -s $binaries/lumo-base && -f $binaries/lumo-base && ! -L $binaries/lumo-base ]] ||
            stop 'Expected a fresh Base program.'
        install -m 755 -t "$files" -- "$binaries/lumo-base"
    fi
elif [[ $mode == --network || $mode == --base-network ]]; then
    install -m 755 -t "$files" -- "$binaries/lumo-net"
    if [[ $mode == --base-network ]]; then
        install -m 755 -t "$files" -- "$binaries/lumo-base"
    fi
elif [[ $mode == --phone ]]; then
    install -m 755 -t "$files" -- "$binaries/lumo-phone"
elif [[ $mode == --updater ]]; then
    # lumo-start has the page that runs the other one.
    install -m 755 -t "$files" -- "$binaries"/lumo-{start,update}
elif [[ $mode == --cast-library || $mode == --cast-launcher ]]; then
    # Each half must still speak the installed private interfaces.
    # The decoder notice must describe both the old and new builds.
    [[ -s $files/libcast_lumo.so && -s $files/FFmpeg-LICENSE ]] ||
        stop 'Install the matched base and Cast player first.'
    [[ -f $binaries/FFmpeg-LICENSE && ! -L $binaries/FFmpeg-LICENSE ]] &&
        cmp -s "$files/FFmpeg-LICENSE" "$binaries/FFmpeg-LICENSE" ||
        stop 'The decoder notice differs. Build the matching receiver.'
    if [[ $mode == --cast-library ]]; then
        [[ -f $binaries/libcast_lumo.so && -s $binaries/libcast_lumo.so && ! -L $binaries/libcast_lumo.so ]] ||
            stop 'Missing Cast library.'
        install -m 644 -t "$files" -- "$binaries/libcast_lumo.so"
    else
        [[ -f $binaries/lumo-cast && -s $binaries/lumo-cast && ! -L $binaries/lumo-cast ]] ||
            stop 'Missing Cast launcher.'
        install -m 755 -t "$files" -- "$binaries/lumo-cast"
    fi
elif [[ $mode == --cast || $mode == --cast-receiver ]]; then
    if [[ $mode == --cast ]]; then
        install -m 755 -t "$files" -- "$binaries/lumo-base"
    else
        # Receiver updates require the existing software player and an
        # unchanged base protocol. Keep every other program byte for byte.
        [[ -s $files/libcast_lumo.so && -s $files/FFmpeg-LICENSE ]] ||
            stop 'Install the matched base and Cast player first.'
    fi
    install -m 755 -t "$files" -- "$binaries/lumo-cast"
    install -m 644 -t "$files" -- "$binaries/libcast_lumo.so" "$binaries/FFmpeg-LICENSE"
elif [[ $mode == --web || $mode == --web-controller ]]; then
    # Keep Base and the entire installed Cast pipeline byte for byte.
    [[ ${extra[0]:-} == --hub-web ]] || stop 'This release needs Hub and Web Engine already installed.'
    install -m 755 -t "$files" -- "$binaries/lumo-web"
else
    rm -rf -- "$files/catalog"
    install -m 755 -t "$files" -- "$binaries"/lumo-{base,phone,start,hub}
    if [[ $mode == --hub-web ]]; then
        install -m 755 -t "$files" -- "$binaries/lumo-web"
    fi
    mkdir "$files/catalog"
    install -m 644 -t "$files/catalog" -- "$catalog"/*.lumo
    extra=("$mode")
fi
pack release.tar
after=$(<"$work/tree/etc/version")
[[ $before != "$after" ]] || stop 'The saved release already has this build.'
[[ $(cd "$work" && "${RELEASE_READER:?}") == "$after" ]] ||
    stop 'The TV archive reader could not verify the new release.'
check_release_files "$saved" "$source_archive"
if [[ $mode == --web-controller ]]; then
    python3 -BI web/baseline.py "$work/saved.tar" "$work/release.tar" --check-controller
fi
mkdir -p -- "$(dirname -- "$out")"
# Normal TV builds keep the same known-good fallback. Full Web Engine
# bundles still need both controllers for the separate runtime migration.
[[ ${LUMO_RELEASE_PAIR:-0} == [01] ]] || stop 'Choose 0 or 1 for LUMO_RELEASE_PAIR.'
if [[ $mode != --web && $mode != --hub-web && ${LUMO_RELEASE_PAIR:-0} == 0 ]]; then
    cmp "$source_archive" "$work/saved.tar"
    python3 -BI start/release.py "$work/release.tar" --installed "$source_archive" --stage-update "$out" >/dev/null
    echo "Lumo TV $before to $after (${mode#--}). Private update in $out. Use --from with the installed release.tar."
    exit 0
fi
# Legacy delivery format for engine migration and compatibility fixtures.
sum=$(sha256sum < "$work/release.tar")
printf '%s %s %s\n' "$before" "$after" "${sum%% *}" > "$work/release.txt"
publish=$(mktemp -d "$(dirname -- "$out")/.lumo-release.XXXXXXXX")
mkdir -m 700 "$publish/rollback"
install -m 600 "$work/release.tar" "$publish/release.tar"
install -m 600 "$work/saved.tar" "$publish/rollback/release.tar"
cmp "$work/release.tar" "$publish/release.tar"
cmp "$source_archive" "$publish/rollback/release.tar"
install -m 600 "$work/release.txt" "$publish/release.txt"
sum=$(sha256sum < "$publish/rollback/release.tar")
printf '%s %s %s\n' "$after" "$before" "${sum%% *}" > "$publish/rollback/release.txt"
for pair in "$publish" "$publish/rollback"; do
    python3 -BI start/release.py "$pair/release.tar" --receipt "$pair/release.txt" >/dev/null
done
python3 -BI start/release.py "$publish/release.tar" --before "$publish/rollback/release.tar" > "$publish/components.json"
python3 -BI start/release.py "$publish/rollback/release.tar" --before "$publish/release.tar" > "$publish/rollback/components.json"
python3 -BI start/release.py "$publish/release.tar" --save-engine "$publish/engine.json" >/dev/null
python3 -BI start/release.py "$publish/rollback/release.tar" --save-engine "$publish/rollback/engine.json" >/dev/null
if [[ $mode == --web || $mode == --hub-web ]]; then
    [[ -n ${WEB_NEW_FOLDER:-} ]] ||
        stop 'Use build-web-support with verified engine folders.'
    web_scope=()
    if [[ $mode == --web ]]; then web_scope=(--runtime); fi
    python3 -BI web/baseline.py "$work/saved.tar" "${web_scope[@]}" --bundle \
        "$publish" "${WEB_OLD_FOLDER:-$work/no-previous}" "$WEB_NEW_FOLDER"
fi
python3 -BI start/release.py "$publish/release.tar" --prepared "$publish/release.txt" >/dev/null
check_release_files "$saved" "$source_archive"
mv -Tn -- "$publish" "$out"
[[ ! -e $publish ]] || stop 'The release destination appeared during the build.'
publish=
echo "Lumo TV $before to $after (${mode#--}). Private release in $out."
