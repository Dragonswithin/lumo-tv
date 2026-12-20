#!/bin/bash
# SPDX-License-Identifier: GPL-2.0-or-later
# The ARM C headers, runtime and builtins are prepared by decoder.sh.
set -eu
flags=(--target=armv7-unknown-linux-musleabihf --sysroot=/build/sysroot -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard -fno-ident -Wno-unused-command-line-argument)
for arg in "$@"; do
    case "$arg" in -c|-S|-E|-M|-MM|--version|-dump*) exec clang "${flags[@]}" "$@" ;; esac
done
lib=/build/sysroot/lib
exec clang "${flags[@]}" -fuse-ld=lld -static -nostdlib -Wl,-z,max-page-size=4096 -Wl,--gc-sections \
    "$lib"/{crt1,crti,crtbegin}.o "$@" -L"$lib" -lc -lgcc "$lib"/{crtend,crtn}.o
