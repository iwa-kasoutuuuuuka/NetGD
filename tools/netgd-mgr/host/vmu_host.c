/* Host build: eight VMUs in RAM (plugged in / out through /api/test/vmu), with the vmuapi.h hooks. */
#include <stdio.h>
#include <string.h>
#include <pthread.h>
#include "mgr_vmuplat.h"
#include "vmuapi.h"
#include "vmucore.h"
#include "host.h"

static struct { int present; uint8_t img[VMU_IMAGE_SIZE]; uint32_t crc; } v[8];
static int reported[8];
static pthread_mutex_t core;
static int inited;

void vmuplat_init(void)
{
    pthread_mutexattr_t a;
    if (inited) return;
    pthread_mutexattr_init(&a);
    pthread_mutexattr_settype(&a, PTHREAD_MUTEX_RECURSIVE);
    pthread_mutex_init(&core, &a);
    inited = 1;
}

void vmuapi_core_lock(void) { vmuplat_init(); pthread_mutex_lock(&core); }
void vmuapi_core_unlock(void) { pthread_mutex_unlock(&core); }

void vmuapi_timestamp(uint8_t ts[8]) { vc_encode_timestamp(ts, 2026, 12, 4, 12, 0, 0, 4); }

int host_vmu_insert(int s, int format)
{
    uint8_t ts[8];
    if (s < 0 || s > 7) return -1;
    vmuapi_core_lock();
    memset(v[s].img, 0, sizeof v[s].img);
    vmuapi_timestamp(ts);
    if (format) vc_format(v[s].img, ts);
    v[s].crc = vc_crc32(v[s].img, VMU_IMAGE_SIZE);
    v[s].present = 1;
    vmuapi_core_unlock();
    return 0;
}

void host_vmu_remove(int s)
{
    if (s >= 0 && s < 8) v[s].present = 0;
}

int vmuapi_slot(int s, vmuapi_slot_t *info, uint8_t *img)
{
    vmuapi_core_lock();
    info->present = v[s].present;
    info->readable = v[s].present;
    info->crc = v[s].crc;
    if (img && v[s].present) memcpy(img, v[s].img, VMU_IMAGE_SIZE);
    vmuapi_core_unlock();
    return 0;
}

int vmuplat_commit(int s, const uint8_t *img, uint32_t base_crc, int *blocks, uint32_t *new_crc, const char **err)
{
    int n = 0;
    vmuapi_core_lock();
    *blocks = 0;
    *new_crc = v[s].crc;
    if (!v[s].present) { vmuapi_core_unlock(); *err = "no VMU"; return 404; }
    if (v[s].crc != base_crc) { vmuapi_core_unlock(); *err = "the VMU changed before writing"; return 412; }
    for (int b = 0; b < VMU_BLOCK_COUNT; b++)
        if (memcmp(v[s].img + b * VMU_BLOCK_SIZE, img + b * VMU_BLOCK_SIZE, VMU_BLOCK_SIZE)) n++;
    memcpy(v[s].img, img, VMU_IMAGE_SIZE);
    v[s].crc = vc_crc32(v[s].img, VMU_IMAGE_SIZE);
    *blocks = n;
    *new_crc = v[s].crc;
    *err = NULL;
    vmuapi_core_unlock();
    return 200;
}

uint32_t vmuplat_poll(void)
{
    uint32_t ch = 0;
    for (int s = 0; s < 8; s++)
        if (v[s].present != reported[s]) { reported[s] = v[s].present; ch |= 1u << s; }
    return ch;
}

void vmuplat_state(int s, int *present, int *have_crc, uint32_t *crc)
{
    *present = v[s].present;
    *have_crc = v[s].present;
    *crc = v[s].crc;
}
