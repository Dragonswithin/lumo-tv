#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build the measurement of measure.c for the TV into the new folder that the argument names. Run it
# in a prepared SDK directory (web/fetch.py, web/platform.sh) after `web/gpu/build.sh window`,
# whose window library it takes. The driver itself is no input and no part of the result. Nothing
# here runs a program for the TV.
#
# On the TV, as root, with E as the folder of the engine's libraries and D as this one. The TV's
# shell knows neither `[` nor `dirname`, so there is no script for it:
#   E=/data/lumo-extras/web/foreground/usr/lib
#   $E/ld-linux-armhf.so.3 --library-path $D:$E/arm-linux-gnueabihf $D/measure
set -euo pipefail
umask 022
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
sdk=$PWD/sysroot v=arm-linux-gnueabihf
[[ $# == 1 && -f gpu/liblumo_window.so ]] ||
    { echo 'Use a prepared SDK directory with gpu/ and name a new folder.' >&2; exit 2; }
bash "$here/build.sh" "$1"
clang --target=$v -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard --sysroot="$sdk" \
    --gcc-toolchain="$sdk/usr" -fuse-ld=lld -std=gnu11 -O2 -Wall -Wextra -Werror -DEGL_NO_X11 \
    -I"$PWD/mesa/include" -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack -s -fPIE -pie \
    "$here/measure.c" -o "$1/measure"
install -m755 gpu/liblumo_window.so "$1/"
(cd "$1" && find . -type f | sort | xargs sha256sum)
