#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Generated owner archive, dummy bytes. No devices, signing or external data.
set -euo pipefail
umask 077
# This fixture exercises the older two-directory installer format.
export LUMO_RELEASE_PAIR=1
root=$1
bin=$1/packages parts=$1/parts
mkdir -p "$parts/wifi" "$bin/catalog"
echo test > "$parts/authorized_keys"
for file in bcm43569a2-firmware.bin bcm43569a2.nvm; do echo fixture > "$parts/wifi/$file"; done
for name in base start phone net hub update hostkey fallback cast; do echo "current $name" > "$bin/lumo-$name"; done
for name in musl-COPYRIGHT Dropbear-LICENSE ca-certificates-COPYRIGHT; do echo copy > "$bin/$name"; done
echo app > "$bin/catalog/test.lumo"
socket=/tmp/lumo-base/player-0002.sock
echo "$socket" >> "$bin/lumo-base"
build() {
    bash tools/hub-release.sh "$top/$1/release.tar" "$parts" "$bin" - "$top/$2" "--$3" >/dev/null
    cmp "$top/$1/release.tar" "$top/$2/rollback/release.tar"
    python3 -BI start/release.py "$top/$2/rollback/release.tar" --prepared "$top/$2/rollback/release.txt" >/dev/null
}
reject() {
    if bash tools/hub-release.sh "$top/$1/release.tar" "$parts" "$bin" - "$top/rejected" "--$2" >/dev/null 2>&1; then
        echo "Unexpectedly accepted $1 $2" >&2
        exit 1
    fi
    [[ ! -e $top/rejected ]]
}
# The installer must detect an account removal before its first
# connection. After restart it must use the decision for this trial.
check_consent() (
    export room=$root/consent
    mkdir "$room"
    cat >"$room/ssh" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
cd "$room"
touch connected
state() {
    local version=$old kept=yes
    if [[ -f running ]]; then
        version=$trial
        if [[ ! -f decided ]]; then kept=no; fi
    fi
    echo "only system yes"
    echo "version $version"
    echo "kept $kept"
    echo "another version waits no"
    if [[ -f running && $report != legacy ]]; then echo "player removal $report"; fi
}
command=${!#}
case $command in
    *'lumo-base focus') echo '{"focus":{"page":"menu"}}' ;;
    *'lumo-start release') cmp - "$pair/release.tar"; touch ready ;;
    *'lumo-start restart') test -f ready; touch running ;;
    *'echo $start') echo initial ;;
    *'echo $start;'*) echo following; state ;;
    *'lumo-start status') state ;;
    *'lumo-start settle remove-player') echo remove >decided ;;
    *'lumo-start settle') echo keep >decided ;;
    *) exit 71 ;;
esac
FAKE
    printf '#!/bin/sh\nexit 0\n' >"$room/sleep"
    chmod 700 "$room"/{ssh,sleep}
    export SSH="$room/ssh" PATH="$room:$PATH"
    owner_update() {
        export pair="$top/$1" report=$2 old trial
        read -r old trial _ <"$pair/release.txt"
        shift 2
        rm -f "$room"/{connected,ready,running,decided}
        bash start/alone.sh root@tv.invalid update "$pair" "$@" >"$room/result" 2>&1
    }
    for name in removed installed/rollback; do
        if owner_update "$name" yes; then exit 1; fi
        grep -q -- '--remove-player' "$room/result"
        [[ ! -e $room/connected ]]
    done
    if owner_update changed no --remove-player; then exit 1; fi
    [[ ! -e $room/connected ]]
    if owner_update removed no --remove-player; then exit 1; fi
    [[ -e $room/running && ! -e $room/decided ]]
    if owner_update changed yes; then exit 1; fi
    [[ -e $room/running && ! -e $room/decided ]]
    owner_update removed yes --remove-player
    [[ $(cat "$room/decided") == remove ]]
    owner_update installed/rollback legacy --remove-player
    [[ $(cat "$room/decided") == keep ]]
    grep -q 'Older starter' "$room/result"
    owner_update changed no
    [[ $(cat "$room/decided") == keep ]]
    echo "Player removal and refusal checked with a disposable SSH stand-in."
)
for layout in first alongside; do
    top=$root/$layout
    mkdir -p "$top/old"
    if [[ $layout == alongside ]]; then
        mkdir "$bin/additions"
        echo companion > "$bin/additions/lumo-demo"
        echo rights > "$bin/additions/Demo-LICENSE"
    fi
    bash start/tree.sh --hub "$bin" "$top/old/tree" "$parts"
    tar --format=ustar --sort=name --numeric-owner --mtime=@0 --owner=0 --group=0 \
        -C "$top/old" -cf "$top/old/release.tar" tree
    echo "$socket" > "$bin/lumo-player"
    build old installed player-add
    if [[ $layout == first ]]; then
        reject old player-remove
        reject old player-update
        reject installed player-add
        reject installed player-update
        mv "$top/installed/"{components.json,missing}
        mv "$top/installed/rollback/"{components.json,missing}
        for path in "$top/installed"{,/rollback}; do
            if python3 -BI start/release.py "$path/release.tar" --prepared "$path/release.txt" >/dev/null 2>&1; then
                echo 'Missing component manifests accepted' >&2
                exit 1
            fi
        done
        mv "$top/installed/"{missing,components.json}
        mv "$top/installed/rollback/"{missing,components.json}
        echo /tmp/lumo-base/player-0001.sock > "$bin/lumo-player"
        reject installed player-update
        echo "$socket" > "$bin/lumo-player"
    fi
    echo newer >> "$bin/lumo-player"
    build installed changed player-update
    echo "other $layout" >> "$bin/lumo-phone"
    build changed phone phone
    # A Base update must carry the installed Player and its inventory.
    # A Base without the matching socket would strand that app.
    cp "$bin/lumo-base" "$top/original-base"
    echo /tmp/lumo-base/player-0001.sock > "$bin/lumo-base"
    reject changed base
    cp "$top/original-base" "$bin/lumo-base"
    echo "new base $layout" >> "$bin/lumo-base"
    build changed base base
    mv "$top/original-base" "$bin/lumo-base"
    build changed removed player-remove
    cmp "$top/old/release.tar" "$top/removed/release.tar"
    if [[ $layout == first ]]; then check_consent; fi
    python3 -BI - "$top" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "start")
import release
def files(folder):
    return release.inventory(Path(sys.argv[1]) / folder / "release.tar")[1]
def diff(left, right):
    a, b = files(left), files(right)
    return {k for k in a.keys() | b.keys() if a.get(k) != b.get(k)}
assert diff("old", "installed") == {"etc/version", release.ADDITIONS, release.PLAYER, release.PLAYER_NOTICE}
assert diff("installed", "changed") == {"etc/version", release.ADDITIONS, release.PLAYER}
assert diff("changed", "phone") == {"etc/version", "bin/lumo-phone"}
assert diff("changed", "base") == {"etc/version", "bin/lumo-base"}
PY
done
echo 'Player additions, replacement, exact removal, other programs, notices and inverses checked.'
