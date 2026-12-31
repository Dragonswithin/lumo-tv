#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Inputs live only in the private build directory.
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
v=arm-linux-gnueabihf
root=$PWD/sysroot
p=$root/usr/lib/$v
h=$root/usr/include
cc=(clang --target="$v" -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard
    --sysroot="$root" --gcc-toolchain="$root/usr" -fuse-ld=lld
    -std=gnu11 -Os -fPIE -ffunction-sections -fstack-protector-strong
    -D_FORTIFY_SOURCE=2 -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack
    -s -Wall -Wextra -Werror -Wno-unused-parameter)
src=$here/runtime
# Embed the isolated-world script in the verified viewer, outside the app.
python3 -B - "$src" <<'PY'
import json, pathlib, sys
for name in ("login", "navigation", "motion", "keyboard"):
    content = (pathlib.Path(sys.argv[1]) / (name + ".js")).read_text(encoding="utf-8")
    pathlib.Path(name + ".h").write_text(json.dumps(content) + "\n", encoding="ascii")
PY
"${cc[@]}" -static "$src/launch.c" "$src/filter.c" -o launch -lseccomp
"${cc[@]}" -pie "$src/relay.c" -o relay
# The libraries in the programs below get their random numbers from random.c.
random=("$src/random.c" -Wl,--export-dynamic-symbol=getrandom,--export-dynamic-symbol=getentropy)
"${cc[@]}" -I"$PWD" -I"$h/glib-2.0" -I"$h/wpe-1.0" -I"$h/wpe-webkit-2.0" \
    -I"$h/wpe-webkit-2.0/wpe-platform" -I"$h/libsoup-3.0" -I"$p/glib-2.0/include" \
    -Wl,-rpath-link,"$p" -Wl,-rpath-link,"$PWD/mini/usr/lib/$v" -pie "$src/view.c" "${random[@]}" \
    -o view -L"$p" -lWPEWebKit-2.0 -lgobject-2.0 -lglib-2.0 -lgio-2.0 -lsoup-3.0
# The two processes of WebKit that have the library ready before the view asks for them.
"${cc[@]}" -Wl,-rpath-link,"$p" -Wl,-rpath-link,"$PWD/mini/usr/lib/$v" -pie "$src/worker.c" \
    "${random[@]}" -o worker -L"$p" -lWPEWebKit-2.0
bash "$here/movie/build.sh"
case "${LUMO_WEB_GPU:-off}" in
    off) ;;
    window)
        bash "$here/gpu/build.sh" window
        bash "$here/gpu/webgl/build.sh" webgl ;;
    *) echo 'LUMO_WEB_GPU must be off or window.' >&2; exit 2 ;;
esac
