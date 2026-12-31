#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build the parts of the streaming apps for the TV into a folder: libstreaming.so and
# libstreaming_media.so for the TV's browser, libprograms.so for the TV's YouTube and Netflix programs,
# libwebcrypto.so for Netflix's signed program, libplayready_lumo.so for the PlayReady library,
# libplayready_program.so for Netflix's calls of that library,
# libamazon_lumo.so for Amazon's server, and
# lumo-streaming, their launcher. OUT/folder is what goes to
# /data/lumo-extras/streaming, links and all.
#
#   tools/streaming.sh OUT CAST_LIB
#
# CAST_LIB is a private copy of the TV's locked /lib, only for the link editor.
# Run under project_step.py after `make fetch fetch-cast-media`.
set -euo pipefail
umask 022
root=$(cd "$(dirname "$0")/.." && pwd)
(( $# == 2 )) || { echo 'Usage: tools/streaming.sh OUT CAST_LIB' >&2; exit 2; }
out=$1
lib=$(realpath -e -- "$2")
[[ -n ${TMPDIR:-} && $TMPDIR != /tmp* ]] || { echo 'Run under project_step.py.' >&2; exit 1; }
work=$(mktemp -d "$TMPDIR/streaming.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
sources=${LUMO_SOURCES:-$root/sources}
mkdir -p "$work"/{arm,static,link,cargo,target,out}
printf '[source.crates-io]\nreplace-with="v"\n[source.v]\ndirectory="%s"\n' "$sources/vendor" > "$work/cargo/config.toml"
for so in c.so.6 c++abi.so.1 dl.so.2 gcc_s.so.1 m.so.6 pthread.so.0 rt.so.1 util.so.1; do
    ln -s "$lib/lib$so" "$work/link/lib${so%.*}"
done
gnu=armv7-unknown-linux-gnueabihf
musl=armv7-unknown-linux-musleabihf
bsdtar -xf "$sources"/rust-std-*-$gnu.tar.xz --strip-components=2 -C "$work/arm" --include "*/rust-std-$gnu/lib/*"
bsdtar -xf "$sources"/rust-std-*-$musl.tar.xz --strip-components=2 -C "$work/static" --include "*/rust-std-$musl/lib/*"
export CARGO_HOME=$work/cargo CARGO_TARGET_DIR=$work/target
# The crate ring, for the one TLS connection of libprograms.so, brings some C. It needs no C library, and
# knows that by itself only for musl.
export CC_armv7_unknown_linux_gnueabihf=clang AR_armv7_unknown_linux_gnueabihf=llvm-ar
export CFLAGS_armv7_unknown_linux_gnueabihf="-ffreestanding -nostdlibinc -DRING_CORE_NOSTDLIBINC=1"
common="-C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link -C link-arg=-lc++abi" \
    cargo build -j8 --offline --locked --release --target $gnu --lib --manifest-path "$root/streaming/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link -C link-arg=-lc++abi" \
    cargo build -j8 --offline --locked --release --target $gnu --manifest-path "$root/streaming/media/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link" \
    cargo build -j8 --offline --locked --release --target $gnu --manifest-path "$root/streaming/programs/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link" \
    cargo build -j8 --offline --locked --release --target $gnu --lib --manifest-path "$root/webcrypto/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link" \
    cargo build -j8 --offline --locked --release --target $gnu --lib --manifest-path "$root/playready/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link" \
    cargo build -j8 --offline --locked --release --target $gnu --lib --manifest-path "$root/playready/program/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot $work/arm $common -L native=$work/link" \
    cargo build -j8 --offline --locked --release --target $gnu --lib --manifest-path "$root/amazon/Cargo.toml"
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot $work/static $common -C link-self-contained=yes" \
    cargo build -j8 --offline --locked --release --target $musl --bin lumo-streaming --manifest-path "$root/streaming/Cargo.toml"
install -D -m 644 "$work/target/$gnu/release/libstreaming.so" "$out/libstreaming.so"
install -D -m 644 "$work/target/$gnu/release/libstreaming_media.so" "$out/libstreaming_media.so"
install -D -m 644 "$work/target/$gnu/release/libprograms.so" "$out/libprograms.so"
install -D -m 755 "$work/target/$musl/release/lumo-streaming" "$out/lumo-streaming"
install -D -m 644 "$work/target/$gnu/release/libwebcrypto.so" "$out/libwebcrypto.so"
install -D -m 644 "$work/target/$gnu/release/libplayready_lumo.so" "$out/libplayready_lumo.so"
install -D -m 644 "$work/target/$gnu/release/libplayready_program.so" "$out/libplayready_program.so"
install -D -m 644 "$work/target/$gnu/release/libamazon_lumo.so" "$out/libamazon_lumo.so"

# The extra's folder, /data/lumo-extras/streaming on the TV. All of it is Lumo's or open: its list
# of apps, its libraries under the names that the browser asks for, and a font.
folder=$out/folder
mkdir -p "$folder"/{oem,etc,fonts}
install -m 644 "$root/streaming/apps" "$folder/apps"
install -m 644 "$out/libstreaming.so" "$folder/oem/libstreaming.so"
install -m 644 "$out/libwebcrypto.so" "$folder/oem/libwebcrypto.so"
install -m 644 "$out/libplayready_lumo.so" "$folder/oem/libplayready_lumo.so"
install -m 644 "$out/libplayready_program.so" "$folder/oem/libplayready_program.so"
install -m 644 "$out/libamazon_lumo.so" "$folder/oem/libamazon_lumo.so"
install -m 644 "$out/libstreaming_media.so" "$folder/oem/libchromium_media_1.0.so"
for name in chromium_graphics_1.0.so chromium_platform_1.0.so chromium_sys_info_1.0.so \
    chromium_avsettings_1.0.so fairplay_cdm_base.so playready2tee.so oemcrypto_libtee.so ipc.so \
    directfb-1.4.so.0 direct-1.4.so.0 fusion-1.4.so.0; do
    ln -sfn libstreaming.so "$folder/oem/lib$name"
done
# For Cobalt, which shows YouTube and YouTube TV, and for Netflix's program: one library under every
# name that they and the TV's graphics library ask for.
mkdir -p "$folder/programs"
install -m 644 "$out/libprograms.so" "$folder/programs/libprograms.so"
for name in am.so DslSysClient.so tplfTdpClient.so tplfconmgrClient.so tplfavctrlClient.so tplfavClient.so \
    tplfnetClient.so tplfTtsClient.so Utility.so CodecUtil.so TridCrypto.so playready2tee.so armorgate.so \
    armorutil.so rmchannel.so llad.so gbus.so oemcrypto_libtee.so directfb-1.4.so.0 direct-1.4.so.0 \
    fusion-1.4.so.0 fusiondale-0.1.so.2 tplfsetupClient.so TridXMLParser.so; do
    ln -sfn libprograms.so "$folder/programs/lib$name"
done
# Before those, for Netflix's program alone: the way to its signed program.
mkdir -p "$folder/netflix"
for name in armorgate.so rmchannel.so llad.so CPUComm.so; do
    ln -sfn ../oem/libwebcrypto.so "$folder/netflix/lib$name"
done
# And to the PlayReady library, under a name that it asks for before the one of the refusing stubs.
ln -sfn ../oem/libplayready_program.so "$folder/netflix/libarmorutil.so"
bsdtar -xOf "$sources"/fonts-dejavu-core_*.deb data.tar.xz | bsdtar -xf - -C "$work/out" \
    --include '*/DejaVuSans.ttf' --include '*/DejaVuSans-Bold.ttf' --include '*/fonts-dejavu-core/copyright'
install -m 644 "$work"/out/usr/share/fonts/truetype/dejavu/*.ttf "$folder/fonts/"
install -m 644 "$work/out/usr/share/doc/fonts-dejavu-core/copyright" "$folder/fonts/COPYRIGHT"
printf '<?xml version="1.0"?>\n<fontconfig><dir>/system/stream/fonts</dir><cachedir>/tmp/fonts</cachedir></fontconfig>\n' \
    >"$folder/etc/fonts.conf"
