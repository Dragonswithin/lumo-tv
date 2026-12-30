#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Checks Lumo Desktop's program and builds it for the TV.
#
#   desktop/build.sh test       format, lints and tests on this computer. Needs libxkbcommon,
#                               e2fsck and about 600 MB below /var/tmp
#   desktop/build.sh arm OUT    lumo-desktop and the guest's stand-in for Base, `visit`, for
#                               the TV into the folder OUT
#
# Like tools/base.sh it uses the locked crates and the locked toolchain that `make fetch` put
# into sources/. LUMO_SOURCES can name another folder. The image has its own recipe in the
# emulator repository. Everything in between goes at the end, also after a failure.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."
root=$(pwd -P)
sources=$(realpath -e -- "${LUMO_SOURCES:-$root/sources}")
work=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-desktop.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
export TMPDIR="$work" CARGO_TARGET_DIR="$work/target" CARGO_HOME="$work/cargo"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4} PYTHONDONTWRITEBYTECODE=1
mkdir "$CARGO_HOME"
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    "directory = \"$sources/vendor\"" > "$CARGO_HOME/config.toml"
flags=(--quiet --locked --offline --manifest-path desktop/Cargo.toml)

case "${1:-} $#" in
    'test 1')
        cargo fmt --manifest-path desktop/Cargo.toml --check
        cargo clippy "${flags[@]}" --all-targets --features dns-fixture -- -D warnings
        # The TV's program, without the helper.
        cargo clippy "${flags[@]}" --no-default-features --lib --bins -- -D warnings
        cargo test "${flags[@]}"
        python3 -BI desktop/home/make.py "$root/desktop/home/empty.bin" --check ;;
    'arm 2')
        out=$(realpath -m -- "$2")
        cpu=armv7-unknown-linux-musleabihf
        read -r sum _ url < <(grep "rust-std-.*-$cpu" tools/sources.lock)
        kit=$sources/${url##*/}
        rust=$(cut -d- -f3 <<< "${url##*/}")
        [[ $(rustc --version) == "rustc $rust "* ]] || { echo "Rust $rust is needed." >&2; exit 2; }
        echo "$sum  $kit" | sha256sum --quiet --strict --check
        mkdir "$work/arm"
        bsdtar -xf "$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot $work/arm \
            -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 \
            -C target-feature=+crt-static --remap-path-prefix=$root=/lumo --remap-path-prefix=$work=/build"
        cargo build "${flags[@]}" --no-default-features --release --target "$cpu" --bins --example visit
        made=$CARGO_TARGET_DIR/$cpu/release
        ! readelf -lWd "$made/lumo-desktop" | grep -Eq 'INTERP|NEEDED' ||
            { echo 'lumo-desktop needs a shared library.' >&2; exit 1; }
        mkdir -p -- "$out"
        install -m 755 "$made/lumo-desktop" "$made/examples/visit" "$out/"
        stat -c '%9s  %n' "$out/lumo-desktop" ;;
    *) sed -n '5,8p' "$0" >&2; exit 2 ;;
esac
