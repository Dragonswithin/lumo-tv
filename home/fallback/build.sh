#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build Lumo's backup root login: static ARMv7 Dropbear with account.c.
#
# usage: build.sh SOURCES OUTPUT, from an empty private directory.
# SOURCES holds the locked archives. OUTPUT receives lumo-fallback, the
# server, and lumo-hostkey, which makes its host key at install time, with
# the notices that must travel with them.
# LUMO_ACCESS and LUMO_SHELL can name another place for the keys and another
# shell, see account.c. The base does that, see tools/base.sh.
set -euo pipefail
umask 077
[[ $# == 2 && -d $1 && -d $2 && -z $(ls -A) ]]
here=$(realpath "$(dirname "$0")") root=$(realpath "$(dirname "$0")/../..")
sources=$(realpath "$1") out=$(realpath "$2") work=$PWD
mkdir -p rust gcc headers sysroot/{include,lib} dropbear
bsdtar -xf "$sources"/rust-std-*-armv7-unknown-linux-musleabihf.tar.xz -C rust --include '*/self-contained/*' &
rust=$!
bsdtar -xOf "$sources"/gcc-arm-none-eabi_*.deb 'data.tar.*' |
    bsdtar -xf - -C gcc --include '*/thumb/v7-a+simd/hard/libgcc.a' &
gcc=$!
bsdtar -xf "$sources"/musl-*.tar.gz -C headers --strip-components=1 --no-same-owner --no-same-permissions
bsdtar -xf "$sources"/dropbear-*.tar.bz2 -C dropbear --strip-components=1 --no-same-owner --no-same-permissions
wait "$rust"; wait "$gcc"
make -s -C headers ARCH=arm install-headers prefix="$work/sysroot"
find rust \( -name 'crt*.o' -o -name libc.a \) -exec cp -t sysroot/lib {} +
find gcc -name libgcc.a -exec cp -t sysroot/lib {} +
# musl's C library already contains these.
for archive in m crypt util; do llvm-ar rcs "sysroot/lib/lib$archive.a"; done
sed "s#/build/sysroot#$work/sysroot#g" "$root/tools/armcc.sh" > cc
chmod 700 cc
cd dropbear
cp "$here/localoptions.h" .
../cc -Os -Wall -Wextra -Werror \
    -DLUMO_ACCESS="\"${LUMO_ACCESS:-/system/lumo/access}\"" -DLUMO_SHELL="\"${LUMO_SHELL:-/bin/sh}\"" \
    -c "$here/account.c" -o account.o
./configure --host=arm-linux-musleabihf CC="$work/cc" AR=llvm-ar RANLIB=llvm-ranlib \
    CFLAGS='-Os -ffunction-sections -fdata-sections' --enable-static --enable-bundled-libtom \
    --disable-zlib --disable-syslog --disable-lastlog --disable-utmp --disable-utmpx \
    --disable-wtmp --disable-wtmpx --disable-loginfunc --disable-pututline --disable-pututxline > configure.txt 2>&1 || {
    tail -20 configure.txt >&2
    exit 1
}
make -s -j"${JOBS:-4}" PROGRAMS='dropbear dropbearkey' LIBS="$PWD/account.o -lcrypt" > make.txt 2>&1 || {
    tail -20 make.txt >&2
    exit 1
}
llvm-strip dropbear dropbearkey
if readelf -lWd dropbear dropbearkey | grep -E 'INTERP|NEEDED'; then
    echo 'The backup login must be static' >&2
    exit 1
fi
cp dropbear "$out/lumo-fallback"
cp dropbearkey "$out/lumo-hostkey"
cat LICENSE libtomcrypt/LICENSE libtommath/LICENSE > "$out/Dropbear-LICENSE"
cp ../headers/COPYRIGHT "$out/musl-COPYRIGHT"
