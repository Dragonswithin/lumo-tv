#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# How DESKTOP_ACTION puts the program of Lumo Desktop into an update, keeps it and takes it out
# again. Run by `make check-desktop-release` with a new folder. Everything is made up: small
# text files stand in for the programs, and no key, image or TV is involved.
set -euo pipefail
umask 077
unset LUMO_RELEASE_PAIR DESKTOP_ACTION
room=$(realpath -m "$1")
bin=$room/fresh
mkdir -p "$bin" "$room"/{before,bare}
door=/tmp/lumo-base/player-0002.sock
# One TV with Hub and Player from before the desktop, and one without Hub.
TEST_PLAYER=current TEST_DOOR=$door bash start/tests/release.sh "$room/before" old owner > /dev/null
echo old > "$room/before/programs/lumo-update"
rm -r "$room/before/tree"
bash start/tree.sh --hub "$room/before/programs" "$room/before/tree" "$room/before/parts"
tar --format=ustar --sort=name --numeric-owner --mtime=@0 --owner=0 --group=0 \
    -C "$room/before" -cf "$room/before.tar" tree
bash start/tests/release.sh "$room/bare" old owner > "$room/bare.tar"

fresh() { # NAME PROTOCOL...
    printf '%s\n' "fresh $1" "$door" "${@:2}" > "$bin/lumo-$1"
}
first=lumo-desktop-protocol-0001 second=lumo-desktop-protocol-0002
build() { # INSTALLED ACTION MODE NEW
    DESKTOP_ACTION=$2 bash tools/hub-release.sh "$room/$1.tar" "$room/before/parts" "$bin" "$room/catalog" "$room/$4" "--$3" \
        > "$room/report" 2>&1
}
accept() {
    build "$@" || { cat "$room/report" >&2; exit 1; }
    cp "$room/$4/release.tar" "$room/$4.tar"
}
reject() { # INSTALLED ACTION MODE WORDS
    if build "$1" "$2" "$3" rejected; then
        echo "Accepted $1 $2 $3" >&2
        exit 1
    fi
    grep -qF -- "$4" "$room/report" || { cat "$room/report" >&2; exit 1; }
    [[ ! -e $room/rejected ]]
}

fresh base "$first"
reject before add desktop 'Expected a fresh Desktop program.'
fresh desktop "$first"
# The installed Base is from before the desktop and doesn't have the messages.
reject before add desktop 'missing or ambiguous Desktop protocol'
reject before update base 'No Desktop is installed.'
reject before remove desktop 'No Desktop is installed.'
reject before keep desktop 'Missing Desktop action.'
reject before other base 'Unknown Desktop action.'
reject bare add base 'Desktop needs Hub and a compatible Base'
accept before add base added
reject added add base 'Use update for an installed Desktop.'

# A later Base keeps the desktop, if both still speak the same.
echo again >> "$bin/lumo-base"
accept added keep base kept
fresh desktop "$first" again
accept kept update desktop updated

# A whole package for the TV, one step after the other, and nobody mentions the desktop.
for name in phone start update net bluetooth; do echo "fresh $name" > "$bin/lumo-$name"; done
fresh player
echo roots > "$bin/ca-certificates-COPYRIGHT"
echo later >> "$bin/lumo-base"
BLUETOOTH_ACTION=add accept updated keep base-phone-updater phones
accept phones keep network net
accept net keep player-update player
mkdir "$room"/{engine,catalog}
echo app > "$room/catalog/app.lumo"
echo 'fresh hub' > "$bin/lumo-hub"
python3 -BI - "$bin/lumo-web" "$room/engine" <<'PY'
# A Web controller that names one tiny engine, as in web/build.rs.
from hashlib import sha256
import json, sys
from pathlib import Path
sys.path[:0] = ["start", "web"]
import baseline, release

program, folder = map(Path, sys.argv[1:])
data = b"test engine"
digest = sha256(data).hexdigest()
raw = json.dumps(dict(format=1, engine="2.54.6", viewer=3, sha256=digest,
                      files=[["launch", len(data), True, digest]])).encode()
program.write_bytes(b"web" + b"".join(mark + len(raw).to_bytes(4, "little") + raw
                                      for mark in (release.MARK, baseline.RETURN)))
(folder / "engine.json").write_bytes(raw)
(folder / "engine.bin").write_bytes(data)
PY
echo web >> "$bin/lumo-base"
WEB_NEW_FOLDER=$room/engine accept player keep hub-web web

fresh base "$second"
reject updated keep base 'Desktop needs Hub and a compatible Base'
reject updated update base 'Desktop needs Hub and a compatible Base'
fresh desktop "$second"
reject updated update desktop 'Desktop needs Hub and a compatible Base'
fresh desktop "$first" "$second"
reject updated update base 'missing or ambiguous Desktop protocol'
fresh desktop "$second"
accept updated update base together
accept together remove desktop removed

python3 -BI - "$room" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "start")
import release

room = Path(sys.argv[1])
always = {release.ADDITIONS, "etc/version"}
for before, after, changed in [
        ("before", "added", {"bin/lumo-base", release.DESKTOP}), ("added", "kept", {"bin/lumo-base"}),
        ("kept", "updated", {release.DESKTOP}), ("updated", "together", {"bin/lumo-base", release.DESKTOP}),
        ("updated", "phones", {"bin/lumo-base", "bin/lumo-phone", "bin/lumo-start", "bin/lumo-update",
                               "bin/lumo-bluetooth", "etc/licenses/Embassy-LICENSE", release.ADDITIONS}),
        ("phones", "net", {"bin/lumo-net"}), ("net", "player", {release.PLAYER, release.PLAYER_NOTICE, release.ADDITIONS}),
        ("player", "web", {"bin/lumo-base", "bin/lumo-hub", "bin/lumo-web", "share/lumo-hub/first.lumo", "share/lumo-hub/app.lumo"}),
        ("together", "removed", {release.DESKTOP})]:
    (_, old), (_, new) = (release.inventory(room / f"{name}.tar") for name in (before, after))
    found = {name for name in old.keys() | new.keys() if old.get(name) != new.get(name)}
    expected = changed | (always if release.DESKTOP in changed else {"etc/version"})
    assert found == expected, (before, after, found)
    assert (release.DESKTOP in new) == (after != "removed") and release.PLAYER in new, after
# The desktop of the last step is the one that was there before the first.
first, last = (release.inventory(room / f"{name}.tar")[1][release.DESKTOP] for name in ("updated", "web"))
assert first == last
PY
echo 'Desktop is added, updated and removed alone or with Base, and stays through a whole package.'
echo 'Programs that do not fit are refused.'
