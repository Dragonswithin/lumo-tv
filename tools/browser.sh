#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# The ARM runtime stays separate from the boot image and the app packages.
set -euo pipefail
dest=${1:?output directory}
mkdir -p browser
bsdtar -xf /sources/quickjs-*.tar.xz -C browser --strip-components=1 --no-same-owner --no-same-permissions
cd browser
cp LICENSE "$dest/QuickJS-LICENSE"
flags=(-Os -D_GNU_SOURCE "-DCONFIG_VERSION=\"$(cat VERSION)\"" -ffunction-sections -fdata-sections -fwrapv)
if [[ ${2:-} == host ]]; then
    compiler=(cc)
else
    compiler=(bash /tools/armcc.sh -DLUMO_GUEST)
fi
for name in quickjs dtoa libregexp libunicode cutils; do
    "${compiler[@]}" "${flags[@]}" -c "$name.c" -o "$name.o" &
    pids+=("$!")
done
for pid in "${pids[@]}"; do wait "$pid"; done
python3 -B -c 'import json, pathlib; print(json.dumps(pathlib.Path("/m60/web/document.js").read_text()))' >document.h
"${compiler[@]}" "${flags[@]}" -I. /m60/web/runtime.c quickjs.o dtoa.o libregexp.o libunicode.o cutils.o \
    -lm -pthread -o "$dest/browser"
llvm-strip "$dest/browser"
if [[ ${2:-} != host ]]; then
    if readelf -l "$dest/browser" | grep -q 'INTERP'; then
        echo 'The ARM browser must be static' >&2
        exit 1
    fi
    openssl dgst -sha256 -binary -out "$dest/browser.sha256" "$dest/browser"
fi
