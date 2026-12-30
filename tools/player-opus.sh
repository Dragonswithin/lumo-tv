#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build Xiph's fixed-point decoder for the Cortex-A9. The caller supplies
# the verified ARM Rust kit and a new private working directory.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
sources=$(realpath -e "$1")
arm=$(realpath -e "$2")
work=$(realpath -m "$3")
jobs=${CARGO_BUILD_JOBS:-4}
mkdir "$work"
cd "$work"

unpack() {
    local sum len url name
    read -r sum len url < <(grep "/$1-[0-9]" "$root/tools/sources.lock")
    name="$sources/${url##*/}"
    [[ -f $name && ! -L $name && $(stat -c %s "$name") == "$len" ]] ||
        { echo "Missing or incorrect $1 archive. Run make fetch-player-roots." >&2; exit 1; }
    echo "$sum  $name" | sha256sum --strict --check --quiet
    bsdtar -xf "$name" --no-same-owner
}

unpack musl
unpack opus
cp opus-*/COPYING Opus-LICENSE
make -s -C musl-*/ -j"$jobs" ARCH=arm prefix=/ includedir=/include DESTDIR="$work/sys" install-headers

# Configure compiles and links test programs. Use the same C runtime that
# Rust links into Player, including startup objects from the pinned kit.
export rt="$arm/lib/rustlib/armv7-unknown-linux-musleabihf/lib"
cat >armcc <<'CC'
#!/bin/bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
lib=$rt/self-contained
cc=(clang --target=armv7-unknown-linux-musleabihf --sysroot="$here/sys"
    -mcpu=cortex-a9 -marm -mfpu=neon -mfloat-abi=hard -ffunction-sections -fdata-sections -O3)
case " $* " in
    *" -c "*|*" -S "*|*" -E "*|*" -v "*|*" --version "*|*" -dumpmachine "*) exec "${cc[@]}" "$@" ;;
esac
exec "${cc[@]}" -fuse-ld=lld -static -nostdlib -Wl,-z,max-page-size=4096,--gc-sections \
    -L"$lib" "$lib"/{crt1,crti,crtbegin}.o "$@" -Wl,--start-group \
    "$lib/libc.a" "$rt"/libcompiler_builtins*.rlib "$lib/libunwind.a" \
    -Wl,--end-group "$lib"/{crtend,crtn}.o
CC
chmod 700 armcc
mkdir build
cd build
CC="$work/armcc" AR=llvm-ar RANLIB=llvm-ranlib NM=llvm-nm STRIP=llvm-strip OBJDUMP=llvm-objdump \
    CFLAGS='-O3 -ffunction-sections -fdata-sections' ../opus-*/configure \
    --build=x86_64-pc-linux-gnu --host=arm-linux-musleabihf --disable-shared --enable-static \
    --enable-fixed-point --disable-float-api --disable-rtcd --disable-doc --disable-extra-programs \
    >../configure.log
make -s -j"$jobs" libopus.la >../make.log
cp .libs/libopus.a ..
