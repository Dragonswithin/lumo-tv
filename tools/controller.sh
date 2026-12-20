#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Use the upstream SDCC assembler and linker for this small C52 program.
set -euo pipefail
mkdir -p /build/sdcc
cd /build/sdcc
bsdtar -xf /sources/sdcc_4.5.0+dfsg.orig.tar.xz --strip-components=1
touch Makefile.common
cp /tools/sdccconf.h .
cp /tools/asxxxx_config.h sdas/linksrc/
args=(-f Makefile.in CC=cc top_builddir=../.. top_srcdir=../.. srcdir=. EXEEXT= LDFLAGS=)
make -s -j"$JOBS" -C sdas/as8051 "${args[@]}" all 'CFLAGS=-std=gnu17 -Os $(CPPFLAGS)' \
    'CPPFLAGS=-DSDCDB -DNOICE -DINDEXLIB -I. -I../asxxsrc -I../../support/util'
make -s -j"$JOBS" -C sdas/linksrc "${args[@]}" sdcc-ld8051 'CFLAGS=-std=gnu17 -Os -DINDEXLIB -DUNIX -I. -I..'
cp /m60/controller.asm .
bin/sdas8051 -los controller.asm
bin/sdld -ni controller.rel
llvm-objcopy -I ihex -O binary controller.ihx /products/controller.bin
python3 -B /m60/edid.py /products/controller.bin
