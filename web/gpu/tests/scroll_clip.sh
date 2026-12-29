#!/bin/bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run under project_step.py on a host with Mesa, EGL and GLES2 headers.
set -euo pipefail
umask 077
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
gpu=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
out=$(mktemp -d "$scratch/scroll.XXXXXXXX")
trap 'rm -rf -- "$out"' EXIT
cd "$out"
ulimit -c 0
clang -O2 -Wall -Wextra -Werror -DLUMO_OFFSCREEN \
    -fsanitize=signed-integer-overflow -fsanitize-trap=signed-integer-overflow \
    "$gpu/surface.c" "$gpu/offscreen.c" "$gpu/tests/scroll_clip.c" -lEGL -lGLESv2 -o scroll
host=(env -i HOME="$out" TMPDIR="$out" EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1
      __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
      GALLIUM_DRIVER=llvmpipe LP_NUM_THREADS=1 MESA_SHADER_CACHE_DISABLE=true)
"${host[@]}" ./scroll
"${host[@]}" ./scroll --rgba
