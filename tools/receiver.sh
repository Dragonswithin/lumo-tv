#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# One fixed-address, relocation-free MIPS32r2 exception handler.
set -euo pipefail
clang --target=mipsel-none-elf -march=mips32r2 -mno-abicalls -fno-pic -c "$1" -o receiver.o
llvm-readelf -r receiver.o >receiver.relocations
if grep -q ' R_' receiver.relocations; then
    echo 'Unexpected display core relocation' >&2
    exit 1
fi
llvm-objcopy -O binary -j .text receiver.o "$2"
