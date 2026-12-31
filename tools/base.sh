#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Checks the base of Lumo TV (line, start, first, base, net, phone and cast) and builds it for the TV.
# The Makefile calls it with one of its targets:
#
#   test-base           format, lints and tests of the seven crates on this computer
#   build-base          the programs for the TV into the folder OUT, and lumo-system.tar, which
#                       is all of Lumo's system in the form that start/src/lib.rs describes. It
#                       has the owner's login from home/fallback.
#                       install.sh from start/ beside them brings it onto a TV, and alone.sh makes
#                       it the only system there
#   fetch-cast-media, build-cast-media   the optional shared library for the receiver
#   build-cast-release  change only the three parts of the player in a saved release
#   build-player-release  PLAYER_WITH_BASE=phone includes Base and Phone Control
#   build-player-release  PLAYER_WITH_BASE=hub also includes the installed Hub program
#                       with Player, keeping the installed starter and updater
#   build-base-update   replace just lumo-base in an explicitly selected release
#                       LUMO_MENU_GPU=window selects the retained Settings panel, for comparisons.
#                       LUMO_AVC_TIMESTAMPS=1 includes private end-of-stream timing reports.
#                       Not for a release: Settings then do not come up from below
#   build-part-update   update base-hub, base-network, base-hub-network, base-phone-network,
#                       base-phone-updater, bluetooth, hub, network, phone or Web controller. The
#                       updater part includes lumo-update with lumo-start, which has its page
#   check-base-remote   the tests of Lumo Remote, the Android app, against lumo-phone
#   check-base-rights   whether lumo-phone gives up root and still keeps its files
#   test-hub, check-hub-* and build-hub*   the optional input and its local catalog
#                       See hub/README.md for the individual lab checks.
#   test-player         format, lints and tests of the optional player, see player/README.md
#
# The two Cast builds need a local copy of /lib. None contacts a TV.
# LUMO_SOURCES can name another folder than
# `sources` for what `make fetch` gets. LUMO_REMOTE can name another checkout of the app than
# the one beside this folder, and LUMO_REMOTE_REV another version of it. Everything in between
# is in a folder below /var/tmp that goes at the end, also after a failure.
set -euo pipefail
umask 077
ulimit -c 0
out=${OUT:+$(realpath -m -- "$OUT")}
cd "$(dirname "$0")/.."
root=$(pwd -P)
work=$(mktemp -d /var/tmp/lumo-base.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
export TMPDIR="$work" CARGO_TARGET_DIR="$work/target" PYTHONDONTWRITEBYTECODE=1
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
LUMO_SOURCES=$(realpath -m -- "${LUMO_SOURCES:-$root/sources}")
export LUMO_SOURCES
flags=(--quiet --locked)
if [[ -d $LUMO_SOURCES/vendor ]]; then
    flags+=(--offline)
    export CARGO_HOME="$work/cargo"
    mkdir "$CARGO_HOME"
    # Cargo looks for this folder beside its own.
    printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
        'directory = "vendor"' > "$CARGO_HOME/config.toml"
    ln -s "$LUMO_SOURCES/vendor" "$work/vendor"
fi

stop() {
    echo "$*" >&2
    exit 2
}

prepare_catalog() {
    cargo run "${flags[@]}" --manifest-path hub/Cargo.toml --example catalog -- \
        "$1" "$work/catalog"
    # The supervisor deliberately gives Hub its own user. The read-only
    # offers have to remain readable if the lab copies the folder intact.
    chmod 755 "$work/catalog"
    chmod 644 "$work/catalog"/*.lumo
}

release_reader() {
    cargo build "${flags[@]}" --manifest-path start/Cargo.toml --example check_release
    export RELEASE_READER="$CARGO_TARGET_DIR/debug/examples/check_release"
}

export_catalog() {
    [[ -n $out ]] || stop 'Name an output folder with OUT=FOLDER.'
    if [[ $out/ == "$root"/* ]] && ! git check-ignore --quiet -- "$out/catalog/offers.lumo"; then
        stop 'Name a folder outside the source tree or below build/.'
    fi
    mkdir -p "$out"
    # Never mix old packages with the reviewed set, or delete an owner's
    # files to make room. An exact repeat is fine.
    if [[ -L $out/catalog ]]; then
        stop 'The catalog output is a link.'
    elif [[ -e $out/catalog ]]; then
        [[ -d $out/catalog ]] && diff --no-dereference -qr "$work/catalog" "$out/catalog" ||
            stop 'That output already contains a different catalog. Use a fresh OUT folder.'
    fi
    install -m 755 -d "$out/catalog"
    install -m 644 -t "$out/catalog" "$work/catalog"/*.lumo
}

arm_kit() {
    cpu=armv7-unknown-linux-musleabihf
    read -r sum _ url < <(grep "rust-std-.*-$cpu" tools/sources.lock)
    kit=$LUMO_SOURCES/${url##*/}
    rust=$(cut -d- -f3 <<< "${url##*/}")
    [[ $(rustc --version) == "rustc $rust "* ]] ||
        stop "The programs for the TV need Rust $rust, and this is $(rustc --version)."
    [[ -d $LUMO_SOURCES/vendor && -f $kit ]] ||
        stop 'The locked crates or the locked toolchain are missing. Run make fetch first.'
    echo "$sum  $kit" | sha256sum --quiet --strict --check
}

case "${1:-}" in
    fetch-bluetooth)
        python3 -BI tools/sources.py "${BLUETOOTH_SOURCES:-$LUMO_SOURCES}" "$work" --bluetooth --fetch ;;
    fetch-base)
        python3 -BI tools/sources.py "$LUMO_SOURCES" "$work" --base --fetch ;;
    fetch-player-roots)
        python3 -BI tools/sources.py "$LUMO_SOURCES" "$work" --player --fetch
        python3 -BI tools/player_roots.py "${PLAYER_SOURCES:-$LUMO_SOURCES}" --fetch ;;
    fetch-player-navidrome)
        python3 -BI tools/sources.py "$LUMO_SOURCES" "$work" --navidrome --fetch ;;
    check-player-navidrome)
        python3 -BI tools/sources.py "$LUMO_SOURCES" "$work" --navidrome
        cargo build "${flags[@]}" --manifest-path player/Cargo.toml --example delivery --example server
        bash tools/navidrome.sh "$work" "$LUMO_SOURCES" ;;
    check-player-immich)
        cargo build "${flags[@]}" --manifest-path player/Cargo.toml --example delivery
        python3 -sB lab/immich.py "$work" "$work/target/debug/examples/delivery" ;;
    check-player-files)
        cargo test "${flags[@]}" --manifest-path player/Cargo.toml --test files -- --ignored --nocapture ;;
    check-player-server|check-player-mp4|check-player-versions|check-player-vp9|check-player-uhd|check-player-conversion|check-player-portrait|check-player-discovery|check-player-service|check-player-change|check-player-interruption|check-player-seek|check-player-access|check-player-hub|check-player-captions|check-player-library|check-player-music|check-player-books|check-player-pictures)
        python3 -B tools/sources.py "$LUMO_SOURCES" "$work" --jellyfin
        if [[ $1 == check-player-hub && ${PLAYER_HUB:-} == litefin ]]; then
            # Host-only test trust store inside the isolated namespace.
            export LUMO_PLAYER_ROOTS=/work/lab.pem
        fi
        if [[ $1 =~ ^check-player-(discovery|service|change|interruption|seek|access|hub|captions)$ ]]; then
            cargo build "${flags[@]}" --manifest-path player/Cargo.toml --bin lumo-player
        else
            cargo build "${flags[@]}" --manifest-path player/Cargo.toml --example delivery
        fi
        if [[ $1 == check-player-hub || $1 == check-player-captions ]]; then
            cargo build "${flags[@]}" --manifest-path hub/Cargo.toml --bin lumo-hub
            cargo test "${flags[@]}" --manifest-path base/Cargo.toml --bin lumo-base \
                --no-run --message-format=json-render-diagnostics > "$work/base.json"
            python3 -BI - "$work/base.json" "$work/base-test" <<'PY'
import json, os, sys
with open(sys.argv[1]) as lines:
    binary, = (m["executable"] for m in map(json.loads, lines)
               if m["reason"] == "compiler-artifact" and m["target"]["name"] == "lumo-base"
               and m["profile"]["test"] and m["executable"])
os.link(binary, sys.argv[2])
PY
        fi
        bash tools/jellyfin.sh "$work" "$LUMO_SOURCES" player "${1#check-player-}" ;;
    test-hub|test-web|test-player)
        if [[ $1 == test-web ]]; then
            python3 -B web/test_pack.py
            node --check web/runtime/login.js
            node web/runtime/test_login.js
            node --check web/runtime/navigation.js
            node web/runtime/test_navigation.js
            node web/runtime/test_keyboard.js
            node --check web/runtime/motion.js
            node web/runtime/test_motion.js
            node web/gpu/tests/litefin/observer.mjs
            node --check web/gpu/tests/gst/controls.js
            bash -n web/gpu/tests/gst/trial.sh
            cc -std=c11 -Wall -Wextra -Werror web/runtime/test_remote.c -o "$work/remote"
            "$work/remote"
            cc -std=c11 -Wall -Wextra -Werror web/runtime/test_region.c -o "$work/region"
            "$work/region"
            cc -std=c11 -Wall -Wextra -Werror web/runtime/test_range.c -o "$work/range"
            "$work/range"
            cc -std=gnu11 -Wall -Wextra -Werror web/runtime/test_filter.c -o "$work/filter" -lseccomp
            "$work/filter"
            cc -std=gnu11 -Wall -Wextra -Werror web/runtime/test_films.c -o "$work/films"
            "$work/films"
            cc -std=gnu11 -Wall -Wextra -Werror web/runtime/test_zone.c -o "$work/zone"
            "$work/zone"
            cc -std=gnu11 -Wall -Wextra -Werror web/runtime/test_service.c -o "$work/service"
            "$work/service"
            cc -std=gnu11 -Wall -Wextra -Werror web/runtime/test_random.c -o "$work/random"
            "$work/random"
            node --check web/tv/covers.js
            node web/tv/tests/test_covers.js
            node --check web/tv/immich-login.js
            node --check web/tv/litefin.js
            node web/tv/tests/test_litefin.js
            node web/tv/tests/test_avc_limits.js
            bash -n web/build.sh
            bash -n web/compile.sh
            bash -n web/platform.sh
        fi
        manifest=(--manifest-path "${1#test-}/Cargo.toml")
        cargo fmt "${manifest[@]}" --check
        cargo clippy "${flags[@]}" "${manifest[@]}" --all-targets -- -D warnings
        cargo test "${flags[@]}" "${manifest[@]}" ;;
    check-player-release)
        release_reader
        bash player/tests/with_base.sh "$work/with-base"
        bash player/tests/release.sh "$work" ;;
    check-desktop-release)
        release_reader
        bash desktop/tests/release.sh "$work/desktop" ;;
    check-hub-release)
        prepare_catalog hub/catalog
        release_reader
        bash start/tests/forward.sh "$work/forward"
        bash hub/tests/release.sh "$work" ;;
    build-hub-catalog)
        prepare_catalog "${HUB_CATALOG:-hub/catalog}"
        export_catalog ;;
    check-hub-rights)
        prepare_catalog hub/catalog
        cargo build "${flags[@]}" --manifest-path hub/Cargo.toml --bin lumo-hub
        cargo build "${flags[@]}" --manifest-path line/Cargo.toml --example ask
        bash hub/tests/rights.sh "$CARGO_TARGET_DIR/debug/lumo-hub" \
            "$CARGO_TARGET_DIR/debug/examples/ask" "$work/catalog" ;;
    build-player-inspector)
        [[ -n $out && $out/ != "$root"/* ]] || stop 'Choose an output folder outside the checkout.'
        cargo build "${flags[@]}" --manifest-path player/Cargo.toml --example inspector --release
        install -D -m 755 "$CARGO_TARGET_DIR/release/examples/inspector" "$out/lumo-player-mcp" ;;
    build-web-inspector)
        [[ -n $out && $out/ != "$root"/* ]] || stop 'Choose an output folder outside the checkout.'
        unset LUMO_WEB_RECEIPT
        cargo build "${flags[@]}" --release --manifest-path web/Cargo.toml
        install -Dm 755 "$CARGO_TARGET_DIR/release/lumo-web" "$out/lumo-web-mcp"
        "$out/lumo-web-mcp" version ;;
    build-hub-inspector)
        [[ -n $out ]] || stop 'Name an output folder: make build-hub-inspector OUT=FOLDER'
        if [[ $out/ == "$root"/* ]] && ! git check-ignore --quiet -- "$out/lumo-hub-mcp"; then
            stop 'Name a folder outside the source tree or below build/.'
        fi
        cargo build "${flags[@]}" --manifest-path hub/Cargo.toml --example inspector --release
        install -D -m 755 "$CARGO_TARGET_DIR/release/examples/inspector" "$out/lumo-hub-mcp" ;;
    check-hub-arm|build-hub)
        arm_kit
        if [[ $1 == build-hub ]]; then
            prepare_catalog "${HUB_CATALOG:-hub/catalog}"
        fi
        mkdir "$work/arm"
        bsdtar -xf "$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot $work/arm \
            -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 \
            -C target-feature=+crt-static --remap-path-prefix=$root=/lumo --remap-path-prefix=$work=/build"
        flags+=(--manifest-path hub/Cargo.toml --release)
        cargo build "${flags[@]}" --target "$cpu" --bin lumo-hub
        arm=$CARGO_TARGET_DIR/$cpu/release
        readelf -lWd "$arm/lumo-hub" > "$work/elf"
        ! grep -Eq 'INTERP|NEEDED' "$work/elf" || stop 'Hub needs a shared library.'
        stat -c '%9s  %n' "$arm/lumo-hub"
        if [[ $1 == build-hub ]]; then
            [[ -n $out ]] || stop 'Name an output folder: make build-hub OUT=FOLDER'
            if [[ $out/ == "$root"/* ]] && ! git check-ignore --quiet -- "$out/lumo-hub"; then
                stop 'Name a folder outside the source tree or below build/.'
            fi
            export_catalog
            install -m 755 "$arm/lumo-hub" "$out/lumo-hub"
            exit 0
        fi
        runner=$(command -v qemu-arm-static || command -v qemu-arm)
        cargo build "${flags[@]}" --example review
        cargo build "${flags[@]}" --target "$cpu" --example review
        "$CARGO_TARGET_DIR/release/examples/review" "$work/native"
        "$runner" "$arm/examples/review" "$work/tv"
        diff -qr "$work/native" "$work/tv"
        echo 'Host and ARMv7 frames match pixel for pixel.' ;;
    fetch-cast-media)
        python3 -Bs tools/sources.py "$LUMO_SOURCES" "$work" --cast-media --fetch ;;
    build-cast-media)
        [[ -n $out && -d ${CAST_LIB:-} ]] ||
            stop 'Name an output folder with OUT and a private copy of the locked /lib with CAST_LIB.'
        if [[ $out/ == "$root"/* ]] && ! git check-ignore --quiet -- "$out/libcast_lumo.so"; then
            stop 'Name a folder outside the source tree or below build/.'
        fi
        cpu=armv7-unknown-linux-gnueabihf
        read -r sum _ url < tools/cast-media.lock
        kit=$LUMO_SOURCES/${url##*/}
        rust=$(cut -d- -f3 <<< "${url##*/}")
        [[ $(rustc --version) == "rustc $rust "* ]] ||
            stop "The receiver library needs Rust $rust, and this is $(rustc --version)."
        [[ -d $LUMO_SOURCES/vendor && -f $kit ]] ||
            stop 'Run make fetch and make fetch-cast-media for the locked sources.'
        echo "$sum  $kit" | sha256sum --quiet --strict --check
        # Only the link editor needs this view of /lib. The output contains
        # Lumo's shared library alone, with dependencies under their own SONAMEs.
        lib=$(realpath -e -- "$CAST_LIB")
        mkdir "$work"/{arm,link}
        for so in c.so.6 c++abi.so.1 dl.so.2 gcc_s.so.1 m.so.6 pthread.so.0 rt.so.1 util.so.1; do
            [[ -f $lib/lib$so ]] || stop "Missing lib$so in CAST_LIB."
            ln -s "$lib/lib$so" "$work/link/lib${so%.*}"
        done
        bsdtar -xf "$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
        # A path remap alone keeps paths out of strings, but moving a checkout
        # still changes the order of some ARM functions. Use the same view
        # of source and dependencies across checkouts as for the base.
        rm "$work/vendor"
        mkdir "$work"/{source,vendor}
        unshare --user --map-root-user --mount bash -euo pipefail -s \
            "$root" "$LUMO_SOURCES/vendor" "$work" "$cpu" "${flags[@]}" <<'VIEW'
mount --bind "$1" "$3/source"
mount --bind "$2" "$3/vendor"
mount --rbind "$3" /mnt
cd /mnt/source
export CARGO_HOME=/mnt/cargo TMPDIR=/mnt
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot /mnt/arm \
    -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 \
    -L native=/mnt/link -C link-arg=-lc++abi"
for copy in one two; do
    CARGO_TARGET_DIR=/mnt/$copy cargo build "${@:5}" --release --target "$4" \
        --lib --manifest-path cast/Cargo.toml
done
VIEW
        name=$cpu/release/libcast_media.so
        cmp "$work/one/$name" "$work/two/$name" || stop 'The two receiver libraries differ.'
        readelf -dW "$work/one/$name" > "$work/dynamic"
        if grep -Eq 'RPATH|RUNPATH|NEEDED.*\[.*/' "$work/dynamic"; then
            stop 'A dependency has a build-time path.'
        fi
        if [[ -e $out/libcast_lumo.so || -L $out/libcast_lumo.so ]]; then
            [[ -f $out/libcast_lumo.so && ! -L $out/libcast_lumo.so ]] &&
                cmp "$out/libcast_lumo.so" "$work/one/$name" ||
                stop 'A different library is already there. Use a fresh OUT folder.'
        else
            install -D -m 644 "$work/one/$name" "$out/libcast_lumo.so"
        fi
        echo 'The two builds of libcast_lumo.so match.' ;;
    check-line-users)
        # Shared enum or message changes can leave test-only matches
        # incomplete. Reuse one build directory without running the suites.
        for manifest in */Cargo.toml; do
            grep -qE '^[[:space:]]*lumo-line[[:space:]]*=' "$manifest" || continue
            echo "== ${manifest%/*}"
            cargo test "${flags[@]}" --manifest-path "$manifest" --no-run
        done ;;
    test-cast-player)
        cargo fmt --manifest-path cast/Cargo.toml --check
        cc -std=gnu11 -O2 -Wall -Wextra -Werror cast/tests/reader.c -o "$work/reader"
        "$work/reader"
        cc -std=gnu11 -O2 -Wall -Wextra -Werror -DLUMO_OFFSCREEN cast/tests/page.c \
            web/gpu/surface.c web/gpu/offscreen.c -lGLESv2 -lEGL -o "$work/check-page"
        EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=2 \
            MESA_SHADER_CACHE_DISABLE=true XDG_CACHE_HOME="$work" "$work/check-page"
        for renderer in software-video gpu-video; do
            echo "== Cast $renderer"
            manifest=(--manifest-path cast/Cargo.toml --features "$renderer")
            cargo clippy "${flags[@]}" "${manifest[@]}" --all-targets -- -D warnings
            cargo test "${flags[@]}" "${manifest[@]}"
        done
        # The same library in the shape of the streaming apps' browser.
        cargo clippy "${flags[@]}" --manifest-path streaming/media/Cargo.toml --all-targets -- -D warnings
        cargo test "${flags[@]}" --manifest-path streaming/media/Cargo.toml
        # And what stands in for the maker's libraries in the TV's YouTube and Netflix programs.
        cargo clippy "${flags[@]}" --manifest-path streaming/programs/Cargo.toml --all-targets -- -D warnings
        cargo test "${flags[@]}" --manifest-path streaming/programs/Cargo.toml
        cargo test "${flags[@]}" --manifest-path line/Cargo.toml cast::media
        cargo test "${flags[@]}" --manifest-path base/Cargo.toml --lib media:: ;;
    test-base)
        for crate in line start first base net phone cast; do
            echo "== $crate"
            manifest=(--manifest-path "$crate/Cargo.toml")
            cargo fmt "${manifest[@]}" --check
            cargo clippy "${flags[@]}" "${manifest[@]}" --all-targets -- -D warnings
            cargo test "${flags[@]}" "${manifest[@]}"
        done
        # The first pairing over Bluetooth, which no release has.
        for crate in base phone; do
            manifest=(--manifest-path "$crate/Cargo.toml" --features bluetooth-setup)
            cargo clippy "${flags[@]}" "${manifest[@]}" --all-targets -- -D warnings
            cargo test "${flags[@]}" "${manifest[@]}" --lib setup
        done
        python3 -BI tools/test_unreleased.py
        [[ -f $LUMO_SOURCES/$(grep -o 'tzdata.*' tools/sources.lock) ]] ||
            echo 'The time zones were not compared. make fetch gets the database for that.' ;;
    build-player|check-player-arm|build-player-release|build-base|build-base-update|build-part-update|build-hub-release|build-web-support|build-cast-release)
        if [[ $1 == check-player-arm ]]; then out=$work/test; fi
        [[ -n $out ]] || stop "Name a folder for the programs: make $1 OUT=FOLDER"
        case ${LUMO_AVC_TIMESTAMPS:-0} in
            0) ;;
            1)
                [[ $1 == build-base-update ]] || stop 'AVC measurements require a Base-only update.' ;;
            *) stop 'LUMO_AVC_TIMESTAMPS must be 0 or 1.' ;;
        esac
        case ${LUMO_MENU_GPU:-off} in
            off) ;;
            window)
                [[ $1 == build-base-update || $1 == build-web-support ]] ||
                    stop 'Choose a Base or Web support update to measure the Settings renderer.' ;;
            *) stop 'LUMO_MENU_GPU must be off or window.' ;;
        esac
        if [[ $out/ == "$root"/* ]] && ! git check-ignore --quiet -- "$out/lumo-base"; then
            stop "Git would see the programs in $out. Name a folder outside the repository."
        fi
        if [[ $1 != build-player-release || ${PLAYER_ACTION:-add} != remove ]]; then arm_kit; fi
        unset LUMO_WEB_RECEIPT
        unset LUMO_PLAYER_ROOTS
        if [[ $1 == build-player || $1 == check-player-arm || $1 == build-player-release ]]; then
            [[ ! -e $out && ! -L $out ]] || stop 'Choose a new Player output directory.'
            if [[ $1 != build-player-release || ${PLAYER_ACTION:-add} != remove ]]; then
                python3 -BI tools/player_roots.py "${PLAYER_SOURCES:-$LUMO_SOURCES}"
                export LUMO_PLAYER_ROOTS=/mnt/ca-bundle.crt
                crates=(player)
                programs=(lumo-player)
            fi
        fi
        if [[ $1 != build-base && $1 != build-player && $1 != check-player-arm ]]; then
            owner=${OWNER:-${XDG_DATA_HOME:-$HOME/.local/share}/lumo-tv/owner}
            saved=${HUB_BASE:-$owner/release.tar}
            [[ -s $saved && -f $owner/parts/complete ]] ||
                stop 'This build needs the saved release and parts of a Lumo-only TV.'
            [[ ! -e $out ]] || stop 'Use a new private folder for the release.'
            release_reader
            if [[ $1 == build-player-release ]]; then
                [[ -n ${HUB_BASE:-} ]] || stop 'Name the installed release archive with HUB_BASE.'
                variant=--player-${PLAYER_ACTION:-add}
                case ${PLAYER_WITH_BASE:-0} in
                    0) ;;
                    1|only|phone|hub)
                        [[ $variant == --player-add || $variant == --player-update ]] ||
                            stop 'Including Base requires PLAYER_ACTION=add or update.'
                        variant+=-with-base
                        crates+=(base)
                        programs+=(lumo-base)
                        if [[ $PLAYER_WITH_BASE == only ]]; then
                            variant+=-only
                        elif [[ $PLAYER_WITH_BASE == phone || $PLAYER_WITH_BASE == hub ]]; then
                            variant+=-$PLAYER_WITH_BASE
                            crates+=(phone)
                            programs+=(lumo-phone)
                            if [[ $PLAYER_WITH_BASE == hub ]]; then
                                crates+=(hub)
                                programs+=(lumo-hub)
                            fi
                        else
                            crates+=(start first)
                            programs+=(lumo-start lumo-update)
                        fi ;;
                    *) stop 'Choose 0, only, phone, hub or 1 for PLAYER_WITH_BASE.' ;;
                esac
                case ${PLAYER_ACTION:-add} in
                    add|update) ;;
                    remove)
                        bash tools/hub-release.sh "$saved" "$owner/parts" - - "$out" "$variant"
                        exit 0 ;;
                    *) stop 'PLAYER_ACTION must be add, update or remove.' ;;
                esac
            elif [[ $1 == build-base-update ]]; then
                [[ -n ${HUB_BASE:-} ]] || stop 'Name the installed release archive with HUB_BASE.'
                crates=(base)
                programs=(lumo-base)
                variant=--base
            elif [[ $1 == build-part-update ]]; then
                [[ -n ${HUB_BASE:-} ]] || stop 'Name the installed release archive with HUB_BASE.'
                variant=--${PART:-}
                case ${PART:-} in
                    # --hub also installs the catalog, Base, Phone and starter.
                    base-hub) crates=(base hub) programs=(lumo-base lumo-hub) ;;
                    base-network) crates=(base net) programs=(lumo-base lumo-net) ;;
                    base-hub-network) crates=(base hub net) programs=(lumo-base lumo-hub lumo-net) ;;
                    # With BLUETOOTH_ACTION=update, all that phones reach. The starter stays as installed.
                    base-phone-network) crates=(base phone net) programs=(lumo-base lumo-phone lumo-net) ;;
                    base-phone-updater)
                        # The standby restart check is a contract between
                        # Base, the startup program and the USB updater.
                        crates=(base phone start first)
                        programs=(lumo-base lumo-phone lumo-start lumo-update) ;;
                    bluetooth|desktop) crates=() programs=() ;;
                    hub) crates=(hub) programs=(lumo-hub) variant=--hub-program ;;
                    network) crates=(net) programs=(lumo-net) ;;
                    phone) crates=(phone) programs=(lumo-phone) ;;
                    updater) crates=(start first) programs=(lumo-start lumo-update) ;;
                    web)
                        # Reuse the current engine, without building or moving a runtime.
                        variant=--web-controller
                        crates=(web)
                        programs=(lumo-web)
                        python3 -BI web/baseline.py "$saved" --controller-files "$work"
                        unset LUMO_WEB_PREVIOUS_RECEIPT
                        export LUMO_WEB_RECEIPT=/mnt/engine.json
                        export LUMO_WEB_RETURN_RECEIPT=/mnt/return-engine.json ;;
                    *) stop 'Unknown PART for build-part-update.' ;;
                esac
                case ${BLUETOOTH_ACTION:-keep} in
                    keep) [[ $variant != --bluetooth ]] || stop 'Choose BLUETOOTH_ACTION=add, update or remove.' ;;
                    add|update)
                        [[ $variant == --bluetooth || $variant == --base-hub-network || $variant == --base-phone-network || $variant == --base-phone-updater ]] ||
                            stop 'Choose PART=bluetooth, base-hub-network, base-phone-network or base-phone-updater.'
                        export BLUETOOTH_ACTION
                        bt=$(realpath -e -- "${BLUETOOTH_SOURCES:-$LUMO_SOURCES}")
                        python3 -BI tools/sources.py "$bt" "$work" --bluetooth
                        python3 -BI bluetooth/prepare.py "$bt/vendor" "$work/le-vendor"
                        crates+=(bluetooth)
                        programs+=(lumo-bluetooth) ;;
                    remove)
                        [[ $variant == --bluetooth ]] || stop 'Remove Bluetooth with PART=bluetooth.' ;;
                    *) stop 'Unknown BLUETOOTH_ACTION.' ;;
                esac
            elif [[ $1 == build-cast-release ]]; then
                [[ -n ${HUB_BASE:-} ]] || stop 'Name the installed release archive with HUB_BASE.'
                OUT="$work/media" bash tools/base.sh build-cast-media
                case ${CAST_SCOPE:-all} in
                    all)
                        crates=(base cast)
                        programs=(lumo-base lumo-cast)
                        variant=--cast ;;
                    receiver|library|launcher)
                        # Compare both products and the decoder notice in both
                        # builds before choosing the files to replace.
                        crates=(cast)
                        programs=(lumo-cast)
                        variant=--cast-$CAST_SCOPE ;;
                    *) stop 'CAST_SCOPE must be all, receiver, library or launcher.' ;;
                esac
            elif [[ $1 == build-web-support && ${WEB_SCOPE:-all} == runtime ]]; then
                [[ -n ${HUB_BASE:-} ]] || stop 'Name the installed Hub and Web archive with HUB_BASE.'
                # A runtime update preserves the already matched Base and Cast worker.
                crates=()
                programs=()
                variant=--web
            else
                if [[ $1 == build-web-support && ${WEB_SCOPE:-all} != all ]]; then
                    stop 'WEB_SCOPE must be all or runtime.'
                fi
                prepare_catalog "${HUB_CATALOG:-hub/catalog}"
                crates=(start base phone hub)
                programs=(lumo-base lumo-phone lumo-start lumo-hub)
                variant=--hub
            fi
            case ${DESKTOP_ACTION:-keep} in
                keep) [[ $variant != --desktop ]] || stop 'Choose DESKTOP_ACTION=add, update or remove.' ;;
                add|update|remove)
                    [[ $1 == build-base-update || $1 == build-part-update ]] ||
                        stop 'DESKTOP_ACTION goes with build-base-update or build-part-update.'
                    export DESKTOP_ACTION
                    if [[ $DESKTOP_ACTION != remove ]]; then
                        crates+=(desktop)
                        programs+=(lumo-desktop)
                    fi ;;
                *) stop 'Unknown DESKTOP_ACTION.' ;;
            esac
            if [[ $1 == build-web-support ]]; then
                : "${WEB_RECEIPT:?missing web payload receipt}"
                [[ $WEB_RECEIPT == /*/engine.json ]] || stop 'Use an absolute path to engine.json.'
                web_scope=()
                if [[ $variant == --web ]]; then web_scope=(--runtime); fi
                export WEB_OLD_FOLDER='' WEB_NEW_FOLDER
                WEB_NEW_FOLDER=$(dirname -- "$WEB_RECEIPT")
                old_receipt=$(python3 -BI web/baseline.py "$saved" "${web_scope[@]}" \
                    --prepare "$WEB_NEW_FOLDER" --save-return "$work/return-engine.json")
                export LUMO_WEB_RETURN_RECEIPT=/mnt/return-engine.json
                unset LUMO_WEB_PREVIOUS_RECEIPT
                if [[ -n $old_receipt ]]; then
                    WEB_OLD_FOLDER=$(dirname -- "$old_receipt")
                    if ! cmp -s "$old_receipt" "$WEB_RECEIPT"; then
                        export LUMO_WEB_PREVIOUS_RECEIPT=$old_receipt
                    fi
                fi
                cp -- "$WEB_RECEIPT" "$work/engine.json"
                export LUMO_WEB_RECEIPT=/mnt/engine.json
                if [[ -n ${LUMO_WEB_PREVIOUS_RECEIPT:-} ]]; then
                    cp -- "$LUMO_WEB_PREVIOUS_RECEIPT" "$work/previous-engine.json"
                    export LUMO_WEB_PREVIOUS_RECEIPT=/mnt/previous-engine.json
                fi
                crates+=(web)
                programs+=(lumo-web)
                [[ $variant == --web ]] || variant=--hub-web
            fi
        elif [[ $1 == build-base ]]; then
            while read -r sum _ url; do
                [[ -f $LUMO_SOURCES/${url##*/} ]] ||
                    stop "${url##*/} for the owner's login is missing. Run make fetch-home-fallback first."
                echo "$sum  $LUMO_SOURCES/${url##*/}" | sha256sum --quiet --strict --check
            done < tools/fallback.lock
            if [[ -v LUMO_RELEASE_PUBLIC_KEY || -v LUMO_RELEASE_NUMBER ]]; then
                # Use the exact three faces for a signed release even if
                # fontconfig or LUMO_FONTS selects another local version.
                python3 -BI tools/sources.py "$LUMO_SOURCES" "$work" --base
                read -r _ _ url < tools/base-fonts.lock
                mkdir "$work/fonts"
                bsdtar -xf "$LUMO_SOURCES/${url##*/}" -C "$work/fonts" --strip-components=4 \
                    usr/share/fonts/TTF/DejaVuSans{,-Bold,Mono-Bold}.ttf
                bsdtar -xOf "$LUMO_SOURCES/${url##*/}" usr/share/licenses/ttf-dejavu/LICENSE > "$work/DejaVu-LICENSE"
                export LUMO_FONTS=/mnt/fonts
            fi
            mkdir -p -- "$out"
            crates=(start first base net phone cast)
            programs=(lumo-base lumo-net lumo-phone lumo-cast lumo-start lumo-first lumo-update lumo-fallback lumo-hostkey)
        fi
        # Cargo mixes the folders of the source into a program. So this build has a view of its
        # own, with everything that it needs in /mnt. The same source gives the same programs
        # in every checkout, and no name of a folder of this computer gets into them.
        rm "$work/vendor"
        mkdir "$work"/{arm,source,vendor}
        bsdtar -xf "$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot /mnt/arm \
            -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 \
            -C target-feature=+crt-static"
        # The crate ring brings some C for its arithmetic. It needs no C library.
        export CC_armv7_unknown_linux_musleabihf=clang AR_armv7_unknown_linux_musleabihf=llvm-ar
        export CFLAGS_armv7_unknown_linux_musleabihf="-ffreestanding -nostdlibinc"
        for copy in one two; do
            unshare --user --map-root-user --mount bash -euo pipefail -s \
                "$root" "$LUMO_SOURCES/vendor" "$work" "$copy" "$cpu" "${crates[*]}" "${flags[@]}" <<'VIEW'
mount --bind "$1" "$3/source"
mount --bind "$2" "$3/vendor"
mount --rbind "$3" /mnt
cd /mnt/source
export CARGO_HOME=/mnt/cargo CARGO_TARGET_DIR=/mnt/$4 TMPDIR=/mnt
for crate in $6; do
    features=()
    if [[ $crate == bluetooth ]]; then
        features=(--config 'source.vendor.directory="/mnt/le-vendor"')
    fi
    if [[ $crate == desktop ]]; then
        # Without the helper, which belongs to the image and needs a shared library.
        features=(--no-default-features --features install)
    fi
    if [[ $crate == base && ${LUMO_MENU_GPU:-off} == window ]]; then
        features=(--features menu-gpu)
    fi
    if [[ $crate == base && ${LUMO_AVC_TIMESTAMPS:-0} == 1 ]]; then
        features+=(--features avc-timestamps)
    fi
    if [[ $crate == player ]]; then
        bash tools/player-opus.sh "$LUMO_SOURCES" /mnt/arm /mnt/opus < /dev/null
        export LUMO_PLAYER_OPUS=/mnt/opus/libopus.a
    fi
    if [[ $crate == cast && -f /mnt/media/libcast_lumo.so ]]; then
        # The player is part of this optional release only. Build the ARM
        # decoder independently on each pass, with the same view of paths.
        export LUMO_CAST_CODEC=/mnt/codec
        bash tools/cast-decoder.sh "$LUMO_SOURCES" /mnt/arm "$LUMO_CAST_CODEC" < /dev/null
        features=(--features software-video)
        if [[ -n ${LUMO_CAST_GPU:-} ]]; then
            features=(--features gpu-video)
        fi
    fi
    # The library in cast is for another C library, and only that receiver needs it.
    cargo build "${@:7}" --bins "${features[@]}" --release --target "$5" --manifest-path "$crate/Cargo.toml" < /dev/null
    if [[ $crate == player ]]; then
        unset LUMO_PLAYER_OPUS
        mv /mnt/opus/Opus-LICENSE "$CARGO_TARGET_DIR/"
        rm -rf -- /mnt/opus
    fi
    if [[ $crate == cast && ${#features[@]} != 0 ]]; then
        mv /mnt/codec/FFmpeg-LICENSE "$CARGO_TARGET_DIR/"
        rm -rf -- /mnt/codec
    fi
done
VIEW
        done
        # The owner's own way in is Dropbear, see start/src/login.rs. Under Lumo the system
        # partition is in this place.
        export LUMO_ACCESS=/system/original/lumo/access LUMO_SHELL=/system/bin/lumo-shell
        for copy in one two; do
            [[ $1 == build-base ]] || break
            release=$work/$copy/$cpu/release
            mkdir "$work/login"
            # The same folder each time, because its name could get into the program.
            (cd "$work/login" && JOBS=$CARGO_BUILD_JOBS bash "$root/home/fallback/build.sh" \
                "$LUMO_SOURCES" "$release")
            rm -rf "$work/login"
        done
        binaries="$work/one/$cpu/release"
        notices=(Dropbear-LICENSE musl-COPYRIGHT)
        for program in "${programs[@]}"; do
            cmp "$binaries/$program" "$work/two/$cpu/release/$program" ||
                stop "The second build of $program is another one."
            readelf -lWd "$binaries/$program" > "$work/elf"
            ! grep -Eq 'INTERP|NEEDED' "$work/elf" || stop "$program needs a library."
            # The inventory of a release refuses such a program too.
            python3 -BIc 'import sys; sys.path.insert(0, sys.argv[1]); import release
release.check_released(sys.argv[2], open(sys.argv[2], "rb").read())' "$root/start" "$binaries/$program" ||
                stop "$program is not for a release."
        done
        if [[ $1 == build-player || $1 == check-player-arm || $1 == build-player-release ]]; then
            # The installer accepts one notice for Player. Keep the CA text
            # intact and append the unmodified notice for its static decoder.
            cmp "$work/one/Opus-LICENSE" "$work/two/Opus-LICENSE"
            printf '\nLumo Player - libopus\n\n' >> "$work/ca-certificates-COPYRIGHT"
            cat "$work/one/Opus-LICENSE" >> "$work/ca-certificates-COPYRIGHT"
        fi
        if [[ $1 == build-player || $1 == check-player-arm ]]; then
            if [[ $1 == check-player-arm ]]; then
                runner=$(command -v qemu-arm-static || command -v qemu-arm)
                mkdir "$work/test"
                bwrap --unshare-all --die-with-parent --new-session --clearenv \
                    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 \
                    --dev /dev --proc /proc --tmpfs /tmp --bind "$work/test" /work \
                    --ro-bind "$runner" /runner --ro-bind "$binaries/lumo-player" /player \
                    --ro-bind "$PWD/tools/player_arm.py" /check.py --chdir /work \
                    -- /usr/bin/python3 -BI /check.py
            else
                mkdir -m 700 -- "$out"
                install -m 755 -t "$out" -- "$binaries/lumo-player"
                install -m 644 -t "$out" -- "$work/ca-certificates-COPYRIGHT"
            fi
            echo 'Both static ARM builds of Player match.'
            stat -c '%9s  %n' "$binaries/lumo-player"
            exit 0
        fi
        if [[ $1 != build-base ]]; then
            if [[ $1 == build-cast-release ]]; then
                cmp "$work/one/FFmpeg-LICENSE" "$work/two/FFmpeg-LICENSE"
                install -m 644 -t "$binaries" "$work/media/libcast_lumo.so" "$work/one/FFmpeg-LICENSE"
            fi
            if [[ $1 == build-player-release ]]; then
                install -m 644 -t "$binaries" "$work/ca-certificates-COPYRIGHT"
            fi
            bash tools/hub-release.sh "$saved" "$owner/parts" "$binaries" "$work/catalog" "$out" "$variant"
            exit 0
        fi
        cd "$binaries"
        install -m 755 -t "$out" -- "${programs[@]}" "$root"/start/{install,alone,tree}.sh "$root"/start/{release,restore,distribute}.py
        install -m 644 -t "$out" -- "$root/start/withdrawn.txt"
        install -m 644 -t "$out" -- "${notices[@]}"
        if [[ -s $work/DejaVu-LICENSE ]]; then
            install -m 644 -t "$out" -- "$work/DejaVu-LICENSE"
        fi
        umask 022
        bash "$root/start/tree.sh" "$out" "$work/tree"
        # Everything belongs to root on the TV, and the same programs give the same archive.
        tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
            --file "$out/lumo-system.tar" --directory "$work" tree
        echo "Built twice with Rust $rust, the same bytes both times. In $out:"
        cd "$out"
        stat -c '%9s  %n' "${programs[@]}" lumo-system.tar install.sh ;;
    check-hub-assistant|check-hub-core)
        core=()
        if [[ $1 == check-hub-core ]]; then
            [[ ${HASS_PYTHON:-} == /* && -x $HASS_PYTHON ]] ||
                stop 'Supply HASS_PYTHON, the Python executable of a test environment with Home Assistant Core.'
            core=("$HASS_PYTHON")
        else
            [[ -d $LUMO_SOURCES/assistant/vizaio ]] || stop 'Run make fetch-home-assistant first.'
        fi
        cargo build "${flags[@]}" --manifest-path phone/Cargo.toml --bin lumo-phone --example neighbors
        cargo build "${flags[@]}" --manifest-path hub/Cargo.toml
        PYTHONPATH="$LUMO_SOURCES/assistant" unshare --user --map-root-user --net --pid \
            --fork --mount-proc --kill-child bash hub/tests/assistant.sh "$CARGO_TARGET_DIR/debug" "$work/tv" "${core[@]}" ;;
    check-first-phone)
        [[ -d $LUMO_SOURCES/phone/bumble ]] || stop 'First fetch the virtual phone dependencies.'
        cargo build "${flags[@]}" --manifest-path phone/Cargo.toml --bin lumo-phone --example neighbors
        HOME="$work" PYTHONPATH="$LUMO_SOURCES/phone" timeout -k 5 90 \
            unshare --user --map-root-user --net --pid --fork --mount-proc --kill-child \
                python3 -Bsu phone/tests/first_phone.py "$CARGO_TARGET_DIR/debug" "$work/tv" ;;
    check-base-remote)
        LUMO_REMOTE=$(realpath -m -- "${LUMO_REMOTE:-$root/../lumo-remote}")
        export LUMO_REMOTE LUMO_REMOTE_REV=${LUMO_REMOTE_REV:-v1.7.0}
        git -C "$LUMO_REMOTE" cat-file -e "$LUMO_REMOTE_REV^{commit}" 2> /dev/null ||
            stop "There is no Lumo Remote $LUMO_REMOTE_REV in $LUMO_REMOTE." \
                'Clone the app there, or name its checkout in LUMO_REMOTE.'
        cargo build "${flags[@]}" --release --manifest-path phone/Cargo.toml \
            --bin lumo-phone --example neighbors
        cargo build "${flags[@]}" --release --manifest-path hub/Cargo.toml
        mkdir "$work/programs"
        cp "$CARGO_TARGET_DIR/release/"{lumo-phone,lumo-hub,examples/neighbors} "$work/programs"
        bash phone/handset.sh "$work/programs" "$work/handset" ;;
    check-base-rights)
        cargo build "${flags[@]}" --manifest-path phone/Cargo.toml
        bash phone/tests/rights.sh "$CARGO_TARGET_DIR/debug/lumo-phone" ;;
    *) stop 'Unknown check of the base' ;;
esac
