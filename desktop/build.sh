#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Checks Lumo Desktop's program and builds it for the TV.
#
#   desktop/build.sh test       format, lints and tests on this computer. Needs libxkbcommon,
#                               e2fsck, openssl and about 600 MB below /var/tmp
#   desktop/build.sh arm OUT    lumo-desktop and the guest's stand-in for Base, `visit`, for
#                               the TV into the folder OUT
#   desktop/build.sh helper OUT IMAGE   bridge-guest, the program inside the image, into the
#                               folder OUT. It uses the shared libraries that IMAGE already
#                               has, a desktop.squashfs or the folder that becomes one
#
# The same source and image give the same ARM programs in every checkout and scratch folder.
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

# Usage: arm FLAGS CARGO-ARGUMENT... with the locked Rust library for the TV's processor.
#
# Cargo mixes the folders of the source and every flag into a program. So the build has a view
# of its own, with everything that it needs in /mnt, like the release in tools/base.sh.
cpu=armv7-unknown-linux-musleabihf
arm() {
    local sum url kit rust extra=$1
    shift
    read -r sum _ url < <(grep "rust-std-.*-$cpu" tools/sources.lock)
    kit=$sources/${url##*/}
    rust=$(cut -d- -f3 <<< "${url##*/}")
    [[ $(rustc --version) == "rustc $rust "* ]] || { echo "Rust $rust is needed." >&2; exit 2; }
    echo "$sum  $kit" | sha256sum --quiet --strict --check
    mkdir "$work"/{arm,source,vendor}
    bsdtar -xf "$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
    sed -i 's|^directory = .*|directory = "/mnt/vendor"|' "$CARGO_HOME/config.toml"
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot /mnt/arm \
        -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 $extra"
    # The crate ring brings some C for its arithmetic. It needs no C library.
    export CC_armv7_unknown_linux_musleabihf=clang AR_armv7_unknown_linux_musleabihf=llvm-ar
    export CFLAGS_armv7_unknown_linux_musleabihf="-ffreestanding -nostdlibinc"
    unshare --user --map-root-user --mount bash -euo pipefail -s \
        "$root" "$sources/vendor" "$work" "${flags[@]}" --release --target "$cpu" "$@" <<'VIEW'
mount --bind "$1" "$3/source"
mount --bind "$2" "$3/vendor"
mount --rbind "$3" /mnt
cd /mnt/source
export CARGO_HOME=/mnt/cargo CARGO_TARGET_DIR=/mnt/target TMPDIR=/mnt
cargo build "${@:4}"
VIEW
}

case "${1:-} $#" in
    'test 1')
        cargo fmt --manifest-path desktop/Cargo.toml --check
        cargo clippy "${flags[@]}" --all-targets --features dns-fixture -- -D warnings
        # The TV's program, without the helper.
        cargo clippy "${flags[@]}" --no-default-features --features install --lib --bins \
            --example relays --example sites -- -D warnings
        cargo test "${flags[@]}"
        python3 -BI desktop/home/make.py "$root/desktop/home/empty.bin" --check ;;
    'arm 2')
        out=$(realpath -m -- "$2")
        arm '-C target-feature=+crt-static' --no-default-features --features install --bins --example visit
        made=$CARGO_TARGET_DIR/$cpu/release
        ! readelf -lWd "$made/lumo-desktop" | grep -Eq 'INTERP|NEEDED' ||
            { echo 'lumo-desktop needs a shared library.' >&2; exit 1; }
        mkdir -p -- "$out"
        install -m 755 "$made/lumo-desktop" "$made/examples/visit" "$out/"
        stat -c '%9s  %n' "$out/lumo-desktop" ;;
    'helper 3')
        out=$(realpath -m -- "$2")
        image=$(realpath -e -- "$3")
        if [[ -f $image ]]; then
            unsquashfs -q -n -no-xattrs -d "$work/image" "$image" lib/ld-musl-armhf.so.1 \
                usr/lib/libgcc_s.so.1 usr/lib/libxkbcommon.so.0 'usr/lib/libxkbcommon.so.0.*' > /dev/null
            image=$work/image
        fi
        mkdir "$work/link"
        cp -- "$image/lib/ld-musl-armhf.so.1" "$work/link/libc.so"
        cp -- "$image/usr/lib/libgcc_s.so.1" "$work/link/libgcc_s.so"
        cp -- "$image/usr/lib/libxkbcommon.so.0" "$work/link/libxkbcommon.so"
        arm "-C target-feature=-crt-static -C link-self-contained=yes -L native=/mnt/link \
            -C link-arg=--dynamic-linker=/lib/ld-musl-armhf.so.1" \
            --no-default-features --features inside --bin bridge-guest
        mkdir -p -- "$out"
        install -m 755 "$CARGO_TARGET_DIR/$cpu/release/bridge-guest" "$out/"
        readelf -lWd "$out/bridge-guest" | grep -E 'interpreter|NEEDED' ;;
    *) sed -n '5,13p' "$0" >&2; exit 2 ;;
esac
