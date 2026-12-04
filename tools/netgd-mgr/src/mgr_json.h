/* A growable text buffer, a small JSON writer and a small JSON reader (for request bodies). */
#ifndef MGR_JSON_H
#define MGR_JSON_H
#include <stdint.h>
#include <stddef.h>

typedef struct {
    char *p;
    size_t len, cap;
    int oom;                    /* an allocation failed: the text is cut */
} mgr_buf_t;

void buf_init(mgr_buf_t *b);
void buf_free(mgr_buf_t *b);
void buf_reset(mgr_buf_t *b);
void buf_put(mgr_buf_t *b, const char *s, size_t n);
void buf_puts(mgr_buf_t *b, const char *s);
void buf_printf(mgr_buf_t *b, const char *fmt, ...);
char *buf_steal(mgr_buf_t *b);  /* the NUL-terminated text (malloc'd); the buffer is empty afterwards */

#define JW_DEPTH 12
typedef struct {
    mgr_buf_t *b;
    int depth;
    char kind[JW_DEPTH];        /* '{' or '[' */
    uint8_t n[JW_DEPTH];        /* members written at this level (0 / 1+) */
} jw_t;

void jw_init(jw_t *j, mgr_buf_t *b);
/* key: the member name inside an object, NULL inside an array or at the top */
void jw_obj(jw_t *j, const char *key);
void jw_arr(jw_t *j, const char *key);
void jw_end(jw_t *j);
void jw_finish(jw_t *j);        /* close everything still open */
void jw_str(jw_t *j, const char *key, const char *v);   /* v NULL -> null */
void jw_strn(jw_t *j, const char *key, const char *v, size_t n);
void jw_int(jw_t *j, const char *key, long long v);
void jw_u64(jw_t *j, const char *key, uint64_t v);
void jw_bool(jw_t *j, const char *key, int v);
void jw_null(jw_t *j, const char *key);
void jw_hex(jw_t *j, const char *key, uint32_t v);      /* "%08X" */
void jw_raw(jw_t *j, const char *key, const char *json);/* pre-rendered value; NULL -> null */
void json_escape(mgr_buf_t *b, const char *s, size_t n);

/* Reader: find a member of the TOP-LEVEL object of `json` (len bytes).
   jr_str: 1 found (a string, unescaped into out; -1 if it does not fit or is not a string), 0 absent.
   jr_bool: 1 found (*v set; true/false/0/1), 0 absent, -1 wrong type.
   jr_strs: an array of strings: calls cb(ctx, i, s) for each; returns the count, 0 absent, -1 wrong type. */
int jr_valid_object(const char *json, size_t len);
int jr_str(const char *json, size_t len, const char *key, char *out, size_t n);
int jr_bool(const char *json, size_t len, const char *key, int *v);
int jr_strs(const char *json, size_t len, const char *key, int (*cb)(void *ctx, int i, const char *s), void *ctx);
/* a string member of any length (malloc'd, NUL-terminated, *outlen set); 1 / 0 / -1 as jr_str */
int jr_str_alloc(const char *json, size_t len, const char *key, char **out, size_t *outlen);

#endif
