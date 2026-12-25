#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# Brings Lumo onto a TV from a computer that can log in there as root. The work happens on the
# TV, in lumo-start. This script carries the files, restarts the TV and waits for it.
#
# Beside it have to be the two files of a version: lumo-start and lumo-system.tar.
# `make build-base` puts all three into one folder.
set -eu

usage() {
    cat << 'TEXT'
usage: ./install.sh root@TV COMMAND

  check      whether this TV can have Lumo. Changes nothing
  try        bring Lumo and start it once. After that the TV's own system starts again
  keep       start Lumo from now on. Only while it runs
  update     bring this version to a TV that keeps Lumo. The one before it stays on the TV
             and comes back by itself if this one fails
  original   go back to the TV's own system. Lumo stays on the TV
  lumo       go back to Lumo
  remove     take Lumo and its settings off the TV. The TV is then as it was before
  status     which system runs, and what comes next

Switch the TV on first. SSH can have more options, such as SSH="ssh -i KEY".
TEXT
    exit 2
}

[ $# -eq 2 ] || usage
tv=$1
here=$(cd "$(dirname "$0")" && pwd)
# The one of this version, in the memory of the TV, and the one that the TV asks at its start.
brought=/tmp/lumo-start
installed=/system/lumo/lumo-start
folder=/data/lumo-system
# How long the TV may take to start, in rounds of three seconds. It needs 10 to 60 seconds.
rounds=60

# Each word is a line of its own.
say() { printf '%s\n' "$@"; }
stop() {
    say "$@" >&2
    exit 1
}

# Run a line on the TV, with the file $2 as its input. Each one is a new login. A TV that has
# lost its power does not hang up, so the connection has to notice that.
on_tv() {
    # shellcheck disable=SC2086 # SSH can have options.
    ${SSH:-ssh} -o ConnectTimeout=5 -o ServerAliveInterval=5 -o ServerAliveCountMax=2 "$tv" \
        "PATH=/bin:/system/bin:/usr/bin:/sbin:\$PATH; $1" < "${2:-/dev/null}"
}

bring() {
    [ -f "$here/lumo-start" ] && [ -f "$here/lumo-system.tar" ] ||
        stop "lumo-start and lumo-system.tar are not in $here."
    on_tv "cat > $brought && chmod 700 $brought" "$here/lumo-start"
}

# What lumo-start says about the TV: nothing if Lumo is not there.
look() { state=$(on_tv "test ! -x $installed || $installed status") || stop "No login on $tv."; }

# Restart the TV and wait for a login. $1 is the system that has to run then.
restart() {
    start=/proc/sys/kernel/random/boot_id
    before=$(on_tv "cat $start")
    say 'The TV starts again now. If the screen stays dark, press Power.'
    # The connection can end before the answer.
    on_tv "$installed restart" || true
    round=0
    while [ $round -lt $rounds ]; do
        round=$((round + 1))
        sleep 3
        now=$(on_tv "cat $start; $installed status" 2> /dev/null) || continue
        case $now in
            "$before"*) ;;
            *"runs $1"*) return ;;
            *) stop 'The TV has started its other system.' "See: $0 $tv status" ;;
        esac
    done
    stop 'No login works any more. Switch the TV off and on again.' \
        'After "try" it then starts its own system.'
}

case $2 in
    check)
        bring
        on_tv "$brought check" ;;
    try)
        bring
        on_tv "$brought check && $brought update" "$here/lumo-system.tar"
        # Without its network nobody could reach a TV without a cable. Lumo takes over the one
        # that the TV has now.
        on_tv "wifi=/data/wifi/wpa_supplicant.conf
            test ! -f \$wifi || $folder/new/bin/lumo-net carry=\$wifi"
        on_tv "$brought install && $installed next lumo original"
        restart lumo
        say 'Lumo runs. Look at the picture and the sound, and try the remote.' \
            "To keep it: $0 $tv keep" \
            "If you do nothing, the TV's own system starts the next time." ;;
    keep)
        look
        case $state in "runs lumo"*) ;; *) stop 'Lumo does not run now.' "First: $0 $tv try" ;; esac
        on_tv "$installed next lumo"
        say 'The TV starts Lumo from now on.' \
            'The way back is in the menu: System, Original System.' \
            "It also works from here: $0 $tv original" ;;
    update)
        look
        case $state in
            "runs lumo"*"next lumo"*) ;;
            *) stop 'The TV does not keep Lumo now.' "First: $0 $tv try, or: $0 $tv lumo" ;;
        esac
        bring
        on_tv "$brought check && $brought update" "$here/lumo-system.tar"
        on_tv "$brought install"
        restart lumo
        say 'The new version runs.' ;;
    original | lumo)
        look
        [ -n "$state" ] || stop 'Lumo is not on this TV.' "First: $0 $tv try"
        on_tv "$installed next $2"
        case $state in "runs $2"*) ;; *) restart "$2" ;; esac
        case $2 in
            lumo) say 'The TV starts Lumo from now on.' ;;
            *) say 'The TV starts its own system from now on.' ;;
        esac ;;
    remove)
        printf 'This deletes Lumo and its settings from the TV. Go on? [y/N] '
        read -r answer
        case $answer in y | Y | yes) ;; *) stop 'Nothing has changed.' ;; esac
        look
        case $state in
            "runs lumo"*)
                on_tv "$installed next original"
                restart original ;;
        esac
        bring
        on_tv "$brought remove && rm -rf $folder /data/lumo /data/lumo-net /data/lumo-phone && sync"
        say 'Lumo is gone. The TV is as it was before.' ;;
    status)
        look
        say "${state:-Lumo is not on this TV.}" ;;
    *) usage ;;
esac
