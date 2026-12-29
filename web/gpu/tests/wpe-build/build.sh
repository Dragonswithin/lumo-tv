#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Foreground host cross-build only. Never runs a target program.
set -euo pipefail
umask 077
ulimit -c 0
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
scratch=$(realpath -e -- "${TMPDIR:?Use private foreground scratch.}")
profile=external
stage=()
parallel=(-j10 -l27)
for option in "$@"; do
    if [[ $option == --platform ]]; then
        profile=platform
        stage=(--platform)
        # A busy comparison host can exceed the normal load limit with
        # idle cores. Use a smaller, fixed pool at the same nice level.
        parallel=(-j8)
    fi
done
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" &&
   ! -e $scratch/wpe-$profile && ! -L $scratch/wpe-$profile ]] || exit 2
work=$(mktemp -d "$scratch/wpe-build.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
nice -n 12 python3 -BI "$here/prepare.py" "$@"
nice -n 12 bash "$here/configure.sh" >configure.log 2>&1 || { tail -30 configure.log; exit 3; }
source "$here/environment.sh"
export NINJA_STATUS='[%e s, %f/%t, %r jobs] '
# Ten concurrent jobs at most. Limit each process to 4 GiB of virtual
# address space and yield CPU to foreground work.
if ! nice -n 12 prlimit --as=4294967296 -- ninja -Cbuild "${parallel[@]}" \
    WPEWebProcess WPENetworkProcess WPEInjectedBundle 2>&1 | tee build.log | \
    awk '/^\[.* jobs\] Building/ && ++n % 100 == 1 { print substr($0,1,135); fflush() }'; then
    grep -m10 -E '^FAILED:|: (fatal )?error:|undefined symbol|LoadError' build.log | cut -c 1-220 || true
    tail -16 build.log | cut -c 1-220
    exit 4
fi
bash "$here/stage.sh" "${stage[@]}"
