#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Makes Lumo the only system of a TV that already keeps it (install.sh), brings new releases to it, and
# writes the drive for restore mode. docs/alone.md explains the steps and what each one can undo.
#
# The work on the TV happens in lumo-start. This script makes what belongs to one TV and one owner, and
# keeps it in OWNER on this computer: the key pair for restore mode, the firmware for the radio chip, the
# public SSH keys and the present release. Never publish that folder. PROGRAMS is a folder from
# `make build-base`, which also has lumo-first.
#
# A TV with nothing but Lumo has neither `cat` nor `test`. So the lines for it only use what the shell
# of its locked part can do by itself.
set -euo pipefail
umask 077

usage() {
    cat <<'TEXT'
usage: PROGRAMS=FOLDER ./alone.sh root@TV COMMAND
       ./alone.sh root@TV update FOLDER [--remove-player]

  prepare        read the radio firmware and the SSH keys from the TV, and make the owner's
                 release, first program and restore package here. Changes nothing on the TV
  drive FOLDER   copy the restore package onto a USB drive that is mounted here. The TV takes it
                 in restore mode, and in its menu under System, Software Update
  drive FOLDER RELEASE   the same with an already prepared private release, which this signs
                         use --from ARCHIVE to identify the source of a forward update
  release        write the release onto the TV's system partition, beside its own system
  first          let the TV start this release without its own system, and restart it
  back           undo `first`, and restart. Only as long as nothing is cleaned
  clean          name everything on the TV that is not part of Lumo
  clean now      delete it. Afterwards only restore mode can repair the TV
  update         bring a new release to a TV that has nothing but Lumo. If it does not work, the
                 TV has the old one again after its next start
  update FOLDER  send an already prepared private release to its matching Lumo TV. The
                 programs and the saved files on this computer stay as they are
                 --from ARCHIVE checks the forward update against the installed release.tar
                 --remove-player confirms removal of Player and all its saved sign-ins
  cast FILE      bring Google's Cast receiver, a squashfs image that is not part of Lumo. The TV
                 has it as an input after its next start
  cast remove    take it away again, also after the next start
  status

SSH can have more options, such as SSH="ssh -i KEY". OWNER is ~/.local/share/lumo-tv/owner if it is
not set.
TEXT
    exit 2
}

[[ $# -ge 2 ]] || usage
tv=$1 command=$2 argument=${3:-}
here=$(cd "$(dirname "$0")" && pwd)
owner=${OWNER:-${XDG_DATA_HOME:-$HOME/.local/share}/lumo-tv/owner}
archive=$owner/release.tar
installed=$owner/lumo-first
staged=$owner/lumo-first.next
pending=$owner/lumo-first.pending
initial=$owner/parts/awaiting-first
brought=/tmp/lumo-start
own=/system/bin/lumo-start
# How long the TV may take to start, in rounds of three seconds.
rounds=40
# The same as in first/src/package.rs and start/src/clean.rs.
magic='Lumo restore 1\n\0' mark='Lumo owner key\n\0'
package=lumo-restore.bin

stop() { printf '%s\n' "$@" >&2; exit 1; }

on_tv() {
    # shellcheck disable=SC2086 # SSH can have options.
    ${SSH:-ssh} -o ConnectTimeout=5 -o ServerAliveInterval=5 -o ServerAliveCountMax=3 "$tv" \
        "PATH=/bin:/system/bin:/usr/bin:/sbin; $1" < "${2:-/dev/null}"
}

programs() {
    [[ -x ${PROGRAMS:-}/lumo-first ]] || stop 'PROGRAMS must be a folder from `make build-base`.'
}

# Keep a drive check and a first installation from racing a new build.
# Lock the owner directory, not a file that is replaced during the operation.
lock_owner() {
    exec {owner_lock}<"$owner"
    flock -n "$owner_lock" || stop 'Another operation is using the owner folder.'
}

prepare() {
    programs
    mkdir -p "$owner/parts/wifi"
    lock_owner
    # Only an initial prepare may validate a drive against a planned
    # installation. Losing an installed reader never makes a new owner.
    if [[ $command == prepare && ! -e $owner/owner.pem && ! -L $owner/owner.pem &&
          ! -e $owner/parts/complete && ! -e $archive && ! -e $installed && ! -L $installed &&
          ! -e $pending && ! -L $pending ]]; then
        touch "$initial"
    fi
    [[ -f $owner/owner.pem ]] || openssl genpkey -algorithm ed25519 -out "$owner/owner.pem"
    local wifi file
    # A TV that has nothing but Lumo cannot send them any more, and they never change.
    if [[ ! -f $owner/parts/complete ]]; then
        wifi=/system/bin/wifi
        for file in bcm43569a2-firmware.bin bcm43569a2.nvm; do
            on_tv "cat $wifi/$file" > "$owner/parts/wifi/$file"
            [[ -s $owner/parts/wifi/$file ]] || stop "The TV has no $file."
        done
        # The keys of the owner's own server, too. It goes, so its keys have to work here.
        on_tv 'cat /system/lumo/access/authorized_keys
            cat /system/etc/dropbear_keys/authorized_keys 2> /dev/null || true' |
            awk '!seen[$2]++' > "$owner/parts/authorized_keys"
        [[ -s $owner/parts/authorized_keys ]] || stop "Lumo's own login has no key on this TV."
        touch "$owner/parts/complete"
    fi
    work=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-prepare.XXXXXXXX")
    trap 'rm -rf "$work"' EXIT
    bash "$here/tree.sh" "$PROGRAMS" "$work/tree" "$owner/parts"
    # Restore mode and lumo-start take only names without a prefix, see src/archive.rs.
    tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
        --file "$work/release.tar" --directory "$work" tree
    {
        cat "$PROGRAMS/lumo-first"
        printf "$mark"
        openssl pkey -in "$owner/owner.pem" -pubout -outform DER | tail -c 32
    } > "$work/lumo-first"
    seal "$work/release.tar"
    mv "$work"/{release.tar,$package} "$owner/"
    mv -T -- "$work/lumo-first" "$staged"
    echo "Release $(name) is ready in $owner."
}

# Sign a release for its owner, as $package in the working folder.
seal() {
    python3 -BI "$here/release.py" "$1" >/dev/null
    { printf "$magic"; cat "$1"; } > "$work/signed"
    openssl pkeyutl -sign -rawin -in "$work/signed" -inkey "$owner/owner.pem" -out "$work/signature"
    { printf "$magic"; cat "$work/signature" "$1"; } > "$work/$package"
}

name() { tar -xOf "$archive" tree/etc/version; }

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

matches_release() {
    local status=$1 version=$2
    [[ $(grep '^only system ' <<< "$status") == 'only system yes' &&
       $(grep '^version ' <<< "$status") == "version $version" &&
       $(grep '^another version waits ' <<< "$status") == 'another version waits no' ]]
}

# A failed trial can return to the previous release. A different trial
# may also be present. Neither belongs to this updater to settle.
check_trial() {
    local status=$1
    if [[ -n $previous ]] && matches_release "$status" "$previous" && grep -qxF 'kept yes' <<< "$status"; then
        stop "The TV returned to the previous release $previous."
    fi
    matches_release "$status" "$target" ||
        stop "Expected Lumo release $target with no other update waiting."
}

# Keep the exact bytes reviewed on this PC. Do not regenerate a release
# from a newer checkout or overwrite the owner's local restore files.
take_prepared() {
    local to expected checked source=()
    if [[ $# == 2 ]]; then source=(--installed "$2"); fi
    [[ -d $1 && -f $1/release.txt && -f $1/release.tar ]] || usage
    receipt=$(realpath -e -- "$1/release.txt")
    saved=$(realpath -e -- "$1/release.tar")
    check_release_files "$1/release.txt" "$1/release.tar" "$receipt" "$saved"
    work=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-update.XXXXXXXX")
    trap 'rm -rf -- "$work"' EXIT
    archive=$work/release.tar
    [[ $(stat -c %s -- "$saved") -le 67108864 ]] || stop 'Oversized release.'
    # Limit the private copy too, in case the source grows after stat.
    head -c 67108865 -- "$saved" > "$archive"
    checked=$(python3 -BI "$here/release.py" "$archive" --plan-update "$receipt" "${source[@]}")
    read -r previous to expected change <<< "$checked"
    [[ $change == keep || $change == remove-player ]] || stop 'No update plan.'
    [[ -n $previous && -n $to && -n $expected ]] || stop 'Missing receipt.'
}

prepared() {
    local status receipt saved
    take_prepared "$@"
    if [[ $change == remove-player ]]; then
        echo 'This update removes Player. Keeping it clears all saved Player sign-ins on supported versions.' >&2
        [[ $consent == --remove-player ]] || stop 'Sign out of each server to end its session. Confirm with update FOLDER --remove-player.'
    elif [[ -n $consent ]]; then
        stop 'This update does not remove Player.'
    fi
    status=$(on_tv "$own status")
    matches_release "$status" "$previous" && grep -qxF 'kept yes' <<< "$status" ||
        stop "Expected a settled Lumo release $previous with no other update waiting."
    check_release_files "$1/release.txt" "$1/release.tar" "$receipt" "$saved"
}

bring() {
    programs
    on_tv "cat > $brought && chmod 700 $brought && $brought check > /dev/null" "$PROGRAMS/lumo-start"
}

# Older releases know how to say whether the screen is dark. They
# cannot do a dark restart, including the first update that adds one.
can_update() {
    local mode focus
    if grep -qxF 'checked update yes' <<<"$1"; then
        mode=$(on_tv "$own can-update") || stop 'The TV declined the update. Nothing was sent.'
        [[ $mode == awake || $mode == standby ]] || stop 'Unknown restart state. Nothing was sent.'
        printf '%s\n' "$mode"
    else
        focus=$(on_tv "/system/bin/lumo-base focus") || stop 'Cannot verify the screen. Nothing was sent.'
        python3 -BI -c '
import json, sys
page = json.loads(sys.stdin.read())["focus"]["page"]
if not isinstance(page, str) or not page or page == "dark":
    sys.exit("Switch on the TV for the first update. Nothing was sent.")
' <<<"$focus" || return 1
        echo legacy
    fi
}

# Restart the TV with the lumo-start $1, and wait until $2 is a line of its status.
restart() {
    local ask='read start < /proc/sys/kernel/random/boot_id; echo $start' before now= round
    before=$(on_tv "$ask")
    echo 'The TV starts again now.'
    if [[ $command == update && $mode != legacy ]]; then
        on_tv "$own deploy $mode" "$archive" || {
            # An accepted restart can cut the connection. An explicit
            # refusal must end this attempt without waiting for a reboot.
            [[ $? == 255 ]] || stop 'The TV declined the update or restart.'
        }
    elif [[ $command == update ]]; then
        on_tv "$1 restart" || {
            if [[ $? != 255 ]]; then
                # A legacy TV may have gone to sleep after preflight.
                # Only discard this unstarted trial on the kept release.
                local now
                now=$(on_tv "$own status")
                if grep -qxF 'kept yes' <<<"$now" && grep -qxF 'another version waits yes' <<<"$now" &&
                   grep -qxF "version $prior" <<<"$now"; then
                    on_tv "read v < /system/original/lumo/next/etc/version && test \"\$v\" = '$target' && $own settle"
                fi
                stop 'The TV refused the restart. Check the update status.'
            fi
        }
    else
        on_tv "$1 restart" || true
    fi
    for ((round = 0; round < rounds; round++)); do
        sleep 3
        # After `first back` the program is in another place.
        now=$(on_tv "$ask; $own status || /system/lumo/lumo-start status" 2> /dev/null) || continue
        [[ $now != "$before"* ]] || continue
        if [[ $command == update ]]; then
            check_trial "$now"
            return 0
        fi
        grep -qxF "$2" <<< "$now" && return 0
        printf '%s\n' "The TV runs something else than expected ($2):" "$now" >&2
        return 1
    done
    stop 'No login works any more.' \
        'Hold a Volume button on the back while the TV starts, until its light blinks, with the drive in.'
}

# Check this after every login, only while the target is on trial.
settlement() {
    local now=$1
    settle=settle
    case $(grep '^player removal ' <<< "$now" || true) in
        'player removal yes')
            [[ $change == remove-player && $consent == --remove-player ]] ||
                stop 'No confirmation to remove Player. The previous version is still selected.'
            settle='settle remove-player' ;;
        'player removal no')
            [[ $change == keep ]] || stop 'The running update disagrees about Player.' ;;
        '')
            # An older software inverse can predate account cleanup.
            # Preserve its way back. Never claim a deletion on it.
            if [[ $change == remove-player && $warned == no ]]; then
                echo 'Older starter. Player data may remain. Clear any stored login before reinstalling Player.' >&2
                warned=yes
            fi ;;
        *) stop 'Could not check the Player removal state.' ;;
    esac
}

case $command in
    prepare) prepare ;;
    drive)
        [[ -d $argument && ( $# == 3 || $# == 4 || $# == 6 && $5 == --from && -f $6 ) ]] || usage
        lock_owner
        [[ ! -e $pending && ! -L $pending ]] ||
            stop 'Reader installation was not confirmed. Keep the previous drive.'
        reader=$installed
        if [[ ! -e $installed && ! -L $installed && -f $initial && ! -L $initial ]]; then
            reader=$staged
            echo 'Checking the planned reader before the first installation.' >&2
        fi
        from=$owner/$package
        if [[ $# -ge 4 ]]; then
            if [[ $# == 6 ]]; then take_prepared "$4" "$6"; else take_prepared "$4"; fi
            [[ -f $owner/owner.pem ]] || stop "The key that signs is missing in $owner."
            seal "$archive"
            from=$work/$package
        fi
        [[ -f $from ]] || usage
        python3 -BI "$here/restore.py" "$reader" "$archive" "$from" "$argument" ;;
    release)
        python3 -BI "$here/release.py" "$archive" >/dev/null
        bring
        on_tv "$brought release" "$owner/release.tar" ;;
    first)
        lock_owner
        # With a legacy owner folder there is only one reader. If the
        # reply was lost, retain the exact file sent until acknowledged.
        reader=$installed
        if [[ -e $staged || -L $staged ]]; then
            reader=$staged
        elif [[ -e $pending || -L $pending ]]; then
            reader=$pending
        fi
        [[ -s $reader && -f $reader && ! -L $reader ]] || stop 'Missing prepared reader.'
        # A TV that has nothing but Lumo gets a newer first program from its own lumo-start.
        run=$own
        if ! on_tv "$own status" 2> /dev/null | grep -qx 'only system yes'; then
            bring
            run=$brought
            # A computer that knows the owner's own server does not see another one in its place.
            on_tv "keys=/system/etc/dropbear_keys; test ! -f \$keys/ssh_host_ed25519_key ||
                { $run allow < \$keys/authorized_keys && $run hostkey < \$keys/ssh_host_ed25519_key; }"
            # Nothing else starts the TV, so this one shows first that the TV can run it.
            on_tv 'cat > /tmp/lumo-first && chmod 700 /tmp/lumo-first && /tmp/lumo-first check' "$reader"
        fi
        if [[ $reader == "$staged" ]]; then
            mv -T -- "$staged" "$pending"
            reader=$pending
        fi
        # Preserve the old record even when the connection fails after
        # the TV has received the whole program. Never guess in drive.
        if [[ $reader == "$pending" ]]; then
            sync "$pending" "$owner"
        fi
        on_tv "$run first" "$reader"
        if [[ $reader == "$pending" ]]; then
            if [[ -e $initial ]]; then
                rm -- "$initial"
                sync "$owner/parts"
            fi
            mv -T -- "$pending" "$installed"
            sync "$owner"
        fi
        restart "$run" "version $(name)" ;;
    back)
        run=$own
        # If the first program has not worked, the TV shows its own system.
        on_tv "$own status" > /dev/null 2>&1 || { bring; run=$brought; }
        on_tv "$run first back"
        restart "$run" 'runs lumo' ;;
    clean)
        case $argument in
            '') on_tv "$own clean" ;;
            now) on_tv "$own clean now && $own clean" ;;
            *) usage ;;
        esac ;;
    update)
        previous=
        change=keep
        consent=
        warned=no
        case $# in
            2) status=$(on_tv "$own status")
                if grep -qxF 'player installed yes' <<< "$status"; then
                    stop 'Use a prepared update for an installation with Player.'
                fi
                prepare ;;
            3) prepared "$argument" ;;
            5|6) [[ $4 == --from && -f $5 ]] || usage
                if [[ $# == 6 ]]; then
                    [[ $6 == --remove-player ]] || usage
                    consent=$6
                fi
                prepared "$argument" "$5" ;;
            4) [[ $4 == --remove-player ]] || usage
                consent=$4
                prepared "$argument" ;;
            *) usage ;;
        esac
        target=$(name)
        status=$(on_tv "$own status")
        grep -qxF 'only system yes' <<<"$status" && grep -qxF 'kept yes' <<<"$status" &&
            grep -qxF 'another version waits no' <<<"$status" || stop 'Expected a settled Lumo TV.'
        prior=$(awk '/^version /{print $2}' <<<"$status")
        [[ $prior =~ ^[[:alnum:]]+$ && ( -z $previous || $previous == "$prior" ) ]] ||
            stop 'The running release changed.'
        mode=$(can_update "$status")
        if [[ $mode == legacy ]]; then
            on_tv "$own release" "$archive"
        fi
        restart "$own" "version $target"
        # A login can survive a stalled base. Recheck after each wait
        # because the TV can fall back while the trial runs.
        for _ in {1..40}; do
            if now=$(on_tv "$own status" 2> /dev/null); then
                check_trial "$now"
                case $(grep '^kept ' <<< "$now") in
                    'kept yes') break ;;
                    'kept no')
                        settlement "$now"
                        if [[ $mode == standby ]]; then
                            case $(on_tv "$own trial-check" 2>/dev/null || true) in
                                standby|awake)
                                    echo "Release $target is on trial. Check it after switching on, then choose Keep in Software Update."
                                    exit 0 ;;
                            esac
                            sleep 3
                            continue
                        fi
                        on_tv "$own $settle" 2> /dev/null && break ;;
                    *) stop 'Cannot verify the trial state.' ;;
                esac
            fi
            sleep 3
        done
        now=$(on_tv "$own status")
        echo "$now"
        check_trial "$now"
        grep -qxF 'kept yes' <<< "$now" || stop "The TV has not kept release $target."
        if [[ $# == 2 ]]; then
            echo "Bring the drive up to date, too: $0 $tv drive FOLDER"
        else
            echo "Installed the prepared release $target."
        fi ;;
    cast)
        if [[ $argument == remove ]]; then
            on_tv "$own extra cast remove"
        else
            [[ -f $argument ]] || usage
            on_tv "$own extra cast" "$argument"
        fi ;;
    status) on_tv "$own status || /system/lumo/lumo-start status" ;;
    *) usage ;;
esac
