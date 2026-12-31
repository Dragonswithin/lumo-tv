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
umask 077
signed=no

usage() {
    cat << 'TEXT'
usage: ./install.sh root@TV COMMAND

  check      whether this TV can have Lumo. Changes nothing
  try        bring Lumo and start it once. After that the TV's own system starts again
  try-signed FILE   verify on this computer and on the TV, then try once over SSH
  try-usb FILE PATH verify the same release already mounted on the TV at PATH
                    (ending in /lumo-install.bin). Remove the drive when prompted
  keep FILE  keep this signed trial after testing both logins
  keep       keep a running development version
  update     bring this version to a TV that keeps Lumo. The one before it stays on the TV
             and comes back by itself if this one fails
  original   go back to the TV's own system. Lumo stays on the TV
  lumo       go back to Lumo. A signed release runs once until approved
  remove-signed FILE [--with-data]
             remove a signed installation using the matching verified package
  remove     take Lumo and its settings off the TV, which then starts its own system as before.
             Chromecast, Hub, Player and app data including sign-ins stay on the TV
  remove --with-data
             take those off the TV as well, with all sign-ins. Nothing brings them back
  status     which system runs, and what comes next

Switch the TV on first. SSH can have more options, such as SSH="ssh -i KEY".
Lumo's own login takes the keys that ssh would use here. KEYS=FILE names a file with others,
one public key in each line. Signed trials require KEYS and independently
trusted LUMO_RELEASE_PUBLIC_KEY and LUMO_RELEASE_NUMBER. Both require an
existing SSH root login on the running TV and its known host key.
TEXT
    exit 2
}

case $#:${2:-} in
    3:try-signed | 4:try-usb | 3:keep | 3:remove-signed) ;;
    4:remove-signed) [ "$4" = --with-data ] || usage ;;
    *:try-signed | *:try-usb | *:remove-signed) usage ;;
    2:*) ;;
    3:remove) [ "$3" = --with-data ] || usage ;;
    *) usage ;;
esac
tv=$1
case $tv in -* | *[!a-zA-Z0-9@._:-]* | '') usage ;; esac
here=$(cd "$(dirname "$0")" && pwd)
# The one of this version, in the memory of the TV, and the one that the TV asks at its start.
brought=
installed=/system/lumo/lumo-start
folder=/data/lumo-system
access=/system/lumo/access
port=2222
# What `remove` leaves alone unless it is told otherwise. Each folder by its name, because others
# of the owner can begin with the same letters.
data='/data/lumo-cast /data/lumo-extras /data/lumo-hub /data/lumo-player'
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
on_tv() (
    line=$1
    incoming=${2:-/dev/null}
    # shellcheck disable=SC2086 # SSH may include owner options.
    set -- ${SSH:-ssh}
    program=$1
    shift
    "$program" -o ControlPath=none -o ControlMaster=no -o StrictHostKeyChecking=yes \
        -o ConnectTimeout=5 -o ServerAliveInterval=5 -o ServerAliveCountMax=2 "$@" "$tv" \
        "PATH=/bin:/system/bin:/usr/bin:/sbin:\$PATH; $line" < "$incoming"
)

# Only a verified copy goes across this login. Use an unpredictable
# private folder. Clean up both copies even after a failed check.
scratch() {
    if [ -z "$private" ]; then
        private=$(mktemp -d)
    fi
}

drop_program() {
    [ -n "$remote" ] || return 0
    on_tv "rm -f '$brought' && rmdir '$remote'" || return 1
    remote=
}

cleanup() {
    code=$?
    trap - EXIT
    drop_program || say 'The temporary copy could not be removed. It is in TV memory.' >&2
    if [ -n "$private" ]; then rm -rf -- "$private"; fi
    exit "$code"
}

private=
remote=
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

bring_program() {
    location=$(on_tv 'umask 077 && mktemp -d /tmp/lumo-trial.XXXXXXXXXX')
    case $location in
        /tmp/lumo-trial.??????????) ;;
        *) stop 'Could not reserve a temporary TV folder.' ;;
    esac
    case ${location##*.} in *[!a-zA-Z0-9]*) stop 'Unexpected TV folder.' ;; esac
    remote=$location
    brought=$remote/lumo-start
    on_tv "umask 077 && cat > '$brought' && chmod 700 '$brought'" "$1"
    scratch
    on_tv "cat '$brought'" > "$private/readback"
    cmp -s "$1" "$private/readback" || stop 'Starter transfer failed verification.'
}

declare_signed() {
    scratch
    [ -n "${LUMO_RELEASE_PUBLIC_KEY:-}" ] && [ -n "${LUMO_RELEASE_NUMBER:-}" ] ||
        stop 'Supply the trusted release public key and number separately.'
    version=$(python3 -BI "$here/distribute.py" verify "$1" --version-only \
        --key "$LUMO_RELEASE_PUBLIC_KEY" --number "$LUMO_RELEASE_NUMBER" \
        --starter "$private/verified") || stop 'The public package was refused.'
    [ "${#version}" = 12 ] || stop 'No valid release name.'
    case $version in *[!0-9a-f]*) stop 'Unexpected release name.' ;; esac
    signed=yes
}

bring() {
    [ -f "$here/lumo-start" ] && [ -f "$here/lumo-system.tar" ] ||
        stop "lumo-start and lumo-system.tar are not in $here."
    version=$(tar -xOf "$here/lumo-system.tar" tree/etc/version 2> /dev/null) || version=
    [ -n "$version" ] || stop 'lumo-system.tar does not say which version it is.' 'Build it again.'
    bring_program "$here/lumo-start"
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

# Prepare the fallback keys before adding the startup line. Until
# both preparation and installation have succeeded, leave the choice
# at its default of the original system.
prepare_keys() {
    scratch
    keys=$private/keys
    public_keys > "$keys" || stop 'Failed to read the SSH public keys.'
    [ -s "$keys" ] || stop 'No SSH public key found. Name the public key file with KEYS.'
    [ "$(wc -c < "$keys")" -le 65536 ] || stop 'The public key file is too large.'
    # Refuse a private key, arbitrary text and a partial list here,
    # before sending bytes. The starter parses the keys independently.
    LC_ALL=C awk '
        /^[[:space:]]*(#|$)/ {next}
        $1 ~ /^(ssh-(ed25519|rsa)|ecdsa-sha2-nistp(256|384|521))$/ && $2 ~ /^[A-Za-z0-9+\/=]+$/ {count++;next}
        {bad=1}
        END {exit(bad || !count)}
    ' "$keys" || stop 'Only supported public SSH keys can be sent.'
}

allow() {
    if [ -z "${keys:-}" ]; then prepare_keys; fi
    on_tv "$installed allow" "$keys" || stop "Lumo's own login did not take the keys."
}

start_trial() {
    # The network choice stays local. Without it the owner of a wireless
    # TV could lose both logins during the trial.
    on_tv "wifi=/data/wifi/wpa_supplicant.conf
        test ! -f \$wifi || $folder/new/bin/lumo-net carry=\$wifi"
    on_tv "$brought install"
    allow
    drop_program || stop 'The temporary starter could not be removed.'
    if [ "$signed" = yes ]; then
        look
        case $state in
            "runs original
next original
later original
"*"own login on
keys for the own login "[1-9]*"new version yes"*) ;;
            *) stop 'The fallback login or original startup is unavailable. No trial requested.' ;;
        esac
        say 'The TV will restart in 10 seconds for one trial.'
        sleep 10
    fi
    on_tv "$installed next lumo original"
    restart lumo "$version"
    look
    if [ "$signed" = yes ]; then
        case $state in
            "runs lumo
next original
later original
"*"version $version
own login on"*) ;;
            *) stop 'The signed trial or the automatic return is missing. Do not keep this version.' ;;
        esac
    fi
    own_login_is_right || stop "Lumo runs, but its own login on port $port does not work." \
        'It cannot be kept. The next time the TV starts its own system.'
    argument=
    if [ "$signed" = yes ]; then argument=' FILE'; fi
    say 'Lumo runs. Look at the picture and the sound, and try the remote.' \
        "Lumo's own login: ssh -p $port $tv" \
        "To keep it: $0 $tv keep$argument" \
        "If you do nothing, the TV's own system starts the next time."
}

# Whether a new login works through Lumo's own server. The key of that server comes over the
# login that is known already, so nobody else can answer in its place.
own_login_works() {
    scratch
    known=$private/known
    own=$(on_tv "cat $access/host_key.pub") || own=
    host=${tv#*@}
    case $own in '' | *'
'*) return 1 ;; esac
    printf '[%s]:%s %s\n' "$host" "$port" "$own" > "$known"
    # Its options come first, because ssh takes the first of two.
    # shellcheck disable=SC2086 # SSH can have options.
    set -- ${SSH:-ssh}
    program=$1
    shift
    answer=$("$program" -p "$port" -o UserKnownHostsFile="$known" -o StrictHostKeyChecking=yes \
        -o GlobalKnownHostsFile=/dev/null -o ControlMaster=no -o HostKeyAlias="[$host]:$port" -o BatchMode=yes -o ControlPath=none -o ConnectTimeout=5 "$@" "$tv" \
        "$installed status" < /dev/null) || answer=
    rm "$known"
    case $answer in "runs lumo
"*) ;; *) return 1 ;; esac
    # On a signed installation both logins must observe the very
    # same trial, including its boot and its recorded way back.
    case $state in
        *"signed release yes"*) [ "$answer" = "$state" ] || return 1 ;;
    esac
    wanted=$(printf '%s\n' "$state" | sed -n 's/^version //p')
    [ -n "$wanted" ] && [ "$wanted" != unknown ] &&
        printf '%s\n' "$answer" | grep -Fqx "version $wanted"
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
    [ -n "$before" ] || stop 'Failed to read the current boot identifier.'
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
    try-signed | try-usb)
        # The reference file and trust inputs belong to this computer.
        # Never run a program supplied by an unauthenticated drive.
        declare_signed "$3"
        [ -n "${KEYS:-}" ] && [ -f "$KEYS" ] ||
            stop 'Name the owner public key file with KEYS.'
        prepare_keys
        media=-
        feed=$3
        if [ "$2" = try-usb ]; then
            media=$4
            case $media in
                *[!A-Za-z0-9_./-]* | *//* | */../* | */./*) usage ;;
                /*/lumo-install.bin) ;;
                *) usage ;;
            esac
            feed=/dev/null
        fi
        bring_program "$private/verified"
        result=$(on_tv "$brought stage-signed '$media'" "$feed") ||
            stop 'The signed release could not be staged. No trial requested.'
        [ "$result" = "version $version" ] ||
            stop 'The verified file on this computer and the staged version differ.'
        if [ "$2" = try-usb ]; then
            say 'Staging finished. Safely remove the USB drive now.'
            printf 'Type removed after unplugging the drive to continue the trial. '
            read -r answer && [ "$answer" = removed ] ||
                stop 'No restart requested. The original stays selected.'
        fi
        start_trial ;;
    try)
        prepare_keys
        bring
        on_tv "$brought check && $brought update" "$here/lumo-system.tar"
        start_trial ;;
    keep)
        if [ "$#" = 3 ]; then declare_signed "$3"; fi
        look
        case $state in "runs lumo"*) ;; *) stop 'Lumo does not run now.' ;; esac
        case $state in
            *"signed release yes"*)
                [ "$signed" = yes ] || stop 'Supply the signed file for this trial with keep FILE.'
                case $state in
                    "runs lumo
next original
later original
"*"version $version
own login on
"*"new version no
"*"signed release yes
trial "*) ;;
                    *) stop 'This is not the requested trial with an automatic return.' ;;
                esac
                trial=$(printf '%s\n' "$state" | sed -n 's/^trial //p')
                [ "${#trial}" = 64 ] || stop 'The trial has no valid identifier.'
                case $trial in *[!0-9a-f]*) stop 'The trial identifier is invalid.' ;; esac ;;
            *) [ "$signed" = no ] || stop 'This starter cannot approve a signed trial.' ;;
        esac
        # One way in would be too few for a TV that starts Lumo each time.
        own_login_works || stop "Lumo's own login on port $port does not work, so nothing has changed." \
            'Is it on? The TV has a switch for it: System, About This TV, Root Access.' \
            "Bring the keys again: $0 $tv try"
        if [ "$signed" = yes ]; then
            on_tv "$installed approve-signed $trial" || stop 'Could not approve this trial. Check Base and the current startup choice.'
            look
            case $state in
                "runs lumo
next lumo
later lumo
"*"version $version
"*"signed release yes") ;;
                *) stop 'Could not confirm the new startup choice. Check status.' ;;
            esac
        else
            on_tv "$installed next lumo"
        fi
        say 'The TV starts Lumo from now on.' \
            "Two logins work: your own, and Lumo's with ssh -p $port $tv" \
            'The way back is in the menu: System, About This TV, Original System.' \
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
        drop_program || stop 'Could not remove the temporary starter.'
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
        case "$2:$state" in
            lumo:*"signed release yes"*)
                case $state in
                    "runs lumo"*) stop 'Lumo already runs. Only keep FILE can approve a signed trial.' ;;
                esac
                on_tv "$installed next lumo original"
                restart lumo
                say 'Lumo runs once. Check it before using keep FILE.'
                exit 0 ;;
        esac
        on_tv "$installed next $2"
        case $state in "runs $2"*) ;; *) restart "$2" ;; esac
        case $2 in
            lumo) say 'The TV starts Lumo from now on.' ;;
            *) say 'The TV starts its own system from now on.' ;;
        esac ;;
    remove | remove-signed)
        if [ "$2" = remove-signed ]; then declare_signed "$3"; fi
        look
        case $state in
            *"signed release yes"*)
                [ "$signed" = yes ] || stop 'Use remove-signed FILE with the signed installation.'
                case $state in *"
version $version
"*) ;; *) stop 'The installed version differs from the supplied file.' ;; esac ;;
            *) [ "$signed" = no ] || stop 'No matching signed installation.' ;;
        esac
        # A line for each folder that is there: the size, a tab and the name.
        there=$(on_tv "for at in $data; do test ! -d \$at || du -sh \$at; done") || stop "No login on $tv."
        there=$(printf %s "$there" | tr '\t\n' ' ,' | sed 's/,/, /g')
        folders="$folder /data/lumo /data/lumo-net /data/lumo-phone"
        undo=remove
        if [ "$signed" = yes ]; then undo='remove-signed FILE'; fi
        if [ "$#" -eq 2 ] || { [ "$2" = remove-signed ] && [ "$#" -eq 3 ]; }; then
            [ -z "$there" ] ||
                say "These stay on the TV: $there. To take them off as well: $0 $tv $undo --with-data"
            printf 'This deletes Lumo and its settings from the TV. Go on? [y/N] '
        else
            folders="$folders $data"
            [ -z "$there" ] || say "These go as well, with all sign-ins: $there. Nothing brings them back."
            printf 'This deletes Lumo, its settings and all of its data from the TV. Go on? [y/N] '
        fi
        read -r answer
        case $answer in y | Y | yes) ;; *) stop 'Nothing has changed.' ;; esac
        case $state in
            "runs lumo"*)
                on_tv "$installed next original"
                restart original ;;
        esac
        if [ "$signed" = yes ]; then
            look
            case $state in
                "runs original
"*"version $version
"*"signed release yes") ;;
                *) stop 'The original system or the requested signed installation is missing.' ;;
            esac
            bring_program "$private/verified"
        else
            bring
        fi
        on_tv "$brought remove && rm -rf $folders && sync"
        say 'Lumo is gone. The TV starts its own system as before.' ;;
    status)
        look
        say "${state:-Lumo is not on this TV.}" ;;
    *) usage ;;
esac
