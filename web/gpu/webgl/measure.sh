#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build the measurement of measure.c for the TV into ./webgl-measure. Run it in a prepared SDK
# directory (web/fetch.py, web/platform.sh) after `web/gpu/build.sh window`, whose window library
# it takes. LUMO_GPU_LIB is the TV's /lib, as for that build. The driver itself is no input and no
# part of the result. Nothing here runs a program for the TV.
#
# On the TV, as root, with E as the folder of the engine's libraries and D as webgl-measure. The
# TV's shell knows neither `[` nor `dirname`, so there is no script for it:
#   E=/data/lumo-extras/web/foreground/usr/lib
#   $E/ld-linux-armhf.so.3 --library-path $D:$E/arm-linux-gnueabihf $D/new
# Only if that fails, the control with the TV's own C library:
#   LD_PRELOAD=$D/liblumo_window.so LD_LIBRARY_PATH=$D/old:/system/original/lib:/lib $D/old/measure
set -euo pipefail
umask 022
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
sdk=$PWD/sysroot out=$PWD/webgl-measure v=arm-linux-gnueabihf
[[ -d $sdk && -f gpu/liblumo_window.so && ${LUMO_GPU_LIB:-} == /* && ! -e $out ]] ||
    { echo 'Use a prepared SDK directory with gpu/ and set LUMO_GPU_LIB.' >&2; exit 2; }
mkdir "$out" "$out/old"
cc=(clang --target=$v -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard --sysroot="$sdk"
    --gcc-toolchain="$sdk/usr" -fuse-ld=lld -std=gnu11 -O2 -Wall -Wextra -Werror -DEGL_NO_X11
    -I"$PWD/mesa/include" -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack -s)
"${cc[@]}" -fPIC -shared -fvisibility=hidden "$here/front.c" "$here/driver.c" \
    -Wl,-soname,libEGL.so.1,-z,defs -o "$out/libEGL.so.1"
"${cc[@]}" -fPIE -pie "$here/measure.c" -o "$out/new"
# As for the renderer in ../build.sh: the TV's own C library and no start files.
links=$(mktemp -d); trap 'rm -rf -- "$links"' EXIT
for so in c.so.6 dl.so.2; do ln -s "$LUMO_GPU_LIB/lib$so" "$links/lib${so%.*}"; done
"${cc[@]}" -DLUMO_OLD -fno-builtin -fPIE -pie -nostartfiles -nodefaultlibs \
    -Wl,-e,lumo_measure,--allow-shlib-undefined "$here/measure.c" -L"$links" -lc -ldl \
    -L"$LUMO_GPU_LIB" -l:ld-linux-armhf.so.3 -lgcc -o "$out/old/measure"
install -m755 gpu/liblumo_window.so "$out/"
# The names under which the driver looks for DirectFB when the TV's loader loads it.
for name in directfb direct fusion; do ln -s ../liblumo_window.so "$out/old/lib$name-1.4.so.0"; done
# The engine's library folder has no separate parts of the C library. The window library names one.
for name in librt.so.1 libpthread.so.0; do install -m755 "$sdk/usr/lib/$v/$name" "$out/"; done
(cd "$out" && find . -type f | sort | xargs sha256sum)
