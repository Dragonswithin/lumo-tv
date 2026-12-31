#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Only the four mutually compatible runtime files enter the experiment.
set -euo pipefail
umask 077
export LC_ALL=C
scratch=$(realpath -e -- "${TMPDIR:?Use private foreground scratch.}")
case "$#:${1:-}" in
    0:) profile=external ;;
    1:--platform) profile=platform ;;
    *) exit 2 ;;
esac
out=$scratch/wpe-$profile
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" &&
    "$PWD/" == "$scratch/"* && ! -e $out && ! -L $out ]] || exit 2
tmp=$(mktemp -d "$scratch/wpe-files.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
files=(libWPEWebKit-2.0.so.1 WPENetworkProcess WPEWebProcess libWPEInjectedBundle.so)
for name in "${files[@]}"; do
    case $name in
        lib*) src=build/lib/$name; mode=644 ;;
        *) src=build/bin/$name; mode=755 ;;
    esac
    llvm-strip --strip-unneeded -o "$tmp/$name" "$src"
    chmod "$mode" "$tmp/$name"
    [[ -s $tmp/$name && ! -L $tmp/$name && $(stat -c %s "$tmp/$name") -le 100663296 ]] || exit 3
    info=$(readelf -hlWd "$tmp/$name")
    grep -q 'Class:.*ELF32' <<<"$info"
    grep -q 'Machine:.*ARM' <<<"$info"
    grep -q 'hard-float ABI' <<<"$info"
    grep -q 'GNU_RELRO' <<<"$info"
    grep -q 'BIND_NOW' <<<"$info"
    if grep -Eq '\((RPATH|RUNPATH|TEXTREL)\)|GNU_STACK.*RWE' <<<"$info"; then exit 4; fi
    if [[ $mode == 755 ]]; then
        grep -Fq 'interpreter: /lib/ld-linux-armhf.so.3' <<<"$info"
    fi
    if [[ $name == libWPEWebKit-2.0.so.1 ]]; then
        grep -Fq "Library soname: [$name]" <<<"$info"
        if [[ $profile == platform ]]; then
            grep -aqF 'WEBKIT_GST_HOLE_PUNCH_QUIRK' "$tmp/$name"
            # One mark for each patch in prepare.py. webkit.patch asks the launcher for this
            # name, and webkit-vision.patch limits the levels of Dolby Vision profile 5.
            grep -aqF 'LUMO_MOVIE_ALSO' "$tmp/$name"
            grep -aqF 'dvh1.05.0[1-7]' "$tmp/$name"
            # The patches loopback, timers, layers, supply, filters, gradients and webgl have no text of their own. Without WebGL the last would change nothing.
            grep -aqF 'WEBGL_lose_context' "$tmp/$name"
        else
            grep -aqF 'LUMO_WPE_EXTERNAL' "$tmp/$name"
        fi
        # webkit-network.patch has no text of its own. It is the first to need this function.
        if [[ $profile == platform ]]; then
            # Not grep -q: it leaves at the first hit, and pipefail then counts the broken pipe.
            llvm-nm -D --undefined-only "$tmp/$name" | grep -E ' soup_session_get_type(@|$)' >/dev/null
        fi
        # A 32-bit armhf object can link against either glibc ABI. Check
        # the actual imports instead of relying only on the build flags.
        readelf --dyn-syms -W "$tmp/$name" | awk '$7 == "UND" {print $8}' > "$tmp/imports"
        for symbol in __clock_gettime64 __fstat64_time64 __stat64_time64 __timerfd_settime64; do
            grep -Fxq "$symbol@GLIBC_2.34" "$tmp/imports"
        done
        for symbol in fopen64 ftruncate64 mmap64 open64 pread64; do
            grep -Fxq "$symbol@GLIBC_2.4" "$tmp/imports"
        done
        if grep -Eq '^(clock_gettime|fstat|stat|timerfd_settime|fopen|ftruncate|mmap|open|pread)@GLIBC_' \
                "$tmp/imports"; then exit 5; fi
        rm -- "$tmp/imports"
    else
        grep -Fq 'Shared library: [libWPEWebKit-2.0.so.1]' <<<"$info"
    fi
done
(
    cd "$tmp"
    if [[ $profile == platform ]]; then
        status=0
        grep -aqF -e LUMO_WPE_EXTERNAL -e lumoframes -e lumo-sample "${files[@]}" || status=$?
        if [[ $status != 1 ]]; then
            echo 'Could not exclude the experimental media hook from the Web Engine library.' >&2
            exit 6
        fi
    fi
    sha256sum "${files[@]}" >SHA256SUMS
    sha256sum --strict --check SHA256SUMS
)
mv -T -- "$tmp" "$out"
echo "Stripped private ARM runtime files in TMPDIR/wpe-$profile."
