#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# A simulated owner, fake programs and a local command recorder. Nothing
# reaches a device. tools/base.sh owns the scratch directory and catalog.
set -euo pipefail
umask 077
# This fixture exercises the older two-directory installer format.
export LUMO_RELEASE_PAIR=1
work=$1
export OWNER="$work/owner" SSH="$work/recorder"
parts=$OWNER/parts
bin=$work/programs
mkdir -p "$parts/wifi" "$bin"
echo 'test public key' > "$parts/authorized_keys"
for file in bcm43569a2-firmware.bin bcm43569a2.nvm; do echo "test radio" > "$parts/wifi/$file"; done
for program in base phone start net hostkey fallback cast hub web; do
    echo "$program" > "$bin/lumo-$program"
done
# Even this tiny controller has to name the exact engine bytes in the kit.
export WEB_NEW_FOLDER="$work/runtime"
mkdir "$WEB_NEW_FOLDER"
python3 -BI - "$bin/lumo-web" "$WEB_NEW_FOLDER" <<'PY'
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
# As in web/build.rs. On a first installation the engine is also the fixed one to return to.
program.write_bytes(b"web" + b"".join(mark + len(raw).to_bytes(4, "little") + raw
                                      for mark in (release.MARK, baseline.RETURN)))
(folder / "engine.json").write_bytes(raw)
(folder / "engine.bin").write_bytes(data)
PY
for license in Dropbear-LICENSE musl-COPYRIGHT; do echo example > "$bin/$license"; done
cp -r "$work/catalog" "$bin/catalog"
# Stray files in the build directory cannot add Hub to a regular base.
bash start/tree.sh "$bin" "$work/tree" "$parts"
[[ ! -e $work/tree/bin/lumo-hub && ! -e $work/tree/bin/lumo-web && ! -e $work/tree/share ]]
saved=$OWNER/release.tar
tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 \
    --numeric-owner --file "$saved" --directory "$work" tree
original=$(sha256sum < "$saved")
for program in base phone start; do echo "new $program" > "$bin/lumo-$program"; done
build() {
    bash tools/hub-release.sh "$1" "$parts" "$bin" "$work/catalog" "$2"
}
refuse() {
    if "$@" > "$work/refusal" 2>&1; then
        echo "Unexpected success running $1" >&2
        exit 1
    fi
}
# Refuse withdrawn inputs even when the selected archive is a link.
mkdir "$work/alias"
ln -s "$saved" "$work/alias/release.tar"
touch "$work/alias/SUPERSEDED"
refuse build "$work/alias/release.tar" "$work/withdrawn"
rm "$work/alias/SUPERSEDED"
ln -s missing "$OWNER/SUPERSEDED"
refuse build "$saved" "$work/withdrawn"
refuse build "$work/alias/release.tar" "$work/withdrawn"
[[ ! -e $work/withdrawn ]]
rm "$OWNER/SUPERSEDED"
ready=$work/ready
build "$work/alias/release.tar" "$ready"
build "$saved" "$work/repeat"
diff -qr "$ready" "$work/repeat"
refuse build "$saved" "$ready"
[[ $(stat -c %a "$ready") == 700 && $(stat -c %a "$ready/release.tar") == 600 ]]
mkdir "$work/check"
tar --same-permissions -xf "$ready/release.tar" -C "$work/check"
tree=$work/check/tree
for program in base phone start hub net hostkey fallback cast; do
    cmp "$bin/lumo-$program" "$tree/bin/lumo-$program"
done
[[ $(stat -c %a "$tree/bin/lumo-hub") == 755 ]]
[[ ! -e $tree/bin/lumo-web ]]
echo 'changed cast binary' > "$bin/lumo-cast"
bash tools/hub-release.sh "$ready/release.tar" "$parts" "$bin" "$work/catalog" "$work/web" --hub-web
cmp "$WEB_NEW_FOLDER/engine.bin" "$work/web/engine.bin"
[[ ! -e $work/web/rollback/engine.json && ! -e $work/web/rollback/engine.bin ]]
tar -xOf "$work/web/release.tar" tree/bin/lumo-web | cmp "$bin/lumo-web" -
tar -xOf "$work/web/release.tar" tree/bin/lumo-cast | cmp "$tree/bin/lumo-cast" -
refuse build "$work/web/release.tar" "$work/downgrade"
[[ $(stat -c %a "$tree/share/lumo-hub") == 755 ]]
for app in "$tree"/share/lumo-hub/*.lumo; do [[ $(stat -c %a "$app") == 644 ]]; done
diff -qr "$work/catalog" "$tree/share/lumo-hub"
cmp "$parts/authorized_keys" "$tree/owner/authorized_keys"
diff -qr "$parts/wifi" "$tree/bin/wifi"
refuse build "$ready/release.tar" "$work/same"
# With Web present, update the program without rebuilding the catalog
# or accepting a different copy of any other installed component.
program_only() (
    local replacement=$work/hub-only out=$work/hub-program
    mkdir "$replacement"
    cp "$bin/lumo-hub" "$replacement"
    apply_hub() {
        bash tools/hub-release.sh "$1" "$parts" "$replacement" - "$out" --hub-program
    }
    refuse apply_hub "$saved"
    grep -q 'Install Hub before' "$work/refusal"
    refuse apply_hub "$work/web/release.tar"
    grep -q 'already has this build' "$work/refusal"
    mv "$replacement"/{lumo-hub,keep}
    ln -s keep "$replacement/lumo-hub"
    echo 'standalone Hub' > "$replacement/keep"
    refuse apply_hub "$work/web/release.tar"
    grep -q 'fresh Hub program' "$work/refusal"
    [[ ! -e $out ]]
    rm "$replacement/lumo-hub"
    mv "$replacement"/{keep,lumo-hub}
    apply_hub "$work/web/release.tar"
    cmp "$work/web/release.tar" "$out/rollback/release.tar"
    cmp "$work/web/engine.json" "$out/engine.json"
    cmp "$out/engine.json" "$out/rollback/engine.json"
    tar -xOf "$out/release.tar" tree/bin/lumo-hub | cmp "$replacement/lumo-hub" -
    python3 -BI - "$out" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "start")
import release
folder = Path(sys.argv[1])
before, after = [release.inventory(d / "release.tar")[1] for d in (folder / "rollback", folder)]
assert {key for key in before.keys() | after.keys() if before.get(key) != after.get(key)} == {
    "bin/lumo-hub", "etc/version"
}
PY
    echo 'Only Hub changed. Catalog, Web and exact rollback verified.'
)
program_only
echo 'another hub' > "$bin/lumo-hub"
build "$ready/release.tar" "$work/next"
# A Cast upgrade must not take this newer Hub. The next Web release
# must in turn preserve the installed launcher and its companion library.
echo 'player library' > "$bin/libcast_lumo.so"
echo 'player in base' > "$bin/lumo-base"
# Recreate the layout of the withdrawn player, including an otherwise
# valid receipt. It predates the SUPERSEDED marker.
mkdir "$work/retired"
bash start/tree.sh --hub "$bin" "$work/retired/tree" "$parts"
tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 \
    --numeric-owner --file "$work/retired/release.tar" --directory "$work/retired" tree
sum=$(sha256sum < "$work/retired/release.tar")
printf '%s %s %s\n' "$(<"$work/tree/etc/version")" "$(<"$work/retired/tree/etc/version")" \
    "${sum%% *}" > "$work/retired/release.txt"
refuse build "$work/retired/release.tar" "$work/mixed-player"
grep -qF 'withdrawn or incomplete Cast player' "$work/refusal"
echo 'example decoder notice' > "$bin/FFmpeg-LICENSE"
bash tools/hub-release.sh "$work/web/release.tar" "$parts" "$bin" - "$work/cast" --cast
for name in lumo-cast lumo-base libcast_lumo.so; do
    tar -xOf "$work/cast/release.tar" "tree/bin/$name" | cmp "$bin/$name" -
done
tar -xOf "$work/cast/release.tar" tree/bin/lumo-hub | cmp "$tree/bin/lumo-hub" -
bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$bin" "$work/catalog" "$work/after" --hub-web
for name in lumo-cast libcast_lumo.so lumo-hub; do
    tar -xOf "$work/after/release.tar" "tree/bin/$name" | cmp "$bin/$name" -
done
# A receiver-only refresh requires a matched installation. A stray
# replacement base in the build directory must stay outside this update.
mkdir "$work/player"
cp "$bin/FFmpeg-LICENSE" "$work/player/"
for name in lumo-cast libcast_lumo.so lumo-base; do
    echo "new $name" >"$work/player/$name"
done
# A receiver update must preserve the installed USB updater, even if a
# different one is beside the new player. Older releases have none.
echo 'installed updater' > "$bin/lumo-update"
echo 'other updater' > "$work/player/lumo-update"
mkdir "$work/usb-base"
bash start/tree.sh --hub-web "$bin" "$work/usb-base/tree" "$parts"
tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 \
    --numeric-owner --file "$work/usb-base/release.tar" --directory "$work/usb-base" tree
# A launcher-only change must keep the verified receiver library.
bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/player" - "$work/launcher" --cast-launcher
refuse bash tools/hub-release.sh "$work/web/release.tar" "$parts" "$work/player" - "$work/no-player" --cast-launcher
refuse bash tools/hub-release.sh "$work/launcher/release.tar" "$parts" "$work/player" - "$work/same-player" --cast-launcher
mkdir "$work/bad-player"
ln -s "$work/player/lumo-cast" "$work/bad-player/lumo-cast"
echo different > "$work/bad-player/FFmpeg-LICENSE"
refuse bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/bad-player" - "$work/mixed-player-notice" --cast-launcher
grep -qF 'The decoder notice differs' "$work/refusal"
cp "$bin/FFmpeg-LICENSE" "$work/bad-player/"
refuse bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/bad-player" - "$work/link-player" --cast-launcher
grep -qF 'Missing Cast launcher' "$work/refusal"
rm "$work/bad-player/FFmpeg-LICENSE"
ln -s "$bin/FFmpeg-LICENSE" "$work/bad-player/FFmpeg-LICENSE"
refuse bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/bad-player" - "$work/link-player-notice" --cast-launcher
grep -qF 'The decoder notice differs' "$work/refusal"
# The library may change alone after an unrelated rebuild of the
# launcher. Never change its notice or introduce a new receiver.
bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/player" - "$work/library" --cast-library
refuse bash tools/hub-release.sh "$work/web/release.tar" "$parts" "$work/player" - "$work/missing-reader" --cast-library
refuse bash tools/hub-release.sh "$work/library/release.tar" "$parts" "$work/player" - "$work/same-reader" --cast-library
mkdir "$work/bad-reader"
cp "$work/player/libcast_lumo.so" "$work/bad-reader/"
echo different > "$work/bad-reader/FFmpeg-LICENSE"
refuse bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/bad-reader" - "$work/mixed-reader" --cast-library
grep -qF 'The decoder notice differs' "$work/refusal"
cp "$bin/FFmpeg-LICENSE" "$work/bad-reader/"
rm "$work/bad-reader/libcast_lumo.so"
ln -s "$work/player/libcast_lumo.so" "$work/bad-reader/libcast_lumo.so"
refuse bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/bad-reader" - "$work/link-reader" --cast-library
grep -qF 'Missing Cast library' "$work/refusal"
bash tools/hub-release.sh "$work/usb-base/release.tar" "$parts" "$work/player" - "$work/usb-receiver" --cast-receiver
refuse bash tools/hub-release.sh "$work/web/release.tar" "$parts" "$work/player" - "$work/no-cast" --cast-receiver
bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/player" - "$work/receiver" --cast-receiver
refuse bash tools/hub-release.sh "$work/receiver/release.tar" "$parts" "$work/player" - "$work/same-cast" --cast-receiver
for name in lumo-cast libcast_lumo.so; do
    tar -xOf "$work/receiver/release.tar" "tree/bin/$name" | cmp "$work/player/$name" -
done
# A Web Engine refresh needs an existing Hub and Web release. None
# of the adjacent programs or packages may be replaced on this path.
refuse bash tools/hub-release.sh "$ready/release.tar" "$parts" "$bin" - "$work/missing" --web
mkdir "$work/only"
for name in lumo-base lumo-web; do echo "change $name" > "$work/only/$name"; done
refuse bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/only" - "$work/refresh" --web
refuse bash tools/hub-release.sh "$work/web/release.tar" "$parts" "$work/only" - "$work/no-player" --web
for name in web cast; do
    bash tools/hub-release.sh "$work/$name/release.tar" "$parts" "$work/only" - "$work/menu-$name" --base
    refuse bash tools/hub-release.sh "$work/menu-$name/release.tar" "$parts" "$work/only" - "$work/same-base" --base
done
# One part at a time, from a release that never had the updater. Everything
# else in the build directory is a stray program.
mkdir "$work/part"
for name in base cast hub net phone start update web; do echo "part $name" > "$work/part/lumo-$name"; done
for part in network phone updater; do
    bash tools/hub-release.sh "$work/cast/release.tar" "$parts" "$work/part" - "$work/part-$part" "--$part"
    refuse bash tools/hub-release.sh "$work/part-$part/release.tar" "$parts" "$work/part" - "$work/same-part" "--$part"
done
# The updater then stays when the next part changes.
bash tools/hub-release.sh "$work/part-updater/release.tar" "$parts" "$work/part" - "$work/part-both" --network
python3 -BI - "$work" <<'PY'
from pathlib import Path
import sys
import tarfile

def contents(name):
    with tarfile.open(Path(sys.argv[1]) / name / "release.tar") as archive:
        return {m.name: (m.mode, m.linkname, archive.extractfile(m).read() if m.isfile() else None)
                for m in archive}

def difference(before, after):
    return {name for name in before.keys() | after.keys() if before.get(name) != after.get(name)}

import hashlib, json
top = Path(sys.argv[1])
for source, output in (("cast", "part-network"), ("web", "menu-web"),
                       ("web", "cast"), ("cast", "library"), ("cast", "launcher"),
                       ("cast", "receiver"), ("usb-base", "usb-receiver")):
    saved = (top / source / "release.tar").read_bytes()
    made = top / output
    rollback = made / "rollback"
    assert (rollback / "release.tar").read_bytes() == saved
    a, b, _ = (made / "release.txt").read_text().split()
    assert (rollback / "release.txt").read_text().split() == [b, a, hashlib.sha256(saved).hexdigest()]
    pair, undo = (json.loads((d / "components.json").read_bytes()) for d in [made, rollback])
    assert pair["from"] == undo["to"] and pair["to"] == undo["from"]
    assert pair["from"]["version"] == a and pair["to"]["version"] == b
    assert "owner/authorized_keys" not in pair["to"]["components"]
original = contents("web")
player = contents("cast")
usb = contents("usb-base")
assert difference(player, contents("launcher")) == {"tree/bin/lumo-cast", "tree/etc/version"}
assert contents("launcher")["tree/bin/lumo-cast"] == (0o755, "", b"new lumo-cast\n")
assert difference(player, contents("library")) == {"tree/bin/libcast_lumo.so", "tree/etc/version"}
assert contents("library")["tree/bin/libcast_lumo.so"] == (0o644, "", b"new libcast_lumo.so\n")
assert "tree/bin/lumo-update" not in player
assert usb["tree/bin/lumo-update"] == (0o755, "", b"installed updater\n")
for before, after in [(player, contents("receiver")), (usb, contents("usb-receiver"))]:
    assert difference(before, after) == {
        "tree/bin/lumo-cast", "tree/bin/libcast_lumo.so", "tree/etc/version",
    }
parts = {"network": {"net"}, "phone": {"phone"}, "updater": {"start", "update"}}
for part, programs in parts.items():
    changed = contents("part-" + part)
    assert difference(player, changed) == {"tree/bin/lumo-" + name for name in programs} | {"tree/etc/version"}
    for name in programs:
        assert changed["tree/bin/lumo-" + name] == (0o755, "", f"part {name}\n".encode())
assert difference(contents("part-updater"), contents("part-both")) == {"tree/bin/lumo-net", "tree/etc/version"}
for name in ("web", "cast"):
    assert difference(contents(name), contents("menu-" + name)) == {
        "tree/bin/lumo-base", "tree/etc/version",
    }
license_path = "tree/etc/licenses/FFmpeg-LICENSE"
assert license_path not in original
assert difference(original, player) == {
    "tree/bin/lumo-base", "tree/bin/lumo-cast", "tree/bin/libcast_lumo.so",
    "tree/etc/version", license_path,
}
# Synthetic controllers have no receipt. Positive Web-only comparisons
# use the paired controller fixtures in web/test_support.py.
assert all(contents(n)[license_path][0] == 0o644 for n in ("cast", "after"))
PY
for variant in cast after; do
    tar -xOf "$work/$variant/release.tar" tree/etc/licenses/FFmpeg-LICENSE |
        cmp "$bin/FFmpeg-LICENSE" -
done
[[ ! -e $work/refresh && ! -e $work/no-player ]]
echo other > "$parts/authorized_keys"
refuse build "$saved" "$work/mixed"
[[ ! -e $work/mixed ]]

# The update command must reject a corrupt package before asking for
# status, and reject a different TV or unfinished update before writing.
export LOG=$work/log FROM TO
read -r FROM TO _ < "$ready/release.txt"
[[ $FROM == "$(<"$work/tree/etc/version")" && $TO == "$(<"$tree/etc/version")" ]]
cat > "$SSH" <<'RECORDER'
#!/usr/bin/env bash
set -euo pipefail
[[ ${@: -2:1} == demo ]]
status() {
    local version=${RUNNING:-$FROM} waiting=${WAITING:-no} kept=yes
    if [[ -f $LOG.start ]]; then
        version=${BOOT:-$TO}
        waiting=${QUEUED:-no}
        if [[ -e $LOG.attempt ]]; then
            version=${LATER:-$version}
            waiting=${PENDING:-$waiting}
        fi
        if [[ $version != "$FROM" && ! -e $LOG.done ]]; then kept=no; fi
    fi
    echo 'only system yes'
    echo "version $version"
    echo "kept $kept"
    echo "another version waits $waiting"
}
echo call >> "$LOG"
case ${!#} in
    *'boot_id'*)
        if [[ -f $LOG.start ]]; then echo after; status; else echo before; fi ;;
    *'lumo-start status'*) status ;;
    *'lumo-base focus') echo '{"focus":{"page":"menu"}}' ;;
    *'lumo-start release') cat > "$LOG.sent" ;;
    *'lumo-start restart') touch "$LOG.start" ;;
    *'lumo-start settle')
        if [[ ${RETRY:-no} == yes && ! -e $LOG.attempt ]]; then
            touch "$LOG.attempt"
            exit 1
        fi
        touch "$LOG.done" ;;
    *) exit 3 ;;
esac
RECORDER
chmod 700 "$SSH"
update() (
    # This fixture's controller changes state immediately.
    sleep() { :; }
    export -f sleep
    bash start/alone.sh demo update "$1"
)
for file in rollback/release.txt rollback/release.tar components.json rollback/components.json; do
    mv "$work/repeat/$file" "$work/original"
    refuse update "$work/repeat"
    echo changed > "$work/repeat/$file"
    refuse update "$work/repeat"
    mv -f "$work/original" "$work/repeat/$file"
done
echo changed >> "$work/repeat/release.tar"
refuse update "$work/repeat"
refuse update "$work/retired"
grep -qF 'withdrawn or incomplete Cast player' "$work/refusal"
mkdir "$work/links"
touch "$ready/SUPERSEDED"
refuse update "$ready"
for file in release.tar release.txt; do
    cp "$ready"/release.{txt,tar} "$work/links/"
    ln -sf "$ready/$file" "$work/links/$file"
    refuse update "$work/links"
    rm "$work/links"/release.{txt,tar}
done
rm "$ready/SUPERSEDED"
ln -s "$ready"/release.{txt,tar} "$work/links/"
ln -s missing "$work/links/SUPERSEDED"
refuse update "$work/links"
rm "$work/links/SUPERSEDED"
[[ ! -e $LOG ]]
RUNNING=different refuse update "$ready"
WAITING=yes refuse update "$ready"
[[ -s $LOG && ! -e $LOG.sent && ! -e $LOG.start ]]

# Never settle an unexpected trial, a fallback, or a second pending update.
LOG=$work/wrong
BOOT=ffffffffffff refuse update "$ready"
[[ -e $LOG.start && ! -e $LOG.done ]]
if grep -q 'previous release' "$work/refusal"; then exit 1; fi
LOG=$work/queued
QUEUED=yes refuse update "$ready"
[[ -e $LOG.start && ! -e $LOG.done ]]
LOG=$work/fallback
RETRY=yes LATER=$FROM refuse update "$ready"
grep -qF "returned to the previous release $FROM" "$work/refusal"
[[ -e $LOG.attempt && ! -e $LOG.done ]]
LOG=$work/other
RETRY=yes LATER=ffffffffffff refuse update "$ready"
[[ -e $LOG.attempt && ! -e $LOG.done ]]
LOG=$work/pending
RETRY=yes PENDING=yes refuse update "$ready"
[[ -e $LOG.attempt && ! -e $LOG.done ]]
LOG=$work/retry
RETRY=yes update "$work/links"
[[ -e $LOG.attempt && -e $LOG.done ]]
LOG=$work/success
update "$ready"
cmp "$ready/release.tar" "$LOG.sent"
[[ -e $LOG.done && $(sha256sum < "$saved") == "$original" ]]

# A drive with a prepared release has the same bytes, signed by the owner. No TV is asked for it.
LOG=$work/drive
mkdir "$work/usb"
drive() { bash start/alone.sh demo drive "$work/usb" "$1"; }
refuse drive "$ready"
grep -qF 'The key that signs is missing' "$work/refusal"
openssl genpkey -algorithm ed25519 -out "$OWNER/owner.pem"
# start/restore.py checks the drive against the reader on the TV: an ARM program, its format, this
# owner's key. start/tests/drive.sh does the same with the real program.
{
    printf '\177ELF\1\1%012d\50\0Lumo restore inventory 1\nLumo owner key\n\0' 0
    openssl pkey -in "$OWNER/owner.pem" -pubout -outform DER | tail -c 32
} > "$OWNER/lumo-first"
refuse drive "$work/repeat"
refuse drive "$work/retired"
[[ -z $(ls -A "$work/usb") ]]
drive "$ready"
package=$work/usb/lumo-restore.bin
tail -c +81 "$package" | cmp "$ready/release.tar" -
head -c 80 "$package" | tail -c 64 > "$work/signature"
{ head -c 16 "$package"; cat "$ready/release.tar"; } > "$work/signed"
openssl pkeyutl -verify -rawin -in "$work/signed" -inkey "$OWNER/owner.pem" -sigfile "$work/signature"
[[ ! -e $LOG && ! -e $OWNER/lumo-restore.bin && $(sha256sum < "$saved") == "$original" ]]
echo 'Package, permissions, repeat build, withdrawal, trial, transfer and drive checks passed.'
