// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * The SX7A reset stub delivers 6144 bytes. U-Boot's SPL_MMC_TINY plus
 * SDHCI exceeds that budget. Read only the first 512 KiB of the mboot
 * region using one aligned SDMA transfer. U-Boot SPL handles its normal
 * legacy header and CRC checks. U-Boot proper uses the full SDHCI driver.
 */
#include <init.h>
#include <image.h>
#include <sdhci.h>
#include <spl.h>

#define HOST ((void *)0xfb00a000)
#define MBOOT_SECTOR 14336
#define RCA (1 << 16)
#define R1 (SDHCI_CMD_RESP_SHORT | SDHCI_CMD_INDEX | SDHCI_CMD_CRC)
#define DEST (CONFIG_TEXT_BASE - sizeof(struct legacy_img_hdr))
#define WINDOW SDHCI_DEFAULT_BOUNDARY_SIZE

u32 spl_boot_device(void)
{
	return BOOT_DEVICE_BOARD;
}

void board_init_f(ulong dummy)
{
	/*
	 * The lab launcher places a marker in disposable DRAM outside the
	 * reset stub. Stop before touching the storage controller if absent.
	 * This catches a launch mistake. It cannot make a hardware boot safe.
	 */
	static const char marker[] = "Lumo M60 QEMU v1";
	const volatile u8 *ram = (const volatile u8 *)0x1000;
	int i;

	for (i = 0; i < sizeof(marker) - 1; ++i)
		if (ram[i] != marker[i])
			for (;;)
				asm volatile("wfe");
}

static int command(u8 index, u32 arg, u8 flags)
{
	u32 done = SDHCI_INT_RESPONSE;
	int i;

	if ((flags & SDHCI_CMD_DATA) ||
	    (flags & SDHCI_CMD_RESP_MASK) == SDHCI_CMD_RESP_SHORT_BUSY)
		done |= SDHCI_INT_DATA_END;

	writel(SDHCI_INT_ALL_MASK, HOST + SDHCI_INT_STATUS);
	writel(arg, HOST + SDHCI_ARGUMENT);
	writew(SDHCI_MAKE_CMD(index, flags), HOST + SDHCI_COMMAND);
	for (i = 0; i < 100000; ++i) {
		u32 status = readl(HOST + SDHCI_INT_STATUS);

		if (status & SDHCI_INT_ERROR_MASK)
			return -EIO;
		if ((status & done) == done)
			return 0;
	}
	return -ETIMEDOUT;
}

static int load_uboot(struct spl_image_info *image, struct spl_boot_device *device)
{
	const struct legacy_img_hdr *header = (void *)DEST;
	const u16 clk = (128 << SDHCI_DIVIDER_SHIFT) | SDHCI_CLOCK_INT_EN;
	u32 ocr = 0;
	int i;

	BUILD_BUG_ON(DEST % WINDOW);
	writeb(SDHCI_RESET_ALL, HOST + SDHCI_SOFTWARE_RESET);
	for (i = 0; i < 10000 && readb(HOST + SDHCI_SOFTWARE_RESET); ++i)
		;
	if (i == 10000)
		return -ETIMEDOUT;
	writeb(SDHCI_POWER_330 | SDHCI_POWER_ON, HOST + SDHCI_POWER_CONTROL);
	writeb(0xe, HOST + SDHCI_TIMEOUT_CONTROL);
	writew(clk, HOST + SDHCI_CLOCK_CONTROL);
	for (i = 0; i < 10000; ++i)
		if (readw(HOST + SDHCI_CLOCK_CONTROL) & SDHCI_CLOCK_INT_STABLE)
			break;
	if (i == 10000)
		return -ETIMEDOUT;
	writew(clk | SDHCI_CLOCK_CARD_EN, HOST + SDHCI_CLOCK_CONTROL);
	writel(SDHCI_INT_ALL_MASK, HOST + SDHCI_INT_ENABLE);
	if (command(MMC_CMD_GO_IDLE_STATE, 0, SDHCI_CMD_RESP_NONE))
		return -EIO;
	for (i = 0; i < 10000; ++i) {
		if (command(MMC_CMD_SEND_OP_COND, OCR_HCS | OCR_VOLTAGE_MASK,
			    SDHCI_CMD_RESP_SHORT))
			return -EIO;
		ocr = readl(HOST + SDHCI_RESPONSE);
		if (ocr & OCR_BUSY)
			break;
	}
	if (!(ocr & OCR_BUSY) || !(ocr & OCR_HCS))
		return -ENODEV;
	if (command(MMC_CMD_ALL_SEND_CID, 0, SDHCI_CMD_RESP_LONG | SDHCI_CMD_CRC) ||
	    command(MMC_CMD_SET_RELATIVE_ADDR, RCA, R1) ||
	    command(MMC_CMD_SELECT_CARD, RCA, R1 | SDHCI_CMD_RESP_SHORT_BUSY))
		return -EIO;

	writel(DEST, HOST + SDHCI_DMA_ADDRESS);
	writew(SDHCI_MAKE_BLKSZ(SDHCI_DEFAULT_BOUNDARY_ARG, 512), HOST + SDHCI_BLOCK_SIZE);
	writew(WINDOW / 512, HOST + SDHCI_BLOCK_COUNT);
	writew(SDHCI_TRNS_DMA | SDHCI_TRNS_BLK_CNT_EN | SDHCI_TRNS_ACMD12 |
	       SDHCI_TRNS_READ | SDHCI_TRNS_MULTI, HOST + SDHCI_TRANSFER_MODE);
	if (command(MMC_CMD_READ_MULTIPLE_BLOCK, MBOOT_SECTOR, R1 | SDHCI_CMD_DATA))
		return -EIO;
	if (!image_check_magic(header) || image_get_ep(header) != CONFIG_TEXT_BASE ||
	    image_get_load(header) != CONFIG_TEXT_BASE || !image_get_data_size(header) ||
	    image_get_data_size(header) > WINDOW - sizeof(*header))
		return -EINVAL;
	return spl_parse_image_header(image, device, header);
}

SPL_LOAD_IMAGE_METHOD("SX7A eMMC", 0, BOOT_DEVICE_BOARD, load_uboot);
