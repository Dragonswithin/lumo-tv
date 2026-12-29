#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Private build only. No ARM execution, target selection or file transfer.
set -euo pipefail
umask 077
ulimit -c 0
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
unset FFREPORT
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../../..")
scratch=$(realpath -e -- "${TMPDIR:?Use the foreground project scratch wrapper.}")
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
for target in decoded clip.h264; do
    [[ ! -e $scratch/$target && ! -L $scratch/$target ]] || exit 2
done
sources=$(realpath -e -- "${LUMO_SOURCES:-$repo/sources}")
export SYSROOT
sdk=${LUMO_WEB_SDK:-$scratch/sdk}
if [[ -z ${LUMO_WEB_SDK:-} && -d $scratch/sysroot ]]; then sdk=$scratch; fi
SYSROOT=$(realpath -e -- "$sdk/sysroot")
[[ -f $SYSROOT/usr/lib/arm-linux-gnueabihf/libseccomp.a ]] ||
    { echo "Set LUMO_WEB_SDK to the existing private Web SDK directory." >&2; exit 2; }
work=$(mktemp -d "$scratch/decode.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"

local_archive() {
    local sha bytes url file
    read -r sha bytes url < <(grep "/$2" "$repo/tools/$1.lock")
    file="$sources/${url##*/}"
    [[ -f $file && $(stat -Lc %s "$file") == "$bytes" ]] || exit 2
    echo "$sha  $file" | sha256sum --strict --check --quiet || exit 2
    printf '%s\n' "$file"
}

# Use the pinned host encoder and the same H.264 source as the isolated
# software decoder. Each access unit starts with an AUD and its start code.
host=$(local_archive jellyfin 'jellyfin-ffmpeg_')
source=$(local_archive sources 'ffmpeg-[0-9]')
arm=$(local_archive sources 'rust-std-[0-9].*armv7-unknown-linux-musleabihf')
bsdtar -xf "$host" --no-same-owner ffmpeg
./ffmpeg -nostdin -v error -cpuflags 0 -filter_threads 1 -f lavfi \
    -i "testsrc2=size=320x180:rate=24" -frames:v 12 -an -threads:v 1 \
    -vf "scale=in_color_matrix=bt601:out_color_matrix=bt709:flags=bitexact+accurate_rnd" \
    -pix_fmt yuv420p -color_range tv -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
    -c:v libx264 -x264-params "aud=1:bframes=0:keyint=12:scenecut=0:asm=0" \
    -qp 18 -preset veryfast -f h264 clip.h264
python3 -BI - <<'PY'
import hashlib
from pathlib import Path
import re

clip = Path("clip.h264").read_bytes()
if hashlib.sha256(clip).hexdigest() != "80d2baae9624f6cd5c47505c10962de885bb46505bfc2d1eacedef296d9a4cca":
    raise SystemExit("generated clip differs from the reviewed test vector")
starts = [m.start() for m in re.finditer(b"\0\0\0\1\x09", clip)]
if len(starts) != 12 or starts[0] != 0 or len(clip) > 256 * 1024:
    raise SystemExit("unexpected H.264 fixture")
numbers = lambda items: ",".join(map(str, items))
Path("fixture.h").write_text(
    f"enum {{ CLIP_BYTES = {len(clip)} }};\n"
    "static const int offsets[] = {" + numbers(starts + [len(clip)]) + "};\n"
    "static const uint8_t digest[] = {" + numbers(hashlib.sha256(clip).digest()) + "};\n")
PY

# Check the exact fixture code with the host decoder and compare every
# plane against an independent raw decode by the pinned FFmpeg executable.
flags=(-std=gnu11 -O2 -ffunction-sections -fdata-sections -fstack-protector-strong
       -Wall -Wextra -Werror -I"$work")
files=("$here/decoded.c" "$repo/cast/codec.c" "$repo/web/runtime/filter.c")
cc "${flags[@]}" "${files[@]}" -o check -lavcodec -lavutil -lseccomp
./ffmpeg -nostdin -v error -f h264 -i clip.h264 -pix_fmt yuv420p -f rawvideo reference.yuv
# Linux 3.10 has no rseq. On newer hosts glibc registers rseq before
# entering main, then aborts if a new thread sees the offline filter.
GLIBC_TUNABLES=glibc.pthread.rseq=0 python3 -BI - <<'PY'
import hashlib
from pathlib import Path
import struct
import subprocess

clip = Path("clip.h264").read_bytes()
frames = Path("reference.yuv").read_bytes()
size = 320 * 180 * 3 // 2
header = struct.pack("<HHBB", 320, 180, 0, 0)
expected = b"".join(header + frames[i:i+size] for i in range(0, len(frames), size))
digest = hashlib.sha256(expected).hexdigest()
if digest != "b178cb936c8babd65f106bbd3f7c47769351bdcf7b33aefee19d35ddbeff2bf1":
    raise SystemExit("reference decode differs from the reviewed test vector")
if len(frames) != size * 12 or len(set(frames[i:i+size] for i in range(0, len(frames), size))) != 12:
    raise SystemExit("expected twelve distinct frames")
for data, status in [(clip, 0), (clip[:-1], 3), (clip + b"x", 3), (b"x" + clip[1:], 3)]:
    r = subprocess.run(["./check"], input=data, stdout=subprocess.PIPE, timeout=15)
    if r.returncode != status or r.stdout != (expected if not status else b""):
        raise SystemExit(f"decoder check failed with status {r.returncode}, {len(r.stdout)} bytes")
print("Host matched 12 BT.709 pictures, 1,036,872 bytes. Rejected all three changed inputs.")
print("Expected stdout SHA-256", digest)
PY

# The filter needs ARM glibc. Use the same ABI for FFmpeg and the fixture.
# This SDK's static libm expects __mulbitint3, absent in its GCC 15.
# Supply just the portable hard-float fma routine from the pinned ARM
# toolchain. Its only imports are scalbn and an ARM integer conversion.
bsdtar -xOf "$arm" '*/self-contained/libc.a' >musl.a
llvm-ar x musl.a fma.lo
mkdir source
bsdtar -xf "$source" -C source --strip-components=1 --no-same-owner
cat >armcc <<'ARMCC'
#!/usr/bin/env bash
set -eu
exec clang --target=arm-linux-gnueabihf --sysroot="$SYSROOT" --gcc-toolchain="$SYSROOT/usr" \
    -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard -fuse-ld=lld -Wno-unused-command-line-argument "$@"
ARMCC
chmod 700 armcc
(
    cd source
    ./configure --disable-doc --disable-autodetect --disable-programs --disable-network \
        --disable-avdevice --disable-avformat --disable-avfilter --disable-swscale \
        --disable-swresample --disable-everything --enable-decoder=h264 \
        --enable-static --disable-shared --disable-debug --enable-pthreads \
        --enable-cross-compile --arch=arm --cpu=cortex-a9 --enable-neon --target-os=linux \
        --cc=../armcc --ld=../armcc --ar=llvm-ar --ranlib=llvm-ranlib --strip=llvm-strip --nm=llvm-nm \
        --extra-cflags='-ffunction-sections -fdata-sections -fno-ident' >../configure.log
    make -s -j"${CARGO_BUILD_JOBS:-4}" libavcodec/libavcodec.a libavutil/libavutil.a
)
./armcc "${flags[@]}" -I"$work/source" -ffile-prefix-map="$repo=/lumo" -static \
    -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack -s "${files[@]}" -o decoded \
    source/libavcodec/libavcodec.a source/libavutil/libavutil.a -lseccomp -pthread \
    -Wl,--defsym=__fma=fma fma.lo -lm
readelf -hW decoded >header
grep -q 'Machine:.*ARM' header && grep -q 'hard-float ABI' header || exit 4
readelf -lWd decoded >link
if grep -Eq 'INTERP|NEEDED' link; then exit 4; fi
chmod 700 decoded
ln -- clip.h264 "$scratch/clip.h264"
ln -- decoded "$scratch/decoded" || { rm -f -- "$scratch/clip.h264"; exit 1; }
echo 'Generated clip.h264 and a static ARM decoded fixture in TMPDIR.'
