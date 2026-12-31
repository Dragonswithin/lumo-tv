#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build only. No remote connection, private key, boot change or installer.
set -euo pipefail
umask 077
ulimit -c 0
root=$(realpath "$(dirname "$0")/..")
out=$(realpath -m -- "${OUT:?Name a new private folder outside the checkout}")
[[ ! -e $out && ! -L $out && $out/ != "$root"/* ]] ||
    { echo "Use a new private release directory outside the checkout." >&2; exit 2; }
export TMPDIR
TMPDIR=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-web.XXXXXXXX")
publish=
cleanup() {
    rm -rf -- "$TMPDIR"
    if [[ -n $publish ]]; then rm -rf -- "$publish"; fi
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
export PYTHONDONTWRITEBYTECODE=1
export LC_ALL=C
case "${LUMO_WEB_GPU:-off}" in
    off) ;;
    window)
        [[ ${WEB_SCOPE:-} == runtime && ${HUB_BASE:-} == /* &&
           ${LUMO_GPU_DRIVER:-} == /* && -f $LUMO_GPU_DRIVER &&
           ${LUMO_GPU_LIB:-} == /* && -d $LUMO_GPU_LIB ]] ||
            { echo 'Window development builds need WEB_SCOPE=runtime and absolute HUB_BASE, LUMO_GPU_DRIVER and LUMO_GPU_LIB paths.' >&2; exit 2; } ;;
    *) echo 'LUMO_WEB_GPU must be off or window.' >&2; exit 2 ;;
esac
# Preserve the receiver in the verified release. Reject withdrawn kits
# before any downloads, then use those exact checked bytes for the build.
owner=${OWNER:-${XDG_DATA_HOME:-$HOME/.local/share}/lumo-tv/owner}
archive=${HUB_BASE:-$owner/release.tar}
[[ $archive == /* ]] || archive=$PWD/$archive
saved=$(realpath -e -- "$archive")
check_current() {
    local source marker
    for source in "$archive" "$saved"; do
        marker=$(dirname -- "$source")/SUPERSEDED
        [[ -f $source && ! -e $marker && ! -L $marker ]] ||
            { echo 'Use a current, verified release archive.' >&2; exit 2; }
    done
}
check_current
export HUB_BASE=$TMPDIR/baseline.tar
[[ $(stat -c %s -- "$saved") -le 67108864 ]] || { echo 'Oversized release.' >&2; exit 2; }
head -c 67108865 -- "$saved" > "$HUB_BASE"
python3 -BI "$root/start/release.py" "$HUB_BASE" >/dev/null
# A runtime build compiles only the controller. An initial installation
# also compiles Base and needs the matching worker sources.
scope=()
if [[ ${WEB_SCOPE:-all} == runtime ]]; then
    scope=(--runtime)
fi
# The private snapshot has no neighbors. Carry the original sidecar
# path forward and verify its contents against the embedded receipt.
beside=$(dirname -- "$saved")
if [[ ! -v LUMO_WEB_PREVIOUS_RECEIPT && -f $beside/engine.json && -f $beside/engine.bin ]]; then
    export LUMO_WEB_PREVIOUS_RECEIPT=$beside/engine.json
fi
python3 -BI "$root/web/baseline.py" "${scope[@]}" "$HUB_BASE"
if [[ -v LUMO_WPE_PLATFORM ]]; then
    python3 -BI "$root/web/wpe.py"
fi
if [[ -v LUMO_WEB_PREVIOUS_RECEIPT ]]; then
    [[ $LUMO_WEB_PREVIOUS_RECEIPT == /*/engine.json ]] ||
        { echo 'Use an absolute previous engine.json path.' >&2; exit 2; }
fi
cd "$TMPDIR"
python3 -B "$root/web/fetch.py"
bash "$root/web/platform.sh"
bash "$root/web/compile.sh"
python3 -B "$root/web/stage.py"
export WEB_RECEIPT=$PWD/engine.json
OUT=$PWD/support bash "$root/tools/base.sh" build-web-support
check_current
python3 -BI "$root/web/baseline.py" "${scope[@]}" "$HUB_BASE" "$PWD/support/release.tar"
python3 -B "$root/web/notices.py" support/notices
install -m600 "$root/web/dependencies.lock" support/
install -m600 "$root/web/movie/inputs.lock" support/films.lock
files=(engine.json engine.bin dependencies.lock films.lock release.tar release.txt components.json
       rollback/release.tar rollback/release.txt rollback/components.json)
for file in rollback/engine.json rollback/engine.bin; do
    if [[ -s support/$file ]]; then files+=("$file"); fi
done
if [[ ${LUMO_WEB_GPU:-off} == window ]]; then
    install -m600 "$root/tools/cast-media.lock" support/graphics-toolchain.lock
    files+=(graphics-toolchain.lock)
fi
if [[ -v LUMO_WPE_PLATFORM ]]; then
    # Build records stay on the host, outside both release.tar and engine.bin.
    recipe=web/gpu/tests/wpe-build
    for record in sources.lock arm.lock native.lock platform.sha256; do
        install -m600 "$root/$recipe/$record" "support/wpe-$record"
        files+=("wpe-$record")
    done
    (cd "$root" && sha256sum web/{dependencies.lock,fetch.py,movie/webkit.patch,movie/webkit-vision.patch} \
        "$recipe"/{arm.cmake,build.sh,configure.sh,environment.sh,prepare.py,stage.sh} \
        "$recipe"/webkit-{network,loopback,timers,layers,supply,filters,gradients,webgl}.patch) \
        >support/wpe-recipe.sha256
    files+=(wpe-recipe.sha256)
fi
(
    cd support
    sha256sum "${files[@]}" >SHA256SUMS
    sha256sum --strict --quiet --check SHA256SUMS
)
# Move a complete verified directory into place in a single rename.
mkdir -p -- "$(dirname -- "$out")"
publish=$(mktemp -d "$(dirname -- "$out")/.lumo-web.XXXXXXXX")
mkdir -m700 "$publish/rollback"
cp -r support/notices "$publish/"
for name in "${files[@]}" SHA256SUMS; do
    install -m600 "support/$name" "$publish/$name"
    cmp "support/$name" "$publish/$name"
done
python3 -BI "$root/start/release.py" "$publish/release.tar" --prepared "$publish/release.txt" >/dev/null
check_current
cmp -- "$saved" "$publish/rollback/release.tar"
mv -Tn -- "$publish" "$out"
[[ ! -e $publish ]] || { echo 'The release destination appeared during the build.' >&2; exit 2; }
publish=
echo "Verified private Hub release and removable Web Engine in $out"
