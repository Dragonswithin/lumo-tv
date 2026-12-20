#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Inside bubblewrap. Sources are read-only. All intermediates are disposable.
set -euo pipefail
export SOURCE_DATE_EPOCH=1797033600
export PATH=/build/cross/usr/bin:/build/host/usr/bin:/rust/bin:/usr/bin
export LD_LIBRARY_PATH=/build/host/usr/lib
export CARGO_HOME=/build/cargo CARGO_TARGET_DIR=/build/rust-target CARGO_BUILD_JOBS="$JOBS"
export CARGO_NET_OFFLINE=true
export M60_CONTROLLER=/products/controller.bin M60_FONT=/products/glyphs M60_SKY=/products/sky
export M60_RECEIVER=/products/receiver.bin
export M60_CLIP=/products/first-light.avi
mkdir -p cargo host cross musl fonts
cat >cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/sources/vendor"
EOF

deb() {
    bsdtar -xOf "$1" 'data.tar.*' | bsdtar -xf - --no-same-owner --no-same-permissions -C "$2"
}

limit() {
    local size
    size=$(stat -c %s "$1")
    ((size > 0 && size <= $2)) || { echo "Bad component size for $1" >&2; exit 1; }
    printf '%s   %d bytes\n' "$1" "$size"
}

echo 'Building the C52 and the interface'
bash /tools/controller.sh
bash /tools/receiver.sh /m60/receiver.S "$M60_RECEIVER"
deb /sources/fonts-dejavu-core_*.deb fonts
python3 -B /m60/ui/assets.py fonts/usr/share/fonts/truetype/dejavu /products
python3 -B /m60/ui/first_light.py "$M60_CLIP"
cp fonts/usr/share/doc/fonts-dejavu-core/copyright /products/dejavu

if [[ $1 == apps-test || $1 == test ]]; then
    bash /tools/browser.sh /products host
    python3 -sB /lab/test_apps.py /products
fi

if [[ $1 == apps-test ]]; then
    cargo test --frozen --manifest-path /m60/Cargo.toml apps::
    exit
fi

if [[ $1 == remote ]]; then
    LUMO_PHONE_FIXTURE=/products/lumo-tv-v1.json cargo test --frozen --manifest-path /m60/Cargo.toml phone_contract::phone_v1 -- --exact
    exit
fi

if [[ $1 == test ]]; then
    python3 -sB /lab/test_sound.py
    python3 -sB /lab/test_delivery.py
    python3 -sB /lab/test_pairing.py
    python3 -sB /tools/test_cast.py
    cargo test --frozen --manifest-path /m60/Cargo.toml
    exit
fi

echo 'Building the isolated phone helper'
for package in /sources/{bc,dtc,libslirp}-*.pkg.tar.zst; do
    bsdtar -xf "$package" -C host --no-same-owner --no-same-permissions usr
done
slirp=host/usr/lib/libslirp.so.0.4.0
cc -O2 -std=c17 -Wall -Wextra -Werror -Ihost/usr/include /lab/native/m60-phone.c "$slirp" -o /products/m60-phone
cp "$slirp" /products/libslirp.so.0

echo 'Building the static ARMv7 init'
bsdtar -xf /sources/rust-std-*.tar.xz --strip-components=2 -C musl \
    --include '*/rust-std-armv7-unknown-linux-musleabihf/lib/*'
target=armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot /build/musl -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 -C target-feature=+crt-static"
export CC_armv7_unknown_linux_musleabihf=clang AR_armv7_unknown_linux_musleabihf=llvm-ar
export CFLAGS_armv7_unknown_linux_musleabihf="-ffreestanding -nostdlibinc"
deb /sources/binutils-arm-none-eabi_*.deb cross
deb /sources/gcc-arm-none-eabi_*.deb cross
echo 'Building the ARM MP4 decoder'
bash /tools/decoder.sh
echo 'Building the separate ARM document runtime'
bash /tools/browser.sh /products
export M60_BROWSER_HASH=/products/browser.sha256
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="$CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS -L native=/build -l static=color"
source_dir=/m60
if [[ $1 == fixture ]]; then
    # The integration test uses a separate source tree and output directory.
    # It cannot be exported by the lab wrapper.
    cp -r /m60 /build/test-m60
    source_dir=/build/test-m60
    cp /lab/test_pin.rs "$source_dir/init/pin.rs"
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="$CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS --cfg lumo_fixture"
fi
cargo build --frozen --release --manifest-path "$source_dir/Cargo.toml" --target "$target"
install -m 500 "$CARGO_TARGET_DIR/$target/release/init" /products/init
if readelf -l /products/init | grep -q 'INTERP'; then
    echo 'The ARM init must be static' >&2
    exit 1
fi
if [[ $1 == fixture ]]; then
    grep -aq 'LUMO disposable pairing fixture' /products/init
elif grep -aq 'LUMO disposable pairing fixture' /products/init; then
    echo 'Unexpected test firmware' >&2
    exit 1
fi

echo 'Building U-Boot and SPL'
bash /tools/boot.sh
echo 'Building Linux'
bash /m60/linux.sh

echo 'Packing the guest'
cd /products
./dtc -i /m60/base -I dts -O dtb /m60/board.dts -o board.dtb
python3 -B /tools/check_board.py board.dtb
cp /m60/m60.its .
lz4 -q -12 -BI --no-frame-crc -c Image > Image.lz4
./gen_init_cpio -t 0 /m60/initramfs | gzip -6 -n > root.cpio
/build/ubobj/tools/mkimage -f m60.its m60.itb > /build/fit.txt
limit u-boot-spl.bin 6144
limit u-boot.img 524288
limit controller.bin 65536
limit receiver.bin 4096
limit m60.itb $((0x3000 * 512))
limit browser $((3 * 1024 * 1024))
sha256sum u-boot-spl.bin u-boot.img board.dtb controller.bin receiver.bin m60.itb m60-phone libslirp.so.0 browser QuickJS-LICENSE > SHA256SUMS
