/*
 * vmuapi — VMU の HTTP API (/api/vmu/... と /api/events) の中身。仕様は docs/dc-savemgr-spec.md の 6 章。
 *
 * KallistiOS にもソケットにも依存しない。HTTP の読み書きは呼ぶ側 (savemgr では httpd.c) がして、
 * 解釈済みの要求 (vmuapi_req_t) を vmuapi_handle に渡し、答え (vmuapi_resp_t) を送る。
 * ほかのソフト (netgd-mgr など) にそのまま組み込めるように、VMU の実物とのやりとりは下の「フック」だけにしてある。
 *
 * 書き込み (PUT / DELETE / POST copy) の流れ:
 *   1. HTTP のスレッド: If-Match (ETag) を確かめ、RAM 上で新しいイメージを組み立てて「許可待ち」にし、202 + id を返す。
 *   2. 画面のスレッド: vmuapi_pending() で見つけて、A で許可 → vmuapi_begin() → 実物に書く → vmuapi_finish()。
 *      B で拒否 → vmuapi_deny()。「この起動中は全部許可」(vmuapi_set_allow_all) なら確認なしで書く。
 *   3. PC: GET /api/events?id=N&wait=ミリ秒 で結果を待つ (200 完了 / 403 拒否 / 408 時間切れ / 412 版が違う ...)。
 * 許可待ちは同時に 1 つだけ (2 つ目は 409 busy)。
 */
#ifndef VMUAPI_H
#define VMUAPI_H

#include <stddef.h>
#include <stdint.h>

#define VMUAPI_SLOTS 8
#define VMUAPI_DEFAULT_TIMEOUT_MS 60000   /* 許可待ちの時間切れ */
#define VMUAPI_MAX_WAIT_MS 30000          /* /api/events の wait の上限 */
#define VMUAPI_MAX_BODY (128 * 1024 + 1024)   /* 受け取る本文の上限 (イメージ 128KB + 余裕) */

/* ---- 要求と答え ---- */
typedef struct {
    const char *method;       /* "GET" "HEAD" "PUT" "DELETE" "POST" */
    const char *path;         /* "/api/vmu/a1/file/NAME" (? より前。%XX はまだ戻していない) */
    const char *query;        /* ? より後 (NULL 可) */
    const char *headers;      /* ヘッダ全体 ("Name: value\r\n" の並び。要求行は含めても含めなくてもよい) */
    const uint8_t *body;
    size_t body_len;
} vmuapi_req_t;

typedef struct {
    int status;
    const char *ctype;
    char headers[256];        /* 足すヘッダ ("Name: value\r\n" の並び) */
    const void *body;         /* 次の vmuapi_handle を呼ぶまで有効 */
    size_t len;
} vmuapi_resp_t;

/* /api/vmu/... と /api/events なら答えを resp に入れて 1、それ以外の道なら 0 (呼ぶ側が 404 などを返す) */
int vmuapi_handle(const vmuapi_req_t *req, vmuapi_resp_t *resp);
/* /api/info 用: {<head>,"writable":true,"allowAll":...,"slots":[...]} を resp に (head は先頭のメンバー。カンマなし) */
void vmuapi_info(const char *head, vmuapi_resp_t *resp);

/* ---- 許可待ちの操作 ---- */
enum { VMUAPI_OP_PUT_FILE = 1, VMUAPI_OP_DELETE, VMUAPI_OP_IMAGE, VMUAPI_OP_COPY };
enum { VMUAPI_PENDING = 1, VMUAPI_RUNNING, VMUAPI_DONE, VMUAPI_DENIED, VMUAPI_TIMEOUT, VMUAPI_FAILED };

typedef struct {
    unsigned id;
    int kind;                 /* VMUAPI_OP_* */
    int state;                /* VMUAPI_PENDING ... */
    int slot;                 /* 書くスロット (0 = A1 ... 7 = D2) */
    int src_slot;             /* copy の元 (それ以外は -1) */
    char name[16];            /* ファイル名 (copy で複数なら先頭)。丸ごとなら空 */
    int files;                /* copy で写すファイル数 */
    int skipped;              /* copy で飛ばしたコピー禁止のファイル数 */
    int copy_protected;       /* 書くファイルがコピー禁止 */
    int overwrite;            /* 同じ名前のファイルを置き換える */
    int blocks;               /* 書き換わるブロック数 (組み立てたときの見積もり) */
    uint32_t base_crc;        /* 組み立てたときの書き先の版 (ETag)。書く直前にこれと同じか確かめる */
    uint32_t new_crc;         /* 書いた後の版 */
    int status;               /* HTTP の結果 (202 待ち、200、403、408、412、500 ...) */
    char error[64];
    uint64_t created_ms;
} vmuapi_op_t;

/* 画面のスレッドから */
int vmuapi_pending(vmuapi_op_t *out);         /* 許可待ちがあれば写して 1 (時間切れもここで調べる) */
uint32_t vmuapi_timeout_left_ms(const vmuapi_op_t *op);
const uint8_t *vmuapi_begin(unsigned id);     /* 許可: 書くイメージ (128KB) を返す。vmuapi_finish まで有効。もう待っていなければ NULL */
/* 書いた結果。status: 200 = 書けた、412 = 版が違う (差し替え)、500 = 書けない など。blocks = 書いたブロック数 */
void vmuapi_finish(unsigned id, int status, int blocks, uint32_t new_crc, const char *error);
void vmuapi_deny(unsigned id);
void vmuapi_set_allow_all(int on);            /* DC の上でだけ切り替える (HTTP からは変えられない) */
int vmuapi_allow_all(void);
void vmuapi_set_timeout_ms(uint32_t ms);
void vmuapi_notify(void);                     /* VMU の抜き差しなど: /api/events?since= を起こす */
const char *vmuapi_slot_name(int s);          /* "a1" ... */
const char *vmuapi_op_name(int kind);         /* "put_file" ... */

/* ---- フック (組み込む側が用意する) ---- */
typedef struct {
    int present;              /* VMU が挿さっている */
    int readable;             /* 読めた (img が有効) */
    uint32_t crc;             /* img の CRC32 (ETag) */
} vmuapi_slot_t;

/* スロット s の様子。img が NULL でなければ中身 (128KB) も写す (読んでいなければ読む)。0 か負 */
int vmuapi_slot(int s, vmuapi_slot_t *info, uint8_t *img);
void vmuapi_lock(void);                       /* 許可待ちの表を守る鍵 (HTTP と画面のスレッドの間) */
void vmuapi_unlock(void);
/* vmucore の関数は静的な作業領域を使うので、別のスレッドの vmucore と重ならないようにする鍵 (同じスレッドで重ねてかけられること) */
void vmuapi_core_lock(void);
void vmuapi_core_unlock(void);
uint64_t vmuapi_now_ms(void);
void vmuapi_sleep_ms(int ms);                 /* /api/events の待ちで呼ぶ (鍵は外してある) */
void vmuapi_timestamp(uint8_t ts[8]);         /* 今の日時 (VMU の BCD 形式) */

#endif
