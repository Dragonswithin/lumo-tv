// SPDX-License-Identifier: GPL-2.0-only
/* Four-core startup for the isolated Lumo SX7 model with the lab device tree. */
#include <linux/clocksource.h>
#include <linux/init.h>
#include <linux/of_address.h>
#include <linux/sched_clock.h>
#include <linux/io.h>
#include <linux/smp.h>
#include <asm/mach/arch.h>
#include <asm/smp_scu.h>
#include "platsmp.h"

static void __iomem *counter;

static u64 notrace lumo_cycles(void)
{
	return ~readl_relaxed(counter);
}

static int __init lumo_clock_init(struct device_node *node)
{
	const unsigned int rate = 200000000;
	int rc;

	counter = of_iomap(node, 0);
	if (!counter)
		return -ENXIO;
	rc = clocksource_mmio_init(counter, "sx7-counter", rate, 350, 32,
				    clocksource_mmio_readl_down);
	if (rc)
		iounmap(counter);
	else
		sched_clock_register(lumo_cycles, 32, rate);
	return rc;
}
TIMER_OF_DECLARE(lumo_sx7, "lumo,sx7-clocksource", lumo_clock_init);

static void __init lumo_prepare_cpus(unsigned int max_cpus)
{
	void __iomem *scu = ioremap(0xf2100000, SZ_256);
	void __iomem *pen = ioremap(0xf502415c, 4);
	phys_addr_t entry = __pa_symbol(versatile_secondary_startup);

	if (scu && pen && IS_ALIGNED(entry, 16)) {
		scu_enable(scu);
		writel(entry, pen);
		dsb(sy);
		sev();
	}
	if (pen)
		iounmap(pen);
	if (scu)
		iounmap(scu);
}

static const struct smp_operations lumo_smp __initconst = {
	.smp_prepare_cpus = lumo_prepare_cpus,
	.smp_secondary_init = versatile_secondary_init,
	.smp_boot_secondary = versatile_boot_secondary,
};

static const char *const lumo_match[] __initconst = {
	"lumo,sim-sx7",
	NULL,
};

DT_MACHINE_START(LUMOSX7_DT, "Lumo virtual SX7")
	.dt_compat = lumo_match,
	.smp = smp_ops(lumo_smp),
MACHINE_END
