#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# The init process gets only the fixed-size SDR color conversion routine.
# Build the MP4 reader and decoders as a separate, static ARM process.
set -euo pipefail
mkdir -p sysroot/{include,lib} headers ffmpeg
bsdtar -xf /sources/musl-*.tar.gz -C headers --strip-components=1 --no-same-owner --no-same-permissions
make -s -C headers -j"$JOBS" ARCH=arm install-headers prefix=/build/sysroot
cp musl/lib/rustlib/armv7-unknown-linux-musleabihf/lib/self-contained/{crt*.o,libc.a} sysroot/lib/
cp cross/usr/lib/gcc/arm-none-eabi/*/thumb/v7-a+simd/hard/libgcc.a sysroot/lib/
# The musl C runtime already contains these libraries.
for archive in m pthread dl rt; do llvm-ar rcs sysroot/lib/lib"$archive".a; done

bash /tools/armcc.sh -O3 -Wall -Wextra -Werror -c /m60/media/color.c -o color.o
llvm-ar rcs libcolor.a color.o

bsdtar -xf /sources/ffmpeg-*.tar.xz -C ffmpeg --strip-components=1 --no-same-owner --no-same-permissions
cp headers/COPYRIGHT /products/musl-COPYRIGHT
cp ffmpeg/COPYING.LGPLv2.1 /products/FFmpeg-LICENSE
cd ffmpeg
patch -s -p1 -F0 -f < /m60/media/ffmpeg-chnl.patch
./configure --disable-autodetect --disable-doc --disable-programs --disable-network \
    --disable-avfilter --disable-avdevice --disable-swscale --disable-swresample \
    --disable-everything --enable-decoder=h264,aac --enable-demuxer=mov \
    --enable-pthreads --enable-small --enable-static --disable-debug \
    --arch=arm --cpu=cortex-a9 --enable-neon --target-os=linux --enable-cross-compile \
    --cc=/tools/armcc.sh --ld=/tools/armcc.sh --ar=llvm-ar --ranlib=llvm-ranlib \
    --strip=llvm-strip --nm=llvm-nm --extra-cflags='-ffunction-sections -fdata-sections' > /build/av-config.txt
make -s -j"$JOBS" libavcodec/libavcodec.a libavutil/libavutil.a libavformat/libavformat.a
bash /tools/armcc.sh -O2 -Wall -Wextra -Werror -I. /m60/media/decoder.c \
    libavformat/libavformat.a libavcodec/libavcodec.a libavutil/libavutil.a -o /products/decoder
llvm-strip /products/decoder
if readelf -l /products/decoder | grep -q 'INTERP'; then
    echo 'The ARM decoder must be static' >&2
    exit 1
fi
