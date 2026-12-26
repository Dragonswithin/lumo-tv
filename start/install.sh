#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# Brings Lumo onto a TV from a computer that can log in there as root. The work happens on the
# TV, in lumo-start. This script carries the files, restarts the TV and waits for it.
#
# Lumo has a login of its own for the owner, on port 2222 and only with keys. `try` gives it the
# public keys of this computer, and `keep` wants to see it work. `update` leaves the keys and the
# switch of that login as they are on the TV, and only a TV without any key gets them.
#
# `try` and `update` only succeed if the version from here is the one that runs afterwards, and if
# its login works, unless that is switched off. A version that fails goes back by itself to the
# one before it, and that one is Lumo, too. So they compare the names, see tree.sh.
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
Lumo's own login takes the keys that ssh would use here. KEYS=FILE names a file with others,
one public key in each line.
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
access=/system/lumo/access
port=2222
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
    version=$(tar -xOf "$here/lumo-system.tar" tree/etc/version 2> /dev/null) || version=
    [ -n "$version" ] || stop 'lumo-system.tar does not say which version it is.' 'Build it again.'
    on_tv "cat > $brought && chmod 700 $brought" "$here/lumo-start"
}

# The public halves of the keys that ssh would try for the TV, as far as the login knows their
# kind. It refuses a list with any other, such as that of a security key.
public_keys() {
    if [ -n "${KEYS:-}" ]; then
        cat "$KEYS"
        return
    fi
    # shellcheck disable=SC2086 # SSH can have options.
    ${SSH:-ssh} -G "$tv" | while read -r word file; do
        [ "$word" = identityfile ] || continue
        case $file in '~'/*) file=$HOME/${file#'~/'} ;; esac
        [ ! -f "$file.pub" ] || grep -E '^(ssh-(ed25519|rsa)|ecdsa-sha2-nistp[0-9]+) ' "$file.pub"
    done
}

# Give Lumo's own login the keys of this computer.
allow() {
    keys=$(mktemp)
    public_keys > "$keys" || true
    if [ ! -s "$keys" ]; then
        rm "$keys"
        stop 'This computer has no public key for the TV.' 'Name a file with it: KEYS=FILE'
    fi
    on_tv "$installed allow" "$keys" || { rm "$keys"; stop "Lumo's own login did not take the keys."; }
    rm "$keys"
}

# Whether a new login works through Lumo's own server. The key of that server comes over the
# login that is known already, so nobody else can answer in its place.
own_login_works() {
    known=$(mktemp)
    own=$(on_tv "cat $access/host_key.pub") || own=
    host=${tv#*@}
    printf '[%s]:%s %s\n' "$host" "$port" "$own" > "$known"
    # Its options come first, because ssh takes the first of two.
    # shellcheck disable=SC2086 # SSH can have options.
    set -- ${SSH:-ssh}
    program=$1
    shift
    answer=$("$program" -p "$port" -o UserKnownHostsFile="$known" -o StrictHostKeyChecking=yes \
        -o HostKeyAlias="[$host]:$port" -o BatchMode=yes -o ControlPath=none -o ConnectTimeout=5 "$@" "$tv" \
        "$installed status" < /dev/null) || answer=
    rm "$known"
    case $answer in "runs "*) return 0 ;; *) return 1 ;; esac
}

# After a start: whether Lumo's own login works, or is switched off as `state` says. It can begin
# a moment after the login that this script came in with.
own_login_is_right() {
    case $state in *'own login off'*) return 0 ;; esac
    for _ in 1 2 3; do
        own_login_works && return 0
        sleep 3
    done
    return 1
}

# What lumo-start says about the TV: nothing if Lumo is not there.
look() { state=$(on_tv "test ! -x $installed || $installed status") || stop "No login on $tv."; }

# Restart the TV and wait for a login. $1 is the system that has to run then. If it is a certain
# version of Lumo, $2 is its name.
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
            # The power controller can miss the order while the original is still starting.
            "$before"*) [ $((round % 5)) -ne 0 ] || on_tv "$installed restart" || true ;;
            *"runs $1"*)
                [ -n "${2:-}" ] || return 0
                case $now in *"
version $2
"*) return ;; esac
                stop 'This version has not started. The one before it runs again.' \
                    "See: $0 $tv status" ;;
            *) stop 'The TV has started its other system.' "See: $0 $tv status" ;;
        esac
    done
    case $now in
        "$before"*) stop 'The TV does not start again by itself. Pull its plug for a moment.' ;;
    esac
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
        on_tv "$brought install"
        allow
        on_tv "$installed next lumo original"
        restart lumo "$version"
        look
        own_login_is_right || stop "Lumo runs, but its own login on port $port does not work." \
            'So it cannot be kept. The next time the TV starts its own system.'
        say 'Lumo runs. Look at the picture and the sound, and try the remote.' \
            "Lumo's own login: ssh -p $port $tv" \
            "To keep it: $0 $tv keep" \
            "If you do nothing, the TV's own system starts the next time." ;;
    keep)
        look
        case $state in "runs lumo"*) ;; *) stop 'Lumo does not run now.' "First: $0 $tv try" ;; esac
        # One way in would be too few for a TV that starts Lumo each time.
        own_login_works || stop "Lumo's own login on port $port does not work, so nothing has changed." \
            'Is it on? The TV has a switch for it: System, Root Access.' \
            "Bring the keys again: $0 $tv try"
        on_tv "$installed next lumo"
        say 'The TV starts Lumo from now on.' \
            "Two logins work: your own, and Lumo's with ssh -p $port $tv" \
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
        login=$(on_tv "$installed status")
        case $login in *'for the own login 0'*) allow ;; esac
        restart lumo "$version"
        look
        own_login_is_right || stop 'The new version runs.' \
            "But Lumo's own login on port $port does not work. Yours still does."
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
