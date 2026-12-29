#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Exercise the exported catalog as the same separate user as on the TV.
# The build stays on SSD. Only the tiny catalog and the private app data
# go into a mount that belongs to this disposable namespace.
set -euo pipefail
if [[ $1 != inside ]]; then
    exec unshare --user --map-root-user --map-auto --mount --net --pid --fork \
        --mount-proc --kill-child bash "$0" inside "$@"
fi
[[ $$ == 1 && $# == 4 && $(id -u) == 0 ]] || exit 2
program=$2
ask=$3
catalog=$4
mount -t tmpfs -o size=1m,mode=0755,noexec,nodev,nosuid tmpfs /mnt
cp -a -- "$catalog" /mnt/catalog
cd /mnt

start_hub() {
    "$program" settings=/mnt/data run=/mnt/run catalog=/mnt/catalog 2> log &
    hub=$!
    for ((n = 0; n < 150; n++)); do
        if grep -Fxq 'Lumo Hub ready' log; then break; fi
        kill -0 "$hub"
        sleep 0.02
    done
    grep -Fxq 'Lumo Hub ready' log
    local status=/proc/$hub/status
    grep -qx $'Uid:\t7346\t7346\t7346\t7346' "$status"
    grep -qx $'Gid:\t7346\t7346\t7346\t7346' "$status"
    grep -Eq $'^Groups:\t *$' "$status"
    grep -Eq $'^CapPrm:\t0+$' "$status"
    grep -qx $'NoNewPrivs:\t1' "$status"
    [[ $(readlink "/proc/$hub/ns/net") != "$(readlink /proc/self/ns/net)" ]]
    [[ $(stat -c %u:%g:%a data) == 7346:7346:700 ]]
    [[ $(stat -c %u:%g:%a run/socket) == 7346:7346:600 ]]
    setpriv --reuid=7345 --regid=7300 --clear-groups -- test ! -x /mnt/run
    setpriv --reuid=7345 --regid=7300 --clear-groups -- test ! -x /mnt/data
}

stop_hub() {
    kill -TERM "$hub"
    wait "$hub"
    [[ ! -e run/socket && ! -e run/socket.new ]]
}

page() {
    "$ask" /mnt/run "{\"order\":\"page\",\"page\":\"hub/1/1/31/$1\"}"
}

choose() {
    local target
    target=$(page "$1" | jq -ers --arg row "$2" '.[] | select(.row == $row) | .opens')
    [[ $target == do.* ]]
    "$ask" /mnt/run "{\"order\":\"choose\",\"page\":\"hub/1/1/31/$1\",\"row\":\"$2\",\"value\":\"$target\"}" |
        jq -es 'last.done == "choose"' > /dev/null
}

start_hub
page store | jq -es '[.[] | select(.row) | .row] == ["lanternbay","quickcount","scoreboard"]' > /dev/null
choose detail.scoreboard install
[[ $(stat -c %u:%g:%a data/library.json) == 7346:7346:600 ]]
stop_hub

# Detach the supply of packages before reopening the installed copy.
mv catalog detached
start_hub
page store | jq -es '[.[] | select(.row) | .row] == ["scoreboard"]' > /dev/null
page run.scoreboard.0.0.0 | jq -es 'any(.[]; .row == "button0")' > /dev/null
choose detail.scoreboard disable
choose detail.scoreboard enable
choose remove.scoreboard remove
stop_hub
[[ -z $(find run data -mindepth 1 -print -quit) ]]
echo 'Hub has its own user and private socket, and no network. An installed app worked without the catalog and left no files after removal.'
