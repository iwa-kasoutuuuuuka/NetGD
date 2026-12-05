/* A stand-in for <kos.h> so that the vendored savemgr store.c (the real VMUs over maple) compiles on the PC against
   a scripted maple bus (test/test_store.c): the calls store.c makes, nothing else. */
#ifndef FAKE_KOS_H
#define FAKE_KOS_H
#include <stdint.h>
#include <time.h>

typedef struct { int depth; } mutex_t;
#define RECURSIVE_MUTEX_INITIALIZER { 0 }
static inline int mutex_lock(mutex_t *m) { m->depth++; return 0; }
static inline int mutex_unlock(mutex_t *m) { m->depth--; return 0; }

#define MAPLE_FUNC_MEMCARD 0x02000000u
#define MAPLE_FUNC_LCD     0x04000000u
#define MAPLE_EOK       0
#define MAPLE_ETIMEOUT  (-5)
typedef struct { uint32_t functions; } maple_devinfo_t;
typedef struct { maple_devinfo_t info; int port, unit; } maple_device_t;

maple_device_t *maple_enum_dev(int port, int unit);
int vmu_block_read(maple_device_t *dev, uint16_t blocknum, uint8_t *buffer);
int vmu_block_write(maple_device_t *dev, uint16_t blocknum, const uint8_t *buffer);

#ifdef _WIN32
static inline struct tm *fake_gmtime_r(const time_t *t, struct tm *out) { return gmtime_s(out, t) ? NULL : out; }
#define gmtime_r fake_gmtime_r
#endif

#endif
