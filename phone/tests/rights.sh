#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Checks that lumo-phone gives up root and still keeps its files. It starts the program as the
# root of a small world of its own, where nothing else runs and no network is near. That needs
# numbers for more users in /etc/subuid and /etc/subgid.
#
# rights.sh PROGRAM, which is lumo-phone built for this computer
set -euo pipefail

if [[ $1 != inside ]]; then
    exec unshare --user --map-root-user --map-auto --mount --net --pid --fork --mount-proc \
        --kill-child bash "$0" inside "$(realpath "$1")"
fi

program=$2
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
# Its user cannot come this way, only the program while it is still root.
chmod 700 "$work"
settings=$work/phone

fail() {
    echo "rights.sh: $*" >&2
    exit 1
}

start() {
    "$program" settings="$settings" run="$work/run" base="$work/base" net="$work/net" \
        record="$work/record" "$@" 2> "$work/log" &
    phone=$!
    sleep 2
    local about
    about=$(< "/proc/$phone/status")
    grep -q $'^Uid:\t7345\t7345\t7345\t7345$' <<< "$about" || fail "it has another user"
    grep -q $'^Gid:\t7300\t7300\t7300\t7300$' <<< "$about" || fail "it has another group"
    grep -Eq $'^Groups:\t *$' <<< "$about" || fail "it is in more groups"
    grep -Eq $'^CapPrm:\t0+$' <<< "$about" || fail "it can still do what root can"
    ! grep -v "serial number" "$work/log" || fail "it cannot use its files"
}

end() {
    kill "$phone"
    wait "$phone" || fail "it did not end by itself"
}

start
certificate=$(< "$settings/certificate.json")
end
# As after a copy from somewhere else. The user of the program gets everything again.
chown -R 0:0 "$settings"
start
[[ $certificate == "$(< "$settings/certificate.json")" ]] || fail "the certificate is new"
end
# After disabling Network, the same user and certificate still serve a
# paired phone. This process is alone in the private network namespace.
start network=off
[[ $certificate == "$(< "$settings/certificate.json")" ]] || fail "the certificate changed"
[[ -S $work/run/bluetooth && $(stat -c %a "$work/run/bluetooth") == 600 ]] || fail "no private socket"
grep -qF " $work/run/bluetooth" /proc/net/unix || fail "Bluetooth is not listening"
for table in /proc/net/{tcp,tcp6,udp,udp6}; do
    [[ ! -e $table ]] || awk 'NR > 1 { exit 1 }' "$table" || fail "unexpected IP socket"
done
end
echo "Bluetooth alone needs no IP socket."
# The program's user has made a link to a file of root, which has to stay with root.
touch "$work/secret"
ln "$work/secret" "$settings/link"
start
[[ $(stat -c %u "$work/secret") == 0 ]] || fail "it has taken a file of root"
end
echo "lumo-phone works without the rights of root, and it has kept its files."
