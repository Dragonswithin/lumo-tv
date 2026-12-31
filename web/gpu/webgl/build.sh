#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build what the page's process of an app with WebGL loads in Mesa's place, into the new folder that
# the argument names. Run it in a prepared SDK directory (web/fetch.py, web/platform.sh). The TV's
# driver is no input here, and nothing runs a program for the TV.
#
# web/stage.py puts the three files into the engine, in a folder that no other page's process
# searches. web/runtime/graphics.h leads the process there.
set -euo pipefail
umask 022
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
sdk=$PWD/sysroot v=arm-linux-gnueabihf
[[ $# == 1 && -d $sdk && -d mesa/include && ! -e $1 ]] ||
    { echo 'Use a prepared SDK directory and name a new folder.' >&2; exit 2; }
mkdir "$1"
clang --target=$v -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard --sysroot="$sdk" \
    --gcc-toolchain="$sdk/usr" -fuse-ld=lld -std=gnu11 -O2 -Wall -Wextra -Werror -DEGL_NO_X11 \
    -I"$PWD/mesa/include" -fPIC -shared -fvisibility=hidden "$here/front.c" "$here/driver.c" \
    "$here/picture.c" \
    -Wl,--gc-sections,-Bsymbolic-functions,-z,relro,-z,now,-z,noexecstack,-z,defs,-soname,libEGL.so.1 -s \
    -o "$1/libEGL.so.1"
# The engine's library folder has no separate parts of the C library. The window library names two.
for name in librt.so.1 libpthread.so.0; do install -m644 "$sdk/usr/lib/$v/$name" "$1/"; done
