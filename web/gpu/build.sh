#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Local cross build only. The ARM driver is an input supplied by its
# owner. No file in the owner's locked /lib is modified or repackaged.
set -euo pipefail
umask 077
ulimit -c 0
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
root=$(realpath "$here/../..")
stop() { echo "$*" >&2; exit 2; }
[[ $# == 1 ]] || stop 'Specify window, cast or offscreen.'
case "$1" in
    window) output=gpu ;;
    offscreen) output=gpu-offscreen ;;
    cast) output=gpu-cast ;;
    *) stop 'Specify window, cast or offscreen.' ;;
esac
scratch=$(realpath -e -- "${TMPDIR:?Use a private build tree in /var/tmp.}")
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" &&
   "$(pwd -P)/" == "$scratch/"* && ! -e $output && ! -L $output ]] ||
    stop 'Build inside a fresh private tree in /var/tmp.'
[[ ${LUMO_GPU_DRIVER:-} == /* && -f $LUMO_GPU_DRIVER &&
   ${LUMO_GPU_LIB:-} == /* && -d $LUMO_GPU_LIB ]] ||
    stop 'Set absolute paths for LUMO_GPU_DRIVER and LUMO_GPU_LIB.'
driver=$(realpath -e -- "$LUMO_GPU_DRIVER")
lib=$(realpath -e -- "$LUMO_GPU_LIB")
sources=$(realpath -e -- "${LUMO_SOURCES:-$root/sources}")
cpu=armv7-unknown-linux-gnueabihf
read -r sum bytes url <"$root/tools/cast-media.lock"
std=${LUMO_GPU_RUST_STD:-$sources/${url##*/}}
rust=$(cut -d- -f3 <<< "${url##*/}")
[[ $(rustc --version) == "rustc $rust "* ]] || stop "The window adapter needs Rust $rust."
[[ -d $sources/vendor && -f $std && $(stat -Lc %s -- "$std") == "$bytes" ]] ||
    stop 'First run make fetch and make fetch-cast-media for the pinned compiler inputs.'
echo "$sum  $std" | sha256sum --quiet --strict --check
work=$(mktemp -d "$scratch/arm-graphics.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir "$work"/{lib,source,vendor,cargo,arm,bin}
for so in c.so.6 dl.so.2 gcc_s.so.1 m.so.6 pthread.so.0 rt.so.1 util.so.1; do
    [[ -f $lib/lib$so ]] || stop "Missing lib$so in LUMO_GPU_LIB."
    ln -s "$lib/lib$so" "$work/lib/lib${so%.*}"
done
[[ -f $lib/ld-linux-armhf.so.3 ]] || stop 'Missing locked loader.'
ln -s "$lib/ld-linux-armhf.so.3" "$work/lib/ld-linux-armhf.so.3"
bsdtar -xf "$std" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"

# Cargo incorporates absolute paths into code generation. Give each
# build the same private view of the source, dependencies and linker.
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    'directory = "/mnt/vendor"' >"$work/cargo/config.toml"
unshare --user --map-root-user --mount bash -euo pipefail -s \
    "$root" "$sources/vendor" "$work" "$cpu" "$1" <<'VIEW'
mount --bind "$1" "$3/source"
mount --bind "$2" "$3/vendor"
mount --rbind "$3" /mnt
cd /mnt/source
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
export CARGO_HOME=/mnt/cargo CARGO_TARGET_DIR=/mnt/target TMPDIR=/mnt
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUSTFLAGS="--sysroot /mnt/arm \
    -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 \
    -L native=/mnt/lib"
features=()
if [[ $5 == cast ]]; then features=(--features cast); fi
cargo build --offline --locked --quiet --release --target "$4" "${features[@]}" \
    --lib --manifest-path web/gpu/window/Cargo.toml
VIEW
bin="$work/bin"
install -m600 "$work/target/$cpu/release/liblumo_window.so" "$bin/"
install -m600 "$driver" "$bin/libMali.so"
v=arm-linux-gnueabihf
sdk=$PWD/sysroot
cc=(clang --target="$v" -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard
    --sysroot="$sdk" --gcc-toolchain="$sdk/usr" -fuse-ld=lld
    -std=gnu11 -Os -fPIE -ffunction-sections -fstack-protector-strong
    -ffile-prefix-map="$root=/lumo" -ffile-prefix-map="$scratch=/work"
    -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack -s -Wall -Wextra -Werror)
boot_flags=()
egl=(-lEGL -lGLESv2)
case "$1" in
    offscreen) boot_flags=(-DLUMO_OFFSCREEN) ;;
    cast) boot_flags=(-DLUMO_CAST_WINDOW); egl=(-l:libEGL.so.1) ;;
esac
# Preserve the launcher's role through stripping. A diagnostic launcher
# must not be mistaken for the one which requires a display lease.
"${cc[@]}" -D_FORTIFY_SOURCE=2 "${boot_flags[@]}" -static "$here/boot.c" \
    "$here/../runtime/filter.c" -lseccomp -o "$bin/boot" -x c - <<'MODE'
__attribute__((used, retain, section(".lumo_gpu")))
static const char mode[] =
#ifdef LUMO_OFFSCREEN
    "offscreen";
#elif defined(LUMO_CAST_WINDOW)
    "cast";
#else
    "window";
#endif
MODE

# The locked loader predates the modern ARM C startup objects. The
# renderer has its own entry, and links the owner's libc by SONAME.
render() {
    local name=$1
    shift
    "${cc[@]}" -I"$PWD/mesa/include" -fno-builtin -pie -nostartfiles \
        -Wl,-e,lumo_graphics -Wl,--allow-shlib-undefined "$here/surface.c" "$here/compositor.c" \
        "$@" -L"$PWD/mini/usr/lib/$v" "${egl[@]}" -L"$work/lib" \
        -l:ld-linux-armhf.so.3 -o "$bin/$name"
}
if [[ $1 == cast ]]; then
    render renderer -DEGL_NO_X11 -DLUMO_CAST_WINDOW
elif [[ $1 == window ]]; then
    render renderer
else
    render samples -DLUMO_OFFSCREEN -DLUMO_PIXELS "$here/offscreen.c"
    render timing -DLUMO_OFFSCREEN "$here/offscreen.c"
    "${cc[@]}" -static "$here/measure.c" -o "$bin/measure"
fi
python3 -B "$here/verify.py" "$1" "$bin"
# Only the receiver's own mounted image can supply the runtime driver.
if [[ $1 == cast ]]; then rm -- "$bin/libMali.so"; fi
mv -T -- "$bin" "$output"
