/* Helpers shared by mgr_sd.c and mgr_image.c (all with g_sd held unless noted). */
#ifndef MGR_SDUTIL_H
#define MGR_SDUTIL_H
#include <stdint.h>
#include "mgr.h"
#include "ff.h"

int sd_begin(mgr_resp_t *rs);                   /* busy check, take g_sd, ensure the session; 0 = go on (g_sd held) */
int sd_path(mgr_req_t *rq, mgr_resp_t *rs, const char *key, char *norm, size_t n);
int sd_path_str(const char *raw, mgr_resp_t *rs, char *norm, size_t n);
int sd_kind(const char *norm, FILINFO *fno);    /* 1 dir, 2 file, 0 absent, -1 error */
int sd_guard(mgr_resp_t *rs, const char *norm, int op, int force, int *needs_cfg_approval);
void sd_io_error(mgr_resp_t *rs, const char *msg, int fr);
int sd_body_crc(mgr_req_t *rq, mgr_resp_t *rs);
int sd_unlink_file(const char *fat);            /* FRESULT */
uint32_t parse_hex32(const char *s, int *ok);
/* 0 ok, NG_E_STOP, or an NG error; *by_fw: NetGD's VERIFY was used */
int sd_file_crc(const char *fat, uint32_t *size, uint32_t *crc, int *by_fw, mgr_job_t *jb, uint64_t base);
uint8_t *sd_iobuf(void);                        /* 256 KiB, 32-byte aligned */
#define SD_IOBUF_BYTES (256u * 1024u)
void sd_cache(void);

#endif
