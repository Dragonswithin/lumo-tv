#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build lumo-bridge, lumo-color and lumo-window, which use the TV's own libraries.
#
# usage: build.sh SOURCES OUTPUT, from an empty private directory.
# SOURCES holds the locked archive of musl. Only its headers are used, because
# they describe the kernel's side of each call and need no TV. The programs avoid
# the few functions whose arguments differ from the TV's C library. No file of the
# TV is needed here, and none goes into OUTPUT.
set -euo pipefail
umask 077
[[ $# == 2 && -d $1 && -d $2 && -z $(ls -A) ]]
here=$(realpath "$(dirname "$0")")
sources=$(realpath "$1") out=$(realpath "$2") work=$PWD
mkdir headers sysroot tv
bsdtar -xf "$sources"/musl-*.tar.gz -C headers --strip-components=1 --no-same-owner --no-same-permissions
make -s -C headers ARCH=arm install-headers prefix="$work/sysroot"
cc=(clang --target=armv7-unknown-linux-musleabihf --sysroot="$work/sysroot" -mcpu=cortex-a9
    -mfloat-abi=hard -marm -std=gnu11 -Os -fPIE -fno-stack-protector -ffunction-sections -fno-ident
    -Wall -Wextra -Werror)
link=(-fuse-ld=lld -nostdlib -Wl,--build-id=none -Wl,--hash-style=gnu)
stand_in() {
    "${cc[@]}" "${link[@]}" -shared "-D$1" "-Wl,-soname,$2" "$here/stand_in.S" -o "tv/$2"
}
stand_in SERVICE libDslRestClient.so
stand_in GRAPHICS libdirectfb-1.4.so.0
stand_in CONNECTION libtplfconmgrClient.so
stand_in PICTURE libtplfavctrlClient.so
stand_in TOOLS libUtility.so
stand_in LIBC libc.so.6
# Its name, then the libraries that it uses.
program() {
    local name=$1
    shift
    "${cc[@]}" "${link[@]}" -pie -Wl,-z,defs -Wl,-z,now -Wl,-z,relro -Wl,-z,max-page-size=4096 \
        -Wl,--gc-sections -Wl,--strip-all -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 \
        "$here/start.S" "$here/$name.c" "${@/#/tv/}" tv/libc.so.6 -o "$out/lumo-$name"
    # Nothing but these libraries, by name and without a version.
    diff <(printf '%s\n' "$@" libc.so.6) \
        <(readelf -dW "$out/lumo-$name" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
    if readelf -dW "$out/lumo-$name" | grep -E 'RPATH|RUNPATH|VERNEED|TEXTREL'; then
        echo "Unexpected entry in lumo-$name" >&2
        exit 1
    fi
}
program bridge libDslRestClient.so
program window libdirectfb-1.4.so.0 libtplfconmgrClient.so libUtility.so
program color libtplfavctrlClient.so libUtility.so
