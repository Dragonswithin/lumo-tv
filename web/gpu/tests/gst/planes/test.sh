#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Host-only regression. Do all preparation and compilation in one fresh private step.
set -euo pipefail
umask 077
ulimit -c 0
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../../../../..")
scratch=$(realpath -e -- "$TMPDIR")
[[ "$scratch" == /var/tmp/project-step.* && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
root="$scratch/audioguest"
mkdir "$root"
trap 'rm -rf -- "$root"' EXIT
cd "$root"
cp -R -- "$repo/base" "$repo/start" "$repo/line" .
mkdir -p home/src/settings control cargo
cp -- "$repo/home/src/settings/m60-d1.txt" home/src/settings/
export CARGO_HOME="$root/cargo" CARGO_TARGET_DIR="$root/target" CARGO_BUILD_JOBS=3
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
export MOVIE_HEIGHT=1080
ln -s -- "$repo/sources/vendor" vendor
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    'directory = "vendor"' > "$CARGO_HOME/config.toml"
rustfmt --edition 2024 --check "$here"/*.rs
inject=(python3 -BI "$here/patch.py")
link=(python3 -BI "$here/../pcm/link.py" "$root")
if "${inject[@]}" --notice-damage "$root" 2>expected; then exit 1; fi
grep -q 'requires --movie-height' expected
for args in '--captions' '--movie-height 720 --captions --litefin-seek'; do
    read -ra options <<<"$args"
    if "${inject[@]}" "${options[@]}" "$root" 2>expected; then exit 1; fi
    grep -q -- '--captions requires --movie-height and excludes --litefin-seek' expected
done
for args in '--litefin-seek' '--litefin-seek --movie-height 720' '--movie-height 1080' \
            '--movie-height 1080 --captions'; do
    read -ra options <<<"$args"
    if "${inject[@]}" --page-gpu "${options[@]}" "$root" 2>expected; then exit 1; fi
    grep -Fq -- '--page-gpu requires --litefin-seek --movie-height 1080' expected
    [[ ! -e base/src/dual.rs && ! -e base/src/media_visit ]]
done

# Count the same operations in the control and the candidate. Keep all
# instrumentation out of the guest and compare complete displayed pixels
# against the expected composed picture inside the test.
notice_trace() {
    local paint=$1 mode=$2
    local frames rows pixels literals writes bytes f r p l w b
    local baseline="baseline-$MOVIE_HEIGHT-$paint"
    unlink display
    NOTICE_ART="$paint" cargo test "${flags[@]}" --lib -- native_notices_over_movie --nocapture >result 2>&1 ||
        { cat result; exit 1; }
    grep -Fq "test result: ok. 1 passed; 0 failed;" result
    read -r _ frames rows pixels literals writes bytes < <(grep '^notice-work ' result)
    echo "$MOVIE_HEIGHT $paint $mode exchanges=$frames rows=$rows pixels=$pixels literals=$literals writes=$writes bytes=$bytes"
    if [[ $mode == full ]]; then
        ((frames > 0 && rows == 1080 * frames && pixels == 1920 * rows && writes > 0 && bytes > 0))
        if [[ $paint == raw || $paint == span ]]; then ((literals > 0)); fi
        echo "$frames $rows $pixels $literals $writes $bytes" >"$baseline"
    else
        read -r f r p l w b <"$baseline"
        ((frames == f && rows < r && pixels < p && writes == w && bytes == b))
        ((literals < l || (l == 0 && literals == 0)))
    fi
}

reject() {
    if "$@" 2>expected; then
        echo "Unexpectedly accepted an incompatible source" >&2
        exit 1
    fi
    grep -Eq 'Unexpected guest source|private regular copy|Expected private|Oversize guest source' expected
    [[ ! -e base/src/dual.rs ]]
    cmp base/src/layer.rs "$repo/base/src/layer.rs"
}
reject "${inject[@]}" "$root"
"${link[@]}" --litefin-seek
reject "${inject[@]}" "$root"
unlink base/src/cue.rs
unlink base/src/media/guest.rs
cp -R "$repo/base/src" base/
"${link[@]}" --controls
reject "${inject[@]}" "$root/base"
reject "${inject[@]}" --litefin-seek "$root"
for file in graphics/renderer.rs frames.rs cue.rs media/guest.rs main.rs; do
    path="base/src/$file"
    mv "$path" saved
    ln -s "$root/saved" "$path"
    reject "${inject[@]}" "$root"
    unlink "$path"
    ln saved "$path"
    reject "${inject[@]}" "$root"
    unlink "$path"
    printf 'altered\n' > "$path"
    reject "${inject[@]}" "$root"
    truncate -s 131073 "$path"
    reject "${inject[@]}" "$root"
    mv saved "$path"
done
run_checks() {
    local checks=$1 extra=0 mode=full width=WIDTH
    shift
    "${inject[@]}" "$@" "$root"
    if [[ $* == *--page-gpu* ]]; then
        python3 -BI "$repo/web/media/pool/prepare.py" --transport mapped "$root"
    fi
    flags=(--quiet --locked --offline --manifest-path base/Cargo.toml)
    cargo clippy "${flags[@]}" --lib --bin lumo-base -- -D warnings
    if [[ $* == *--movie-height* && $checks == check-player.rs ]]; then
        cargo test "${flags[@]}" --bin lumo-base -- staged_movie | tee result
        grep -Fq "test result: ok. 1 passed; 0 failed;" result
    fi

    # Recompile only the private copy against regular-file test doubles.
    # The production driver, GPU, browser and device paths are never opened.
    cp "$here/mock.rs" base/src/mock.rs
    cat "$here/host.rs" "$here/$checks" >base/src/graphics/check.rs
    printf '\n#[cfg(test)] mod mock;\n' >>base/src/lib.rs
    printf '\n#[path = "check.rs"] mod planes;\n' >>base/src/graphics/tests.rs
    sed -i -e 's|use crate::driver::{Driver, Request};|use crate::mock::{Driver, Request};|' \
        -e "s|/dev/hidtv2dge|$root/display|" base/src/layer.rs
    sed -i -e "s|/tmp/lumo-dual|$root/control|g" -e "s/m.uid() == 0/m.uid() == $UID/g" \
        -e 's/use lumo_line::graphics::{self, Slot};/use lumo_line::graphics::Slot; use crate::mock as graphics;/' \
        base/src/dual.rs
    grep -q 'use crate::mock::{Driver, Request};' base/src/layer.rs
    grep -q 'use crate::mock as graphics;' base/src/dual.rs
    local -a tests=(graphics::tests::planes::) skip=()
    if [[ $checks == check-player.rs ]]; then
        if [[ $* == *--movie-height* ]]; then
            cp "$here/check-clock.rs" base/src/tv/hub/check-visit.rs
            tests+=(only_the_visible_movie_on_the_checked_signal_can_authorize_sound)
        else
            cp "$here/check-visit.rs" base/src/tv/hub/
            tests+=(planes_movie_serial_is_independent_of_controls)
        fi
        sed -i '/^mod tests {/a\    include!("check-visit.rs");' base/src/tv/hub/web.rs
    fi
    if [[ $* == *--movie-height* ]]; then
        cat "$here/check-window.rs" >>base/src/graphics/check.rs
        cat "$here/check-notices.rs" >>base/src/graphics/check.rs
        if [[ $* == *--notice-damage* ]]; then
            mode=damage
            width='clip.len()'
        fi
        cat "$here/notice-meter.rs" >>base/src/frames.rs
        sed -i -e "/^ *notices(y, /i\\            notice_meter::add([1, $width, 0, 0, 0]);" \
            -e '/^ *for (dest, \&p) in target.iter_mut()/i\            notice_meter::add([0, 0, target.len(), 0, 0]);' \
            -e '/^fn call(driver: /a\    notice_meter::add([0, 0, 0, 1, part.len() * 4]);' base/src/frames.rs
        cp "$here/notice-tv.rs" base/src/tv/hub/
        sed -i '/^mod tests {/a\    include!("notice-tv.rs");' base/src/tv/hub/web.rs
        # Supply a deterministic scene and the mock presenter to the real
        # Screen::show. Neither the view nor the frame filter is replaced.
        sed -i -E 's/^    (graphics: Graphics|scene: Scene|view: View),$/    pub(crate) \1,/' base/src/screen.rs
        skip=(--skip native_notices_over_movie)
        export MOVIE_APP=film-lab MOVIE_ART=card
        tests+=(isolated_calibration_pixels_detect_a_wrong_pitch)
        extra=1
        if [[ $checks == check-player.rs ]]; then
            export MOVIE_ART=strips
            if [[ $* == *--litefin-seek* ]]; then export MOVIE_APP=litefin; fi
            tests+=(staged_movie)
            extra=3
        fi
    fi
    export LUMO_M60_DUAL=isolated-guest
    if [[ $* == *--page-gpu* ]]; then
        # This walk owns the fake display and its recorded requests exclusively.
        cat "$here/check-pages.rs" >>base/src/graphics/check.rs
        sed -i -E 's/^    (layer: Layer|canvas: Canvas),$/    pub(crate) \1,/' base/src/screen.rs
        cargo test "${flags[@]}" --lib -- page_movie_page_handoff | tee result
        grep -Fq "test result: ok. 1 passed; 0 failed;" result
        return
    fi
    cargo test "${flags[@]}" --lib -- "${tests[@]}" "${skip[@]}" | tee result
    grep -Fq "test result: ok. $((${#tests[@]} + extra)) passed; 0 failed;" result
    if [[ $* == *--movie-height* ]]; then
        if [[ $checks == check-player.rs ]]; then
            for paint in flat raw span; do notice_trace "$paint" "$mode"; done
        else
            notice_trace card "$mode"
        fi
    fi
}

page_walk() {
    rm -r -- base line control
    rm -f -- display
    cp -R -- "$repo/base" "$repo/line" .
    mkdir -p control web/gpu/window
    cp "$repo/web/gpu/"compositor.{c,h} web/gpu/
    cp "$repo/web/gpu/window/window.rs" web/gpu/window/
    MOVIE_HEIGHT=1080 run_checks check-player.rs --litefin-seek --movie-height 1080 --notice-damage --page-gpu
}

if [[ ${1-} == --page-gpu ]]; then
    page_walk
    exit 0
fi

run_checks check.rs
# Keep the two variants exclusive. Reset the private source and fake display.
rm -r -- base line
unlink display
cp -R -- "$repo/base" "$repo/line" .
"${link[@]}" --litefin-seek
reject "${inject[@]}" "$root"
run_checks check-player.rs --litefin-seek

# A single window is dedicated to the movie. Compare like-for-like
# layouts with the normal 1080p menu in a separate pair of CPU slots.
for MOVIE_HEIGHT in 1080 720; do
    for fixture in card litefin captions; do
        check=check-player.rs
        if [[ $fixture == card ]]; then check=check.rs; fi
        for repaint in full damage; do
            rm -r -- base line control
            unlink display
            cp -R -- "$repo/base" "$repo/line" .
            mkdir -p control web/gpu/window
            cp "$repo/web/gpu/compositor.h" web/gpu/
            cp "$repo/web/gpu/window/window.rs" web/gpu/window/
            args=(--movie-height "$MOVIE_HEIGHT")
            if [[ $repaint == damage ]]; then args+=(--notice-damage); fi
            if [[ $fixture == litefin ]]; then args+=(--litefin-seek); fi
            if [[ $fixture == captions ]]; then args+=(--captions); fi
            for path in web/gpu/compositor.h web/gpu/window/window.rs base/src/graphics/renderer.rs; do
                mv "$path" saved
                ln -s "$root/saved" "$path"
                reject "${inject[@]}" "${args[@]}" "$root"
                unlink "$path"
                printf 'altered\n' > "$path"
                reject "${inject[@]}" "${args[@]}" "$root"
                mv saved "$path"
            done
            run_checks "$check" "${args[@]}"
            if [[ $MOVIE_HEIGHT == 720 ]]; then
                grep -Fq 'WIDTH = 1280, HEIGHT = 720' web/gpu/compositor.h
                grep -Fq 'const ROW: u32 = WIDTH * 4;' web/gpu/window/window.rs
            else
                cmp web/gpu/compositor.h "$repo/web/gpu/compositor.h"
                cmp web/gpu/window/window.rs "$repo/web/gpu/window/window.rs"
            fi
        done
    done
done
page_walk
