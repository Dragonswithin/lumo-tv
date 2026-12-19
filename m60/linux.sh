#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run inside the disposable build namespace, with pinned Linux sources.
set -euo pipefail
export ARCH=arm LLVM=1 KBUILD_BUILD_USER=lumo KBUILD_BUILD_HOST=lab
export KBUILD_BUILD_TIMESTAMP="2026-12-18 00:00:00 UTC" KBUILD_BUILD_VERSION=1
mkdir src obj
bsdtar -xf /sources/linux-6.12.121.tar.xz --no-same-owner --no-same-permissions --strip-components 1 -C src
patch -s -d src -p1 -F0 -f < /m60/linux-mac.patch
machine=src/arch/arm/mach-versatile
install -m 644 /m60/base/lumo-sx7-linux.c "$machine/lumo-sx7.c"
printf '\n%s\n' 'obj-$(CONFIG_ARCH_VEXPRESS) += lumo-sx7.o' >> "$machine/Makefile"
sed -i '/^ENTRY(versatile_secondary_startup)/i .balign 16' "$machine/headsmp.S"
kernel_make() { make -s -C src O=/build/obj "$@"; }
kernel_make KCONFIG_ALLCONFIG=/m60/linux.config allnoconfig
while read -r opt; do
    [[ $opt != CONFIG_* ]] || grep -Fxq "$opt" obj/.config || { echo "Missing $opt" >&2; exit 1; }
done < /m60/linux.config
if grep -E '^CONFIG_(DEVMEM|MODULES|FW_LOADER|BLOCK|KEXEC|SWAP)=y' obj/.config; then
    echo 'Unexpected kernel feature' >&2
    exit 1
fi
kernel_make -j"$JOBS" Image
grep -Eq '^[0-9a-f]+0 T versatile_secondary_startup$' obj/System.map
install -m 400 obj/arch/arm/boot/Image obj/.config /products/
install -m 500 obj/scripts/dtc/dtc obj/usr/gen_init_cpio /products/
