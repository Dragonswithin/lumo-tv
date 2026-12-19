// SPDX-License-Identifier: GPL-2.0-or-later
/* Only the low 188 MiB bank is available for U-Boot relocation. Linux
 * gets all three discontiguous ranges from the very same board tree. */
#include <fdtdec.h>
#include <init.h>
#include <hang.h>
#include <asm/global_data.h>
#include <linux/errno.h>
#include <linux/libfdt.h>

DECLARE_GLOBAL_DATA_PTR;

int board_init(void)
{
	gd->bd->bi_boot_params = 0x100;
	return 0;
}

int dram_init(void)
{
	return fdtdec_setup_mem_size_base();
}

int dram_init_banksize(void)
{
	return fdtdec_setup_memory_banksize();
}

#ifndef CONFIG_XPL_BUILD
/* The launcher supplies fresh random bytes in disposable memory on each
 * cold start. They never enter the boot image or its manifest. Linux
 * removes this property from the device tree after consuming it. */
int ft_board_setup(void *fdt, struct bd_info *bd)
{
	u8 *seed = (u8 *)0x1010;
	int node = fdt_path_offset(fdt, "/chosen");
	int rc;

	if (node < 0 || !memchr_inv(seed, 0, 64))
		return -EINVAL;
	rc = fdt_setprop(fdt, node, "rng-seed", seed, 64);
	memset(seed, 0, 64);
	return rc;
}
#endif

void reset_cpu(void)
{
	/* No reset or power control on the lab card. */
	hang();
}
