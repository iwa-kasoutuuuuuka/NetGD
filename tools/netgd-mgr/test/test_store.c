/* The vendored savemgr store.c (third_party/savemgr: the real VMUs over maple) against a scripted maple bus
   (test/fake_kos/kos.h): odd VMUs must cost a bounded number of maple calls and end as "present, not readable",
   never as a loop (HW 2026-12-05: an odd VMU in A2).
     dead      every block read times out (KOS vmu_block_read gives up after 100 ms)
     short     answers the first 128 blocks only (not a 128 KiB card)
     garbage   answers every block with noise (unformatted / not a VMU file system)
     flaky     every block fails twice, then answers
     other     a sub-device that is no memory card
     readonly  reads fine, every write fails
   What cannot be tested here: KOS's own maple scan (see main_kos.c and ng_maple_wait.h, ng_maple_wait_scan). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <kos.h>
#include "store.h"

enum { NONE = 0, GOOD, DEAD, SHORT, GARBAGE, FLAKY, OTHER, READONLY };
static struct { int mode; maple_device_t dev; uint8_t img[VMU_IMAGE_SIZE]; int fails[VMU_BLOCK_COUNT]; } bus[STORE_SLOTS];
static int reads, writes;
static int checks, fails_n;
#define CHECK(c) do { checks++; if (!(c)) { fails_n++; printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); } } while (0)

maple_device_t *maple_enum_dev(int port, int unit)
{
    int s;
    if (port < 0 || port > 3 || unit < 1 || unit > 2) return NULL;
    s = port * 2 + unit - 1;
    if (bus[s].mode == NONE) return NULL;
    bus[s].dev.port = port;
    bus[s].dev.unit = unit;
    bus[s].dev.info.functions = bus[s].mode == OTHER ? 0x00000100u : MAPLE_FUNC_MEMCARD | MAPLE_FUNC_LCD;
    return &bus[s].dev;
}

static int slot_of(maple_device_t *d) { return d->port * 2 + d->unit - 1; }

int vmu_block_read(maple_device_t *dev, uint16_t b, uint8_t *buf)
{
    int s = slot_of(dev);
    reads++;
    if (reads > 100000) { printf("FAIL: store.c does not stop reading\n"); exit(1); }
    if (b >= VMU_BLOCK_COUNT) return MAPLE_ETIMEOUT;
    switch (bus[s].mode) {
    case DEAD: return MAPLE_ETIMEOUT;
    case SHORT: if (b >= 128) return MAPLE_ETIMEOUT; break;
    case FLAKY: if (bus[s].fails[b]++ % 3 != 2) return MAPLE_ETIMEOUT; break;
    default: break;
    }
    memcpy(buf, bus[s].img + b * VMU_BLOCK_SIZE, VMU_BLOCK_SIZE);
    return MAPLE_EOK;
}

int vmu_block_write(maple_device_t *dev, uint16_t b, const uint8_t *buf)
{
    int s = slot_of(dev);
    writes++;
    if (writes > 100000) { printf("FAIL: store.c does not stop writing\n"); exit(1); }
    if (b >= VMU_BLOCK_COUNT || bus[s].mode == READONLY || bus[s].mode == DEAD) return MAPLE_ETIMEOUT;
    memcpy(bus[s].img + b * VMU_BLOCK_SIZE, buf, VMU_BLOCK_SIZE);
    return MAPLE_EOK;
}

static void plug(int s, int mode)
{
    uint8_t ts[8];
    memset(&bus[s], 0, sizeof bus[s]);
    bus[s].mode = mode;
    vc_encode_timestamp(ts, 2026, 12, 5, 12, 0, 0, 5);
    if (mode == GARBAGE) for (int i = 0; i < VMU_IMAGE_SIZE; i++) bus[s].img[i] = (uint8_t)(rand() >> 3);
    else vc_format(bus[s].img, ts);
}

int main(void)
{
    static uint8_t img[VMU_IMAGE_SIZE], img2[VMU_IMAGE_SIZE];
    int present, readable, r;
    uint32_t crc;

    /* nothing plugged in */
    CHECK(store_poll() == 0);
    CHECK(store_snapshot(0, img, &present, &readable, &crc) == ST_ERR_NO_VMU && !present && !readable && reads == 0);

    /* a good VMU in A1, plugged in while running: found by the next poll, read once, then served from RAM */
    plug(0, GOOD);
    CHECK(store_poll() == 1u && g_slot[0].present);
    CHECK(store_poll() == 0);
    CHECK(store_snapshot(0, img, &present, &readable, &crc) == 0 && present && readable && reads == VMU_BLOCK_COUNT);
    CHECK(vc_root_ok(img) && crc == vc_crc32(bus[0].img, VMU_IMAGE_SIZE));
    CHECK(store_snapshot(0, img, &present, &readable, &crc) == 0 && reads == VMU_BLOCK_COUNT);

    /* a second one in A2 that never answers a block: present, not readable, 3 reads a try, never more */
    plug(1, DEAD);
    CHECK(store_poll() == 2u && g_slot[1].present);
    reads = 0;
    CHECK(store_snapshot(1, img, &present, &readable, &crc) == ST_ERR_READ && present && !readable && reads == 3);
    CHECK(g_slot[1].load_error == ST_ERR_READ && !g_slot[1].loaded);
    CHECK(store_snapshot(1, NULL, &present, &readable, &crc) == ST_ERR_READ && reads == 6);
    CHECK(store_ensure(1, NULL, NULL) == ST_ERR_READ && reads == 9);
    /* ... and A1 next to it still works */
    CHECK(store_snapshot(0, img, &present, &readable, &crc) == 0 && readable && reads == 9);
    /* a write to the dead one is refused before anything is written */
    writes = 0;
    CHECK(store_commit_if(1, img, 0, NULL, NULL) == ST_ERR_READ && writes == 0);

    /* not a 128 KiB card: stops at the first block that does not answer */
    plug(2, SHORT);
    store_poll();
    reads = 0;
    CHECK(store_snapshot(2, img, &present, &readable, &crc) == ST_ERR_READ && present && !readable && reads == 128 + 3);

    /* noise: it is read (it is what the card holds), and vmucore says "not formatted" instead of walking it */
    plug(3, GARBAGE);
    store_poll();
    reads = 0;
    CHECK(store_snapshot(3, img, &present, &readable, &crc) == 0 && readable && reads == VMU_BLOCK_COUNT);
    CHECK(!vc_root_ok(img));

    /* every block answers at the third try: read all the same, in a bounded number of calls */
    plug(4, FLAKY);
    store_poll();
    reads = 0;
    CHECK(store_snapshot(4, img, &present, &readable, &crc) == 0 && readable && reads == 3 * VMU_BLOCK_COUNT);
    CHECK(vc_root_ok(img));

    /* a sub-device that is no memory card is not a VMU */
    plug(5, OTHER);
    CHECK(store_poll() == 0 && !g_slot[5].present);

    /* writes that fail: 3 tries for the first block, then the error; the copy is dropped, not trusted */
    plug(6, READONLY);
    store_poll();
    CHECK(store_snapshot(6, img, &present, &readable, &crc) == 0 && readable);
    memcpy(img2, img, sizeof img2);
    img2[10 * VMU_BLOCK_SIZE] ^= 0xFF;
    img2[20 * VMU_BLOCK_SIZE] ^= 0xFF;
    writes = 0;
    r = store_commit_if(6, img2, crc, NULL, NULL);
    CHECK(r == ST_ERR_WRITE && writes == 3 && !g_slot[6].loaded);

    /* swapped while the PC was deciding: the root block differs -> nothing is written */
    plug(7, GOOD);
    store_poll();
    CHECK(store_snapshot(7, img, &present, &readable, &crc) == 0);
    memcpy(img2, img, sizeof img2);
    img2[10 * VMU_BLOCK_SIZE] ^= 0xFF;
    bus[7].img[255 * VMU_BLOCK_SIZE + 0x30] ^= 0x01;       /* another card: another format date */
    writes = 0;
    CHECK(store_commit_if(7, img2, crc, NULL, NULL) == ST_ERR_REPLACED && writes == 0);

    /* pulled out: the poll says so, the copy is gone; plugged in again (a good one this time): read anew */
    bus[1].mode = NONE;
    CHECK(store_poll() == 2u && !g_slot[1].present && !g_slot[1].loaded && g_slot[1].load_error == 0);
    plug(1, GOOD);
    CHECK(store_poll() == 2u);
    reads = 0;
    CHECK(store_snapshot(1, img, &present, &readable, &crc) == 0 && readable && reads == VMU_BLOCK_COUNT);

    printf("%s: store %d checks, %d failed\n", fails_n ? "FAIL" : "OK", checks, fails_n);
    return fails_n ? 1 : 0;
}
