#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build the Cast renderer on its owner's machine. Leave only the three
# Lumo files as inputs for the receiver. Supply the same locked runtime,
# owner driver and Rust standard library as for web/gpu/build.sh.
set -euo pipefail
umask 077
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
root=$(realpath -e -- "$(dirname -- "$0")/..")
scratch=$(realpath -e -- "${TMPDIR:?Run in a private build step.}")
[[ $# == 0 && $(dirname -- "$scratch") == /var/tmp &&
    $(stat -c '%a:%u' "$scratch") == "700:$UID" &&
    ${LUMO_CAST_GPU:-} == "$scratch/gpu-cast" &&
    ! -e $LUMO_CAST_GPU && ! -L $LUMO_CAST_GPU &&
    ${LUMO_GPU_DRIVER:-} == /* && -f $LUMO_GPU_DRIVER && ! -L $LUMO_GPU_DRIVER ]] ||
    { echo 'Use a fresh private step, LUMO_CAST_GPU=$TMPDIR/gpu-cast and a regular driver file.' >&2; exit 2; }
work=$(mktemp -d "$scratch/cast-graphics.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
python3 -BI - "$root/web" <<'PY'
from pathlib import Path
import sys, concurrent.futures
web=Path(sys.argv[1])
sys.path.insert(0,str(web))
from fetch import fetch,unpack
Path("downloads").mkdir()
packages=('libc6_', 'libc6-dev_', 'linux-libc-dev_', 'libgcc-15-dev_', 'libgcc-s1_', 'libseccomp-dev_', 'libseccomp2_')
deps=[s for s in (web/"dependencies.lock").read_text().splitlines() if s and s.split('/')[-1].startswith(packages)]
assert len(deps)==len(packages),len(deps)
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    for f in pool.map(fetch, deps):
        unpack(f)
print("Verified",len(deps),"pinned cross-build inputs.")
PY
ln -s usr/lib sysroot/lib
mkdir -p mesa/include mini/usr/lib/arm-linux-gnueabihf
ln -s /usr/include/{EGL,GLES2,KHR} mesa/include/
ln -s "$LUMO_GPU_DRIVER" mini/usr/lib/arm-linux-gnueabihf/libEGL.so.1
# Use the same source and locked dependencies, building all three files
# from scratch twice. Neither output tree can include an owner library.
for pass in one two; do
    bash "$root/web/gpu/build.sh" cast
    mv -T -- gpu-cast "$pass"
done
for part in boot renderer liblumo_window.so; do
    cmp "one/$part" "two/$part"
done
mv -T -- one "$LUMO_CAST_GPU"
echo 'Both ARM Cast graphics builds agree.'
