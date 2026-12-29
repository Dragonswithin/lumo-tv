#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Nothing in this test builds a release, opens a TV or uses a sound server.
set -euo pipefail
umask 077
ulimit -c 0
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../..")
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
[[ $scratch == /var/tmp/project-step.* && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
export PYTHONDONTWRITEBYTECODE=1
export LUMO_SOURCES="${LUMO_SOURCES:-$repo/sources}" LUMO_FONTS="${LUMO_FONTS:-/usr/share/fonts/TTF}"
export CARGO_HOME="$scratch/visit-cargo" CARGO_TARGET_DIR="$scratch/visit-target"
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3

clang -std=c11 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined \
    "$here/../runtime/test_range.c" -o "$scratch/ranges"
timeout 4 "$scratch/ranges"
gst=$(pkg-config --cflags --libs gstreamer-1.0)
# Only instantiate inactive bins from the playback and core plugins.
# shellcheck disable=SC2086
clang -std=gnu11 -DLUMO_LAB_STREAM -O2 -Wall -Wextra -Werror \
    -fsanitize=address,undefined -fno-sanitize-recover=all \
    "$here/loopback/test_stream.c" -o "$scratch/test-stream" $gst
G_DEBUG=fatal-warnings ASAN_OPTIONS=detect_leaks=1 timeout 7 "$scratch/test-stream" \
    "$(pkg-config --variable=pluginsdir gstreamer-1.0)"
python3 -BI "$here/mse/build.py" --check
node "$here/mse/test_buffer.js"
flags=$(pkg-config --cflags --libs glib-2.0)
for mode in player captions coalesced; do
    options=()
    if [[ $mode != player ]]; then options+=(-DLUMO_CAPTION_TEST); fi
    if [[ $mode == coalesced ]]; then options+=(-DLUMO_CAPTION_COALESCE); fi
    # shellcheck disable=SC2086
    clang -std=c11 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined \
        -fno-sanitize-recover=all "${options[@]}" "$here/../gpu/tests/gst/check-strips.c" \
        -o "$scratch/check-strips" $flags
    G_DEBUG=fatal-warnings timeout 7 "$scratch/check-strips"
done
# shellcheck disable=SC2086
clang -std=gnu11 -O2 -Wall -Wextra -Werror -Wno-unused-parameter \
    -fsanitize=address,undefined "$here/reader/test_feedback.c" -o "$scratch/replies" $flags
timeout 4 "$scratch/replies"
echo 'Checked keys, fragments, stale replies, blocked socket and final disconnect.'
python3 -BI "$here/reader/test.py" --mp4
python3 -BI "$here/sink/test.py" --mp4
python3 -BI "$here/sink/test_clock.py"
python3 -BI "$here/sink/test_clock.py" --lead 24
python3 -BI "$here/sink/test_clock.py" --reset-offset --lead 24
python3 -BI "$here/sink/test_clock.py" --fragmented --lead 24
python3 -BI "$here/sink/test_clock.py" --replay
python3 -BI "$here/sink/test_resume.py"

root=$scratch/audioguest
mkdir "$root" "$CARGO_HOME"
cd "$root"
ln -s "$LUMO_SOURCES/vendor" vendor
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    'directory = "vendor"' >"$CARGO_HOME/config.toml"
cp -R -- "$repo/start" "$repo/line" "$repo/base" .
mkdir -p home/src/settings
cp "$repo/home/src/settings/m60-d1.txt" home/src/settings/
inject=(python3 -BI "$here/visit/inject.py" "$root")
reject() {
    local reason=$1
    shift
    if "${inject[@]}" "$@" 2>expected-error; then
        echo "Accepted an unreviewed guest assembly" >&2
        exit 1
    fi
    grep -Fq -- "$reason" expected-error || { cat expected-error >&2; exit 1; }
    if [[ $reason == 'Unexpected guest source' ]]; then
        grep -Fq -- "for ${src##*/}" expected-error || { cat expected-error >&2; exit 1; }
    fi
    [[ ! -e base/src/media_visit && ! -e base/src/media/output.rs ]]
}
reject 'requires the silent primer' --sync-start --clock
reject 'requires the silent primer' --sync-start --prime
for src in base/src/{worker.rs,main.rs,screen.rs,web.rs,tv/hub/web.rs} line/src/{web.rs,web/motion.rs}; do
    mv "$src" original
    echo 'unknown build' >"$src"
    reject 'Unexpected guest source'
    mv original "$src"
done
mv base/src/worker.rs original
ln -s ../../original base/src/worker.rs
reject 'private regular copy'
unlink base/src/worker.rs
ln original base/src/worker.rs
reject 'private regular copy'
unlink base/src/worker.rs
mv original base/src/worker.rs
rustfmt --edition 2024 --check "$here/visit/mod.rs" "$here/visit/player.rs" "$here/base/web_queue.rs" "$here/base/output.rs"
cargo_flags=(--quiet --manifest-path base/Cargo.toml --locked --offline)
# Compile the real Web driver beside the synthetic worker only after
# the normal binary checks. No process can be launched by this test.
player_gate() {
    echo '#[cfg(test)] extern crate self as lumo_base;' >>base/src/lib.rs
    cat >>base/src/media.rs <<'RS'
#[cfg(test)]
use crate::worker::Job;
#[cfg(test)]
#[allow(dead_code)]
enum Event { Web(web::Event) }
#[cfg(test)]
#[allow(dead_code)]
#[path = "web.rs"]
mod web;
RS
    sed -i 's/, PROGRAM};/}; const PROGRAM: \&str = "";/' base/src/web.rs
    grep -Fq 'const PROGRAM: &str = "";' base/src/web.rs
    cp "$here/../gpu/tests/gst/planes/notice-tv.rs" base/src/tv/hub/
    sed -i '/^mod tests {/a\    include!("notice-tv.rs");' base/src/tv/hub/web.rs
    cat "$here/visit/player.rs" >>base/src/media_visit/tests.rs
    cargo test "${cargo_flags[@]}" --lib -- player_gate_after_release | tee player-result
    grep -Fq 'test result: ok. 1 passed; 0 failed;' player-result
}

for variant in baseline clock staged litefin-direct litefin; do
    echo "Checking $variant"
    options=()
    case $variant in
        clock) options=(--clock) ;;
        staged) options=(--clock --prime --sync-start) ;;
        litefin-direct) options=(--litefin) ;;
        litefin) options=(--clock --prime --sync-start --litefin) ;;
    esac
    "${inject[@]}" "${options[@]}"
    if [[ $variant != litefin-direct ]]; then
        cargo clippy "${cargo_flags[@]}" --lib --tests -- -D warnings
        cargo test "${cargo_flags[@]}" --lib -- media:: worker:: tv::hub::web::tests
        cargo test "${cargo_flags[@]}" --bin lumo-base -- web::
    fi
    if [[ $variant == litefin* ]]; then player_gate; fi
    if [[ $variant != litefin ]]; then
        rm -rf -- "$root/base"
        cp -R -- "$repo/base" .
        cp -- "$repo/line/src/cast/media.rs" line/src/cast/
    fi
done
