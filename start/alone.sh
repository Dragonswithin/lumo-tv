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

  prepare        read the radio firmware and the SSH keys from the TV, and make the owner's
                 release, first program and restore package here. Changes nothing on the TV
  drive FOLDER   copy the restore package onto a USB drive that is mounted here
  release        write the release onto the TV's system partition, beside its own system
  first          let the TV start this release without its own system, and restart it
  back           undo `first`, and restart. Only as long as nothing is cleaned
  clean          name everything on the TV that is not part of Lumo
  clean now      delete it. Afterwards only restore mode can repair the TV
  update         bring a new release to a TV that has nothing but Lumo. If it does not work, the
                 TV has the old one again after its next start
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

prepare() {
    programs
    mkdir -p "$owner/parts/wifi"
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
    work=$(mktemp -d)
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
    { printf "$magic"; cat "$work/release.tar"; } > "$work/signed"
    openssl pkeyutl -sign -rawin -in "$work/signed" -inkey "$owner/owner.pem" -out "$work/signature"
    { printf "$magic"; cat "$work/signature" "$work/release.tar"; } > "$work/$package"
    mv "$work"/{release.tar,lumo-first,$package} "$owner/"
    echo "Release $(name) is ready in $owner."
}

name() { tar -xOf "$owner/release.tar" tree/etc/version; }

bring() {
    programs
    on_tv "cat > $brought && chmod 700 $brought && $brought check > /dev/null" "$PROGRAMS/lumo-start"
}

# Restart the TV with the lumo-start $1, and wait until $2 is a line of its status.
restart() {
    local ask='read start < /proc/sys/kernel/random/boot_id; echo $start' before now= round
    before=$(on_tv "$ask")
    echo 'The TV starts again now.'
    on_tv "$1 restart" || true
    for ((round = 0; round < rounds; round++)); do
        sleep 3
        # After `first back` the program is in another place.
        now=$(on_tv "$ask; $own status || /system/lumo/lumo-start status" 2> /dev/null) || continue
        [[ $now != "$before"* ]] || continue
        grep -qxF "$2" <<< "$now" && return 0
        printf '%s\n' "The TV runs something else than expected ($2):" "$now" >&2
        return 1
    done
    stop 'No login works any more.' \
        'Hold a Volume button on the back while the TV starts, until its light blinks, with the drive in.'
}

case $command in
    prepare) prepare ;;
    drive)
        [[ -d $argument && -f $owner/$package ]] || usage
        cp "$owner/$package" "$argument/"
        sync -f "$argument/$package"
        cmp "$owner/$package" "$argument/$package"
        echo "The drive has release $(name)." ;;
    release)
        bring
        on_tv "$brought release" "$owner/release.tar" ;;
    first)
        # A TV that has nothing but Lumo gets a newer first program from its own lumo-start.
        run=$own
        if ! on_tv "$own status" 2> /dev/null | grep -qx 'only system yes'; then
            bring
            run=$brought
            # A computer that knows the owner's own server does not see another one in its place.
            on_tv "keys=/system/etc/dropbear_keys; test ! -f \$keys/ssh_host_ed25519_key ||
                { $run allow < \$keys/authorized_keys && $run hostkey < \$keys/ssh_host_ed25519_key; }"
            # Nothing else starts the TV, so this one shows first that the TV can run it.
            on_tv 'cat > /tmp/lumo-first && chmod 700 /tmp/lumo-first && /tmp/lumo-first check' "$owner/lumo-first"
        fi
        on_tv "$run first" "$owner/lumo-first"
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
        prepare
        on_tv "$own release" "$owner/release.tar"
        # A new release whose main program is dead has a login, too, until the TV restarts by itself.
        # Then the old one runs again, which `settle` keeps in the same way.
        restart "$own" "version $(name)" || true
        for _ in {1..40}; do
            on_tv "$own settle" 2> /dev/null && break
            sleep 3
        done
        now=$(on_tv "$own status")
        echo "$now"
        grep -qxF "version $(name)" <<< "$now" && grep -qx 'kept yes' <<< "$now" ||
            stop 'The new release does not work. The TV has the old one again.'
        echo "Bring the drive up to date, too: $0 $tv drive FOLDER" ;;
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
