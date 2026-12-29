#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run only under tools/base.sh's disposable PID, user and network namespaces.
set -euo pipefail
[[ $$ == 1 && ( $# == 2 || $# == 3 ) && $2 == /var/tmp/lumo-base.*/tv ]] || exit 2
programs=$1
tv=$2
mkdir "$tv"
ip link set lo up
address=127.0.0.1/8
if [[ $# == 3 ]]; then
    # Core's discovery service needs an interface that allows multicast.
    # This is a dead end inside the new network namespace. No veth or bridge.
    ip link add lumolab type dummy
    address=192.0.2.2/24
    ip addr add "$address" dev lumolab
    ip link set lumolab up
    ip route add default dev lumolab
fi
unshare --user "$programs/lumo-hub" settings="$tv/library" run="$tv/hub" catalog="$PWD/hub/catalog" &
"$programs/examples/neighbors" "$tv" "$address" hub > "$tv/orders" &
unshare --user "$programs/lumo-phone" settings="$tv/phones" run="$tv/phone" \
    base="$tv/base" net="$tv/net" address="${address%/*}" port=7345 record="$tv/no-record" &
# Only the virtual TV has this socket and this synthetic PIN.
if [[ $# == 3 ]]; then
    # Drop the host's credentials, package overrides and configuration.
    env -i HOME="$tv" TMPDIR="$tv" PATH=/usr/bin LANG=C.UTF-8 \
        "$3" -Bs -u hub/tests/core.py "$tv"
else
    python3 -Bs hub/tests/assistant.py "$tv"
fi
