#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# A fixed filesystem layout prevents private checkout paths in guest code.
set -euo pipefail
work=$1
sources=$2
mode=$3
toolchain=$(rustc --print sysroot)
if [[ $(rustc --version) != 'rustc 1.99.1 '* ]]; then
    echo 'Use rustc 1.99.1 to match the locked ARM standard library.' >&2
    exit 1
fi
jobs=${JOBS:-$(nproc)}
[[ "$jobs" =~ ^[1-9][0-9]*$ ]]
if ((jobs > 20)); then jobs=20; fi
mkdir -p "$work/build/tmp" "$work/products"
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --proc /proc --tmpfs /tmp --setenv HOME /tmp --setenv PATH /usr/bin \
    --setenv LC_ALL C --setenv TZ UTC --setenv TMPDIR /build/tmp --setenv JOBS "$jobs" \
    --setenv LAB_TEST_DIGITS "${LAB_TEST_DIGITS:-}" --ro-bind "$toolchain" /rust \
    --ro-bind "$PWD/m60" /m60 --ro-bind "$PWD/tools" /tools --ro-bind "$PWD/lab" /lab \
    --ro-bind "$PWD/apps" /apps \
    --ro-bind "$sources" /sources --bind "$work/products" /products \
    --bind "$work/build" /build --chdir /build -- bash /tools/compile.sh "$mode"
