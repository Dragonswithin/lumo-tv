// SPDX-License-Identifier: GPL-2.0-or-later
/* U-Boot binding for the simulator's SDHCI host. MMC writes are compiled out. */
#include <dm.h>
#include <sdhci.h>

struct lab_slot {
	struct mmc_config config;
	struct mmc card;
};

static int lab_card_bind(struct udevice *dev)
{
	struct lab_slot *slot = dev_get_plat(dev);

	return sdhci_bind(dev, &slot->card, &slot->config);
}

static int lab_card_probe(struct udevice *dev)
{
	struct lab_slot *slot = dev_get_plat(dev);
	struct sdhci_host *host = dev_get_priv(dev);
	struct mmc_uclass_priv *bus = dev_get_uclass_priv(dev);
	int ret;

	host->name = dev->name;
	host->ioaddr = dev_read_addr_ptr(dev);
	if (!host->ioaddr)
		return -EINVAL;
	ret = mmc_of_parse(dev, &slot->config);
	if (ret)
		return ret;
	slot->card.dev = dev;
	slot->card.priv = host;
	host->mmc = &slot->card;
	bus->mmc = &slot->card;
	ret = sdhci_setup_cfg(&slot->config, host, 52000000, 400000);
	if (ret)
		return ret;
	return sdhci_probe(dev);
}

static const struct udevice_id lab_card_match[] = {
	{ .compatible = "lumo,qemu-sdhci" },
	{}
};

U_BOOT_DRIVER(lumo_card) = {
	.name = "lumo_card",
	.id = UCLASS_MMC,
	.of_match = lab_card_match,
	.ops = &sdhci_ops,
	.bind = lab_card_bind,
	.probe = lab_card_probe,
	.priv_auto = sizeof(struct sdhci_host),
	.plat_auto = sizeof(struct lab_slot),
};
