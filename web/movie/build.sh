#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Cross-build what a page needs to play films: our GStreamer elements and the decoders for sound.
#
# compile.sh calls this in the private build tree. `sysroot` has the pinned GStreamer packages
# and `ffmpeg` its source. The libraries go to `mini`, beside the others that we build. No
# decoder for pictures is in them. The TV has one, and a film that it cannot play should fail
# instead of stuttering.
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
v=arm-linux-gnueabihf
root=$PWD/sysroot
lib=$PWD/mini/usr/lib/$v
export SOURCE_DATE_EPOCH=0
# These cover what films carry, except for the formats that need a license. Opus needs swresample.
sounds=aac,flac,mp3float,opus,vorbis
mkdir -p "$lib" movies
cc=(clang --target="$v" -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard --sysroot="$root"
    --gcc-toolchain="$root/usr" -fuse-ld=lld -Wno-unused-command-line-argument)
printf '#!/usr/bin/env bash\nexec %s "$@"\n' "${cc[*]@Q}" >movies/cc
chmod 700 movies/cc
(
    cd ffmpeg
    # GStreamer's plugin links avfilter and avformat although it only decodes. Both stay empty.
    ./configure --disable-everything --disable-doc --disable-autodetect --disable-programs \
        --disable-network --disable-protocols --disable-avdevice --disable-swscale \
        --enable-decoder="$sounds" --enable-pic --disable-static --enable-shared \
        --disable-debug --enable-pthreads --enable-cross-compile --arch=arm --cpu=cortex-a9 \
        --enable-neon --target-os=linux --cc=../movies/cc --ld=../movies/cc --ar=llvm-ar \
        --ranlib=llvm-ranlib --strip=llvm-strip --nm=llvm-nm \
        --extra-cflags='-ffunction-sections -fdata-sections -fno-ident' \
        --extra-ldflags='-Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack' >../movies/ffmpeg.log
    enabled=$(awk '$1 == "#define" && $2 ~ /_DECODER$/ && $3 == 1 {print tolower($2)}' \
        config_components.h | sort | sed 's/^config_//; s/_decoder$//' | paste -sd,)
    [[ $enabled == "$sounds" ]] || { echo "Unexpected decoders: $enabled" >&2; exit 3; }
    make -s -j"${JOBS:-6}" >../movies/make.log 2>&1 || { tail -20 ../movies/make.log; exit 4; }
)
for name in avcodec avfilter avformat avutil swresample; do
    built=(ffmpeg/lib"$name"/lib"$name".so.[0-9]*)
    install -m644 "${built[0]}" "$lib/"
    llvm-strip "$lib/${built[0]##*/}"
done
# GStreamer's messages name the source file. The folder of one build does not belong in them.
python3 -BI "$here/limits.py" >movies/references.inc
"${cc[@]}" -std=gnu11 -Os -fPIC -shared -ffunction-sections -fstack-protector-strong \
    -ffile-prefix-map="$here"/= -Imovies \
    -D_FORTIFY_SOURCE=2 -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack,-z,defs \
    -Wl,-soname,libgstlumomovie.so -s -Wall -Wextra -Werror \
    -I"$root/usr/include/gstreamer-1.0" -I"$root/usr/include/glib-2.0" \
    -I"$root/usr/lib/$v/glib-2.0/include" -L"$root/usr/lib/$v" \
    "$here"/{sinks,door,pieces,references}.c -o movies/libgstlumomovie.so \
    -lgstreamer-1.0 -lgobject-2.0 -lglib-2.0
