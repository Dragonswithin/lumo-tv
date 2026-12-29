#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# One-shot HTTPS source for the generated clip in the disposable M60 guest.
set -euo pipefail
umask 077
ulimit -c 0
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
info=false
if [[ ${2:-} == --playback-info ]]; then
    info=true
    set -- "$1" "${@:3}"
fi
repo=$(realpath -e -- "$here/../../..")
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
[[ ( $# == 1 || ( $# == 2 && ( $2 == --stall || $2 == --midpoint ) ) ) &&
   ( $1 == --host || $1 == --arm ) &&
   "$scratch" == /var/tmp/project-step.* && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
work=$(mktemp -d "$scratch/loop-build.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
export CARGO_HOME="$work/cargo" CARGO_TARGET_DIR="$work/target"
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2
# Never inherit a hold from a previous experiment.
unset LUMO_LAB_HTTPS_STALL
case ${2:-} in
    --stall) export LUMO_LAB_HTTPS_STALL=once ;;
    --midpoint) export LUMO_LAB_HTTPS_STALL=midpoint ;;
esac
export LUMO_FONTS="${LUMO_FONTS:-/usr/share/fonts/TTF}"
export LUMO_SOURCES="${LUMO_SOURCES:-$repo/sources}"
ln -s "$LUMO_SOURCES/vendor" vendor
mkdir cargo
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    'directory = "vendor"' >cargo/config.toml
# Borrow the existing TLS dependencies and lockfile in a throwaway copy.
# No changes to the Remote server or its normal build.
cp -R -- "$repo"/{phone,base,line,start,home,manager,net} .
mkdir -p m60/ui
cp "$repo/m60/ui/assets.py" m60/ui/
mkdir -p phone/src/bin
cp "$here/server.rs" phone/src/bin/web-fixture.rs
# Declare this feature in the disposable manifest only.
printf '\n[features]\nplayback-info = []\n' >>phone/Cargo.toml
args=(--quiet --offline --locked --manifest-path phone/Cargo.toml --bin web-fixture)
if $info; then
    args+=(--features playback-info)
    mkdir phone/src/bin/info
    cp "$here/info.rs" phone/src/bin/info/mod.rs
    cp "$here"/{profile,source}.json phone/src/bin/info/
fi
if [[ $1 == --host ]]; then
    rustfmt --edition 2024 --check "$here/server.rs"
    cargo clippy "${args[@]}" -- -D warnings
    cargo test "${args[@]}"
    exit
fi
target=armv7-unknown-linux-musleabihf
: "${CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS:?Select the private ARM musl SDK}"
[[ ! -e $scratch/loop-assets && ! -L $scratch/loop-assets ]] || exit 2
cargo build "${args[@]}" --release --target "$target"
mkdir assets
install -m755 "target/$target/release/web-fixture" assets/fixture
bash "$repo/web/gpu/tests/gst/cues.sh" "$work/assets/clip.mp4" >/dev/null
echo 'd7c8ec84780e2dbc6eed4698378438f1d061df88db41d9588ef21d4e54ab43d5  assets/clip.mp4' |
    sha256sum --check --strict --quiet
mv -T assets "$scratch/loop-assets"
echo 'Checked isolated ARM HTTPS helper and synthetic clip.'
