#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build the single FFmpeg decoder used by Lumo's isolated Cast helper.
# An already verified ARM musl standard library is in ARM. All intermediates
# stay in the caller's private working folder.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
sources=$(realpath -e "$1")
arm=$(realpath -e "$2")
work=$(realpath -m "$3")
jobs=${CARGO_BUILD_JOBS:-4}
mkdir -p "$work"
cd "$work"

saved() {
    local sum len url name
    read -r sum len url < <(grep "/$1" "$root/tools/sources.lock")
    name="$sources/${url##*/}"
    [[ $(stat -Lc %s "$name") == "$len" ]]
    echo "$sum  $name" | sha256sum --strict --check --quiet
    printf '%s\n' "$name"
}

musl=$(saved 'musl-[0-9]')
gcc=$(saved 'gcc-arm-none-eabi_')
ffmpeg=$(saved 'ffmpeg-[0-9]')
mkdir -p sysroot/{include,lib} compiler headers source
bsdtar -xOf "$gcc" 'data.tar.*' |
    bsdtar -xf - -C compiler --include '*/thumb/v7-a+simd/hard/libgcc.a'
bsdtar -xf "$musl" -C headers --strip-components=1 --no-same-owner
make -s -C headers -j"$jobs" ARCH=arm install-headers prefix="$work/sysroot"
cp "$arm"/lib/rustlib/armv7-unknown-linux-musleabihf/lib/self-contained/{crt*.o,libc.a} sysroot/lib/
cp compiler/usr/lib/gcc/arm-none-eabi/*/thumb/v7-a+simd/hard/libgcc.a sysroot/lib/
for name in m pthread dl rt; do llvm-ar rcs "sysroot/lib/lib$name.a"; done
sed "s#/build/sysroot#$work/sysroot#g" "$root/tools/armcc.sh" >cc
chmod 700 cc
bsdtar -xf "$ffmpeg" -C source --strip-components=1 --no-same-owner
cp source/COPYING.LGPLv2.1 FFmpeg-LICENSE
cd source
# Only Annex B packets from the already selected stream reach this
# library. No protocol, file reader, container parser, encoder or device.
./configure --disable-doc --disable-autodetect --disable-programs --disable-network \
    --disable-avdevice --disable-avformat --disable-avfilter --disable-swscale \
    --disable-swresample --disable-everything --enable-decoder=h264 \
    --enable-static --disable-shared --disable-debug --enable-pthreads \
    --enable-cross-compile --arch=arm --cpu=cortex-a9 --enable-neon --target-os=linux \
    --cc=../cc --ld=../cc --ar=llvm-ar --ranlib=llvm-ranlib --strip=llvm-strip --nm=llvm-nm \
    --extra-cflags='-ffunction-sections -fdata-sections -fno-ident' >../config.txt
make -s -j"$jobs" libavcodec/libavcodec.a libavutil/libavutil.a
cp libavcodec/libavcodec.a libavutil/libavutil.a ..
