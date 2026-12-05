#include "crc32.h"

static uint32_t table[256];
static int table_ready;

static void make_table(void)
{
    for (uint32_t i = 0; i < 256; i++) {
        uint32_t c = i;
        for (int k = 0; k < 8; k++) c = (c & 1) ? 0xEDB88320u ^ (c >> 1) : c >> 1;
        table[i] = c;
    }
    table_ready = 1;
}

uint32_t ng_crc32(uint32_t crc, const void *data, size_t n)
{
    const uint8_t *p = (const uint8_t *)data;
    if (!table_ready) make_table();
    crc = ~crc;
    while (n--) crc = table[(crc ^ *p++) & 0xFF] ^ (crc >> 8);
    return ~crc;
}

uint32_t ng_fnv1a(uint32_t h, const void *data, size_t n)
{
    const uint8_t *p = (const uint8_t *)data;
    while (n--) {
        h ^= *p++;
        h *= 16777619u;
    }
    return h;
}

/* zlib's crc32_combine (GF(2) matrix method): the CRC of A followed by B from crc(A), crc(B) and len(B), in about
   2 * 32 * log2(len2) matrix-vector steps instead of a pass over B (R231: the PUT routes check a range against
   X-CRC32 and then fold it into the running file CRC without reading it a second time). */
static uint32_t gf2_times(const uint32_t *mat, uint32_t vec)
{
    uint32_t sum = 0;
    while (vec) {
        if (vec & 1) sum ^= *mat;
        vec >>= 1;
        mat++;
    }
    return sum;
}

static void gf2_square(uint32_t *square, const uint32_t *mat)
{
    for (int n = 0; n < 32; n++) square[n] = gf2_times(mat, mat[n]);
}

static uint32_t shift_zeros(uint32_t crc1, uint64_t len2)
{
    uint32_t even[32], odd[32], row = 1;
    if (!len2) return crc1;
    odd[0] = 0xEDB88320u;                       /* the operator for one zero bit */
    for (int n = 1; n < 32; n++) { odd[n] = row; row <<= 1; }
    gf2_square(even, odd);                      /* two zero bits */
    gf2_square(odd, even);                      /* four zero bits */
    do {                                        /* apply len2 zero bytes to crc1 */
        gf2_square(even, odd);
        if (len2 & 1) crc1 = gf2_times(even, crc1);
        len2 >>= 1;
        if (!len2) break;
        gf2_square(odd, even);
        if (len2 & 1) crc1 = gf2_times(odd, crc1);
        len2 >>= 1;
    } while (len2);
    return crc1;
}

/* The operator "append len zero bytes" is linear: built as 32 columns once a length comes twice in a row (the PUT
   ranges are all 16 KiB but the last), so a repeated length costs one 32-step product; any other length is shifted
   directly (~2 log2(len) matrix squares).  Not thread-safe: netgd-mgr calls it with g_sd held. */
uint32_t ng_crc32_combine(uint32_t crc1, uint32_t crc2, uint64_t len2)
{
    static uint64_t op_len, last_len;
    static uint32_t op[32];
    if (!len2) return crc1;
    if (op_len != len2) {
        if (last_len != len2) { last_len = len2; return shift_zeros(crc1, len2) ^ crc2; }
        for (int n = 0; n < 32; n++) op[n] = shift_zeros(1u << n, len2);
        op_len = len2;
    }
    return gf2_times(op, crc1) ^ crc2;
}
