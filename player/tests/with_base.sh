#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Change the Player visit protocol in one forward update. Use both an
# existing Player without USB and a first addition with USB installed.
set -euo pipefail
umask 077
unset LUMO_RELEASE_PAIR
room=$(realpath -m "$1")
bin=$room/fresh
mkdir -p "$bin"
TEST_ADDITIONS=yes TEST_PLAYER=current TEST_DOOR=/tmp/lumo-base/player-0002.sock \
    bash start/tests/release.sh "$room" source owner > "$room/installed.tar"
rm "$room/programs/additions/"{lumo-player,Player-CA-COPYRIGHT}
echo old > "$room/programs/lumo-update"
bash start/tree.sh --hub "$room/programs" "$room/without/tree" "$room/parts"
tar --format=ustar --sort=name --numeric-owner --mtime=@0 --owner=0 --group=0 \
    -C "$room/without" -cf "$room/without.tar" tree

door=/tmp/lumo-base/player-0003.sock
echo "$door" > "$bin/lumo-base"
echo "$door" > "$bin/lumo-player"
echo roots > "$bin/ca-certificates-COPYRIGHT"
echo new > "$bin/lumo-update"
echo 'session.json session.new music.json music.new photos.json photos.new' > "$bin/lumo-start"
build() {
    bash tools/hub-release.sh "$room/$1.tar" "$room/parts" "$bin" - "$room/$3" "--$2" >"$room/report" 2>&1
}
reject() {
    if build "$1" "$2" rejected; then
        echo "Accepted incompatible $1 $2" >&2
        exit 1
    fi
    [[ ! -e $room/rejected ]]
}
# Reject either protocol change alone, even for a single account.
reject installed player-update
reject installed base
reject installed player-add-with-base
reject without player-update-with-base
reject installed player-add-with-base-only
reject without player-update-with-base-only
reject installed player-remove-with-base-only
# A page change alone needs no new starter. Even with newer versions
# present in the build directory the two installed programs must stay.
build installed player-update-with-base-only pages || { cat "$room/report" >&2; exit 1; }
build without player-add-with-base-only first || { cat "$room/report" >&2; exit 1; }
printf 'music.json\0photos.json\0' >> "$bin/lumo-player"
# The same builds must now fail because the installed starter cannot
# clear the additional accounts. Supplying a new starter elsewhere in
# the build folder must not hide that incompatibility.
reject installed player-update-with-base-only
reject without player-add-with-base-only
mv "$bin/"{lumo-start,matched}
echo old > "$bin/lumo-start"
reject installed player-update-with-base
mv "$bin/"{matched,lumo-start}
mv "$bin/"{lumo-update,usb}
reject without player-add-with-base
mv "$bin/"{usb,lumo-update}
build installed player-update-with-base upgrade || { cat "$room/report" >&2; exit 1; }
build without player-add-with-base added || { cat "$room/report" >&2; exit 1; }
python3 -BI - "$room" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "start")
import release

room = Path(sys.argv[1])
for source, target, usb, starter in [
        ("installed", "upgrade", False, True), ("without", "added", True, True),
        ("installed", "pages", False, False), ("without", "first", True, False)]:
    dest = room / target
    assert not (dest / "rollback").exists()
    _, before = release.inventory(room / (source + ".tar"))
    info, after = release.inventory(dest / "release.tar")
    assert info["player"]["protocol"] == 3
    changes = {k for k in before.keys() | after.keys() if before.get(k) != after.get(k)}
    expected = {"bin/lumo-base", release.PLAYER, release.PLAYER_NOTICE, release.ADDITIONS, "etc/version"}
    if starter:
        expected.add("bin/lumo-start")
        if usb:
            expected.add("bin/lumo-update")
    assert changes == expected, changes ^ expected
    assert ("bin/lumo-update" in after) == usb
    assert "bin/lumo-player-2" in after
print("Player and Base changed together. Existing additions, starter choice and USB choice preserved.")
PY
