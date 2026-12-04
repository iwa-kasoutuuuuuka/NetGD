/* netgd-ogfput, KOS: ogp_dev.packet on the primary (GD-ROM) device. */
#ifndef NETGD_OGFPUT_ATA_KOS_H
#define NETGD_OGFPUT_ATA_KOS_H
#include <stdint.h>
int ata_kos_packet(void *ctx, const uint8_t cdb[12], int dir, uint8_t *buf, uint32_t len, uint32_t *got,
                   uint8_t *err, uint32_t timeout_ms);
uint32_t ata_kos_bus_enable(void);
#endif
