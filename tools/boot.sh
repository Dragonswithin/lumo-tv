#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run in the disposable build namespace.
set -euo pipefail
src=/build/uboot
obj=/build/ubobj
mkdir -p "$src" "$obj"
bsdtar -xf /sources/u-boot_2025.01.orig.tar.bz2 --strip-components=1 -C "$src"
patch -s -d "$src" -p1 -F0 -f < /m60/base/uboot-const.patch
mkdir -p "$src/board/lumo/m60"
sed -i '/^config TARGET_VEXPRESS_CA9X4/e cat /m60/uboot/target; echo' "$src/arch/arm/Kconfig"
echo 'source "board/lumo/m60/Kconfig"' >> "$src/arch/arm/Kconfig"
sed -i '/^dtb-$(CONFIG_TARGET_VEXPRESS_CA9X4)/i dtb-$(CONFIG_TARGET_LUMO_M60) += lumo-m60.dtb' "$src/arch/arm/dts/Makefile"
cp /m60/uboot/{Kconfig,Makefile,board.c,spl.c} /m60/base/loader-mmc.c "$src/board/lumo/m60/"
cp /m60/uboot/lumo_m60.h "$src/include/configs/"
cp /m60/uboot/defconfig "$src/configs/lumo_m60_defconfig"
cp /m60/uboot/m60.env "$obj/"
cp /m60/board.dts "$src/arch/arm/dts/lumo-m60.dts"
cp /m60/base/sx7.dts "$src/arch/arm/dts/sx7.dts"
export ARCH=arm CROSS_COMPILE=arm-none-eabi-
make -s -C "$src" O="$obj" lumo_m60_defconfig
for needed in ENV_IS_NOWHERE SPL_LEGACY_IMAGE_CRC_CHECK FIT SHA256 NO_NET; do
    grep -Fxq "CONFIG_$needed=y" "$obj/.config" || { echo "Missing $needed" >&2; exit 1; }
done
if grep -E '^CONFIG_(CMD_SAVEENV|ENV_IS_IN_MMC|MMC_WRITE|CMD_NET|BOOTSTD|EFI_LOADER|NET)=y' "$obj/.config"; then
    echo 'Unexpected U-Boot feature' >&2
    exit 1
fi
make -s -C "$src" O="$obj" -j"$JOBS"
install -m 400 "$obj"/{spl/u-boot-spl.bin,u-boot.img} /products/
