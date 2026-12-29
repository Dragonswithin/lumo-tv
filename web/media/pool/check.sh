#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Host fixture only. No display, sound hardware, network or TV.
set -euo pipefail
umask 077
ulimit -c 0
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../../..")
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
[[ "$scratch" == /var/tmp/project-step.* && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
root="$scratch/audioguest"
[[ ! -e $root && ! -L $root ]] || exit 2
export CARGO_HOME="$scratch/pool-cargo" CARGO_TARGET_DIR="$scratch/pool-target"
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3 CARGO_PROFILE_TEST_DEBUG=0
export LUMO_FONTS="${LUMO_FONTS:-/usr/share/fonts/TTF}"
mkdir "$CARGO_HOME"
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    'directory = "vendor"' >"$CARGO_HOME/config.toml"
rustfmt --edition 2024 --check "$here"/*.rs
clang -std=c11 -pedantic -O2 -Wall -Wextra -Werror -fsanitize=address,undefined \
    "$here/test_receive.c" -o "$scratch/receive"
timeout 6 "$scratch/receive"

fresh() {
    mkdir -m700 "$root"
    cd "$root"
    ln -s -- "${LUMO_SOURCES:-$repo/sources}/vendor" vendor
    cp -R -- "$repo/base" "$repo/line" "$repo/start" .
    mkdir -p cast/src home/src/settings web/gpu/window
    cp "$repo/cast/src/frames.rs" cast/src/
    cp "$repo/home/src/settings/m60-d1.txt" home/src/settings/
    cp "$repo/web/gpu/"compositor.{c,h} web/gpu/
    cp "$repo/web/gpu/window/window.rs" web/gpu/window/
    python3 -BI "$repo/web/gpu/tests/gst/planes/patch.py" --movie-height "$@" "$root"
}
reject() {
    if python3 -BI "$here/prepare.py" --transport mapped "$root" 2>"$scratch/rejected"; then
        echo 'Unexpected acceptance of changed movie sources' >&2
        exit 1
    fi
    grep -Fq 'Unexpected guest source' "$scratch/rejected"
}
for mode in mapped socket; do
    if [[ $mode == mapped ]]; then
        fresh 720
    else
        fresh 1080 --litefin-seek
    fi
    for path in web/gpu/compositor.c web/gpu/compositor.h line/src/web/motion.rs \
                base/src/graphics/renderer.rs base/src/graphics/renderer/tests.rs; do
        cp "$path" "$scratch/original"
        printf '\n' >>"$path"
        reject
        mv "$scratch/original" "$path"
        [[ ! -e line/src/web/buffers.rs && ! -e web/gpu/receive.h ]] || exit 1
    done
    python3 -BI "$here/prepare.py" --transport "$mode" "$root"
    reject
    for crate in line base; do
        args=(--quiet --offline --locked --manifest-path "$crate/Cargo.toml")
        cargo clippy "${args[@]}" --lib --tests -- -D warnings
        cargo test "${args[@]}" --lib -- web::
    done
    cargo test "${args[@]}" --lib -- graphics::
    cargo test "${args[@]}" --bin lumo-base -- web::
    echo "Checked $mode and unchanged receipt ordering."
    cd "$scratch"
    rm -rf -- "$root"
done
