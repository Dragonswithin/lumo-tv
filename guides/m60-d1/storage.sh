#!/bin/sh
# Run only on a rooted M60-D1 with firmware 11.0.120.1-1.
# Defaults to a read-only check. Never stops services or requests a reboot.
set -eu
PATH=/bin:/system/bin:/sbin
LD_LIBRARY_PATH=/system/lib
export PATH LD_LIBRARY_PATH
umask 077
S=/dev/block/platform/sigma-sdhci.0/by-name/system
DIR=/system/bin/vizios
BIN=$DIR/storaged
BKP=$DIR/.storaged-original-11.0.120.1-1
TMP=$DIR/.storaged-100ms-install
SRC=/tmp/m60-stage/storaged
STOCK=d1edbef5f24f2898ce38f53a0b3c3a68e7a2cd3f
PATCH=c04274e22d4be94e6f95d3eccd89bb67f6af3ac5
is_ro(){ grep -q "^$S /system ext4 ro," /proc/mounts; }
is_rw(){ grep -q "^$S /system ext4 rw," /proc/mounts; }
missing(){ test ! -e "$1" && test ! -L "$1"; }
digest(){ sha1sum "$1" | cut -d' ' -f1; }
match(){
    test -f "$1" && test ! -L "$1" &&
    test "$(stat -c '%a %u %g %h %s' "$1")" = "755 0 0 $3 1929956" &&
    test "$(digest "$1")" = "$2"
}
is_ro
for dir in /system /system/bin "$DIR"; do
    test ! -L "$dir"
    test "$(stat -c '%F %a %u %g' "$dir")" = 'directory 755 0 0'
done
test "$(digest "$DIR/storaged-launcher.sh")" = d4818fe5930932d76785d6f48828a22fce8210ee
test "$(digest /system/bin/StartStoraged.sh)" = dc113bcfb0b7664be3626ce21732f48f580fa15c
missing "$TMP"
mode=${1:-check}
if match "$BIN" "$STOCK" 1 && missing "$BKP"; then
    echo 'Original executable on disk.'
    test "$mode" != check || exit 0
    test "$mode" = install
    test ! -L /tmp/m60-stage
    test "$(stat -c '%F %a %u %g' /tmp/m60-stage)" = 'directory 700 0 0'
    test -f "$SRC" && test ! -L "$SRC" || exit 1
    test "$(stat -c '%u %g %h %s' "$SRC")" = '0 0 1 1929956'
    test "$(digest "$SRC")" = "$PATCH"
elif match "$BIN" "$PATCH" 1 && match "$BKP" "$STOCK" 1; then
    echo '100 ms workaround and original backup on disk.'
    test "$mode" != check || exit 0
    test "$mode" = restore
else
    echo 'Unexpected executable or backup. Nothing changed.' >&2
    exit 1
fi
staged=0
linked=0
finish(){
    code=$?
    trap - 0 1 2 15
    set +e
    if is_rw; then
        if test "$staged" = 1 && test -f "$TMP" && test ! -L "$TMP"; then /bin/rm -f "$TMP"; fi
        if test "$linked" = 1 && match "$BIN" "$STOCK" 2 && match "$BKP" "$STOCK" 2; then /bin/rm -f "$BKP"; fi
        /bin/sync
        /bin/mount -o remount,ro -t ext4 "$S" /system
    fi
    is_ro || { echo 'Check /system mount before proceeding.' >&2; exit 75; }
    echo 'System read-only.'
    exit "$code"
}
trap finish 0
trap 'exit 76' 1 2 15
/bin/mount -o remount,rw -t ext4 "$S" /system
is_rw
if test "$mode" = install; then
    missing "$TMP"
    staged=1
    (set -C; cat "$SRC" > "$TMP")
    chmod 755 "$TMP"
    match "$TMP" "$PATCH" 1
    ln "$BIN" "$BKP"
    linked=1
    match "$BKP" "$STOCK" 2
    match "$BIN" "$STOCK" 2
    /bin/sync
    mv "$TMP" "$BIN"
    staged=0
    match "$BIN" "$PATCH" 1
    match "$BKP" "$STOCK" 1
    echo 'Workaround installed and original verified.'
else
    mv "$BKP" "$BIN"
    match "$BIN" "$STOCK" 1
    missing "$BKP"
    echo 'Original restored.'
fi
