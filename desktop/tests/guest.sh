#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Opens a desktop image through lumo-desktop in one private, headless ARM guest.
#
#   python3 .../project_step.py bash desktop/tests/guest.sh IMAGE OUT [STEP...]
#
# IMAGE is a desktop.squashfs of the emulator repository. Its study/image-guest.sh starts the
# guest, holds it and ends it. It stops unless its own recipe builds the very same image, so
# LUMO_EMULATOR_REV can name the revision for an older one. LUMO_EMULATOR names the checkout. In the guest, `visit`
# stands in for Base: first the whole walk with a picture, then a crash of each part. STEP
# picks some of them: walk, helper, manager, monitor, program, base. Each
# step also looks for anything left behind. OUT gets the picture and the log. The guest has
# no network, no sound and no window, and its disk goes with the project step.
set -euo pipefail
umask 022
image=$(realpath -e -- "$1")
out=$(realpath -m -- "$2")
shift 2
steps=("$@")
((${#steps[@]})) || steps=(walk helper manager monitor program base)
root=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
emulator=$(realpath -e -- "${LUMO_EMULATOR:-$root/../lumo-tv-emulator-e6}")
cd "${TMPDIR:?}"
[[ $PWD == /var/tmp/project-step.* && -O . ]] || { echo 'Run it under project_step.py.' >&2; exit 2; }
mkdir -p "$out"
if [[ -n ${LUMO_EMULATOR_REV:-} ]]; then
    # A private copy with the neighbours that its scripts look for beside it.
    mkdir beside
    git clone --quiet --shared --no-checkout "$emulator" "beside/${emulator##*/}"
    git -C "beside/${emulator##*/}" checkout --quiet --detach "$LUMO_EMULATOR_REV"
    ln -s "$(realpath -e -- "$emulator/../lumo-tv-emulator-e5")" "$root" beside/
    emulator=$PWD/beside/${emulator##*/}
fi
bash "$root/desktop/build.sh" arm "$TMPDIR/desktop-arm"

bash "$emulator/study/image-guest.sh" "$image" hold > "$out/guest.log" 2>&1 &
guest=$!
trap 'touch release stop; wait "$guest" || :' EXIT
until grep -q '^holding the guest' "$out/guest.log"; do
    kill -0 "$guest" 2>/dev/null || { tail -20 "$out/guest.log" >&2; exit 1; }
    sleep 1
done
ask() { bash "$emulator/study/ask.sh" "$1"; }

read -r sum _ < <(sha256sum "$image")
for name in lumo-desktop visit; do
    ask "/data/busybox sh -c 'cat > /data/$name && /data/busybox chmod 755 /data/$name'" \
        < "desktop-arm/$name"
done
# The guest's unpacked copy of the desktop only takes the room that Home needs.
ask '/data/busybox sh -s' << GUEST
set -eu
b=/data/busybox
\$b rm -rf /data/desktop /data/browser-root
f=/data/lumo-extras/desktop
\$b mkdir -p \$f
\$b chmod 755 /data/lumo-extras
\$b chmod 700 \$f
\$b mv /data/desktop.squashfs \$f/$sum.squashfs
\$b chmod 644 \$f/$sum.squashfs
\$b printf 'interface 1\nbytes $(stat -c %s "$image")\nsha256 $sum\n' > \$f/installed
\$b chmod 644 \$f/installed
\$b df -m /data
\$b free -m
GUEST
failed=0
step() {
    echo "== $*"
    ask "/data/visit /data/lumo-desktop $* 2>&1" < /dev/null || { echo "FAILED: $*"; failed=1; }
}
{
    for part in "${steps[@]}"; do
        case $part in
            walk) step walk /data/picture.ppm ;;
            *) step crash "$part" ;;
        esac
    done
} | tee "$out/visit.log"
grep -q '^FAILED' "$out/visit.log" && failed=1
[[ " ${steps[*]} " != *' walk '* ]] ||
    ask '/data/busybox cat /data/picture.ppm' < /dev/null > "$out/picture.ppm" || failed=1
exit "$failed"
