#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Invoked only by build.py inside a fresh, private FFmpeg source tree.
set -euo pipefail
export SOURCE_DATE_EPOCH=0 LC_ALL=C
[[ $PWD == "$TMPDIR"/gst-build.*/av && -f ./configure && -d ${SYSROOT:?} ]] || exit 2
cat >../armcc <<'CC'
#!/usr/bin/env bash
set -eu
exec clang --target=arm-linux-gnueabihf --sysroot="$SYSROOT" --gcc-toolchain="$SYSROOT/usr" \
    -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard -fuse-ld=lld -Wno-unused-command-line-argument "$@"
CC
chmod 700 ../armcc
# Debian's plugin links avfilter and avformat even when its only job is
# decoding. Retain the two library APIs without filters or I/O protocols.
./configure --disable-everything --disable-doc --disable-autodetect --disable-programs \
    --disable-network --disable-protocols --disable-avdevice --disable-swscale --disable-swresample \
    --enable-decoder=aac,h264 --enable-pic --disable-static --enable-shared \
    --disable-debug --enable-pthreads --enable-cross-compile --arch=arm --cpu=cortex-a9 \
    --enable-neon --target-os=linux --cc=../armcc --ld=../armcc --ar=llvm-ar \
    --ranlib=llvm-ranlib --strip=llvm-strip --nm=llvm-nm \
    --extra-cflags='-ffunction-sections -fdata-sections -fno-ident' \
    --extra-ldflags='-Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack' >../configure.log
grep -Fxq '#define CONFIG_NETWORK 0' config.h
enabled=$(awk '$1 == "#define" && $3 == 1 {print $2}' config_components.h | sort)
[[ $enabled == $'CONFIG_AAC_DECODER\nCONFIG_H264_DECODER' ]] || exit 3
make -s -j"${CARGO_BUILD_JOBS:-6}" >../build.log 2>&1 || { tail -20 ../build.log; exit 4; }
