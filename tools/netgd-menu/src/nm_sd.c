#include <stdio.h>
#include <string.h>
#include "nm_sd.h"
#include "ngdev.h"

void nm_sd_init(nm_sd_t *sd, const ng_fwinfo_t *fw)
{
    memset(sd, 0, sizeof *sd);
    sd->mode = (fw->caps & FW_CAP_SDW) ? NM_SD_ARM : NM_SD_DIRECT;
}

static int dev_up(nm_sd_t *sd)
{
    if (sd->dev_ok) return 0;
    if (ngdev_init() != 0) return -1;   /* bounded (dev_kos.c: IDENTIFY first, 3 s) */
    sd->dev_ok = 1;
    return 0;
}

static int arm(nm_sd_t *sd, uint32_t now, char *why, size_t whyn)
{
    ng_sdwinfo_t in;
    uint8_t sense = 0;
    int ok;
    sd->arms++;
    ok = fw_sdw_arm(NM_SD_ARM_TIMEOUT_S, &sense) == 0;
    /* every failure below DISARMs, whatever ARM answered: the firmware may still hold an older session (a keepalive INFO
       that failed once), and a session left armed would make it refuse the launch's 52 82.  DISARM of nothing is a no-op. */
    if (fw_sdw_info(&in) != 0) {
        fw_sdw_disarm();
        if (ok) snprintf(why, whyn, "SD card not available (ARM failed: no INFO answer)");
        else snprintf(why, whyn, "SD card not available (ARM failed: sense %u)", (unsigned)sense);
        return -1;
    }
    if (!(in.flags & FW_SDW_INFO_ARMED)) {
        fw_sdw_disarm();
        snprintf(why, whyn, "SD card not available (ARM failed: why=%u%s)", (unsigned)in.why,
                 (in.flags & FW_SDW_INFO_CARD) ? "" : ", no card");
        return -1;
    }
    sd->armed = 1;
    sd->info_at = now;
    /* KOS g1ata has no time limits: device 1 must answer before it is let at it (every ARM: it was closed in between) */
    if (ngdev_probe_slave(NM_SD_PROBE_MS) != 0 || dev_up(sd) != 0) {
        nm_sd_end(sd);
        snprintf(why, whyn, "SD card not available (ARM: device 1 silent)");
        return -1;
    }
    ngblk_check_fnv = 0;                                /* b4: no per-write check value (the menu never writes anyway) */
    ngdev_use_dma = 0;                                  /* b4's device 1 is PIO only */
    return 0;
}

int nm_sd_open(nm_sd_t *sd, uint32_t now, char *why, size_t whyn)
{
    if (sd->mode == NM_SD_DIRECT) {
        if (dev_up(sd) != 0) { snprintf(why, whyn, "no disk (device 1 did not answer)"); return -1; }
        return 0;
    }
    if (sd->armed) return 0;
    return arm(sd, now, why, whyn);
}

int nm_sd_keepalive(nm_sd_t *sd, uint32_t now, char *why, size_t whyn)
{
    ng_sdwinfo_t in;
    if (sd->mode == NM_SD_DIRECT) return 0;
    if (sd->armed && (uint32_t)(now - sd->info_at) < NM_SD_INFO_MS) return 0;
    if (sd->armed) {
        if (fw_sdw_info(&in) == 0 && (in.flags & FW_SDW_INFO_ARMED)) { sd->info_at = now; return 0; }
        sd->armed = 0;                                  /* ended by the firmware (timeout, ...) or no answer: ARM again */
        sd->rearms++;
    }
    return arm(sd, now, why, whyn);
}

void nm_sd_end(nm_sd_t *sd)
{
    if (sd->mode != NM_SD_ARM || !sd->armed) return;
    fw_sdw_disarm();                                    /* a failure leaves it to the firmware's timeout / the next reset */
    sd->armed = 0;
    sd->ends++;
}
