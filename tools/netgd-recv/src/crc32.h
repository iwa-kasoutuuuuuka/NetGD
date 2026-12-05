#ifndef NG_CRC32_H
#define NG_CRC32_H
#include <stdint.h>
#include <stddef.h>

/* zlib-compatible, chainable: crc = ng_crc32(crc, data, n) starting from 0.
   The value is the finished CRC at every step, which is also what NETGD.CKP
   stores and what netgd-send writes to manifest.ngc. */
uint32_t ng_crc32(uint32_t crc, const void *data, size_t n);
/* the CRC of A then B from ng_crc32 of each and B's length (zlib crc32_combine) */
uint32_t ng_crc32_combine(uint32_t crc1, uint32_t crc2, uint64_t len2);

#define NG_FNV_INIT 2166136261u
uint32_t ng_fnv1a(uint32_t h, const void *data, size_t n);
#endif
