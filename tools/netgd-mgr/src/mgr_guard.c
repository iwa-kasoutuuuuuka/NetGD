/* Paths (spec 8) and the guard (spec 9), decided on the DC whatever the PC says.
   Comparisons go through netgd-recv's ngfs_norm_path (the canonical form FatFs sees) and are case-folded. */
#include <stdio.h>
#include <string.h>
#include "mgr.h"
#include "ngfs.h"
#include "ff.h"

static char g_mounted[NG_PATH_BUF];     /* "/02" or "" */
static char g_mounted_how[16];
static char g_self[NG_PATH_BUF];
static char g_busy_folder[NG_PATH_BUF];

/* ------------------------------------------------------------------ paths */

static int comp_ok(const char *s, size_t l)
{
    if (l == 0 || l > MGR_MAX_NAME) return 0;
    if ((l == 1 && s[0] == '.') || (l == 2 && s[0] == '.' && s[1] == '.')) return 0;
    if (s[0] == ' ' || s[l - 1] == ' ' || s[l - 1] == '.') return 0;
    for (size_t i = 0; i < l; i++) {
        unsigned char c = (unsigned char)s[i];
        if (c < 0x20 || c > 0x7E || strchr("\\:*?\"<>|", c)) return 0;
    }
    return 1;
}

int mgr_path_norm(const char *in, char *out, size_t n, const char **why)
{
    size_t o = 0;
    const char *p = in;
    const char *dummy;
    if (!why) why = &dummy;
    *why = NULL;
    if (!in || in[0] != '/') { *why = "path must start with /"; return -1; }
    for (const char *c = in; *c; c++)
        if ((unsigned char)*c < 0x20 || (unsigned char)*c > 0x7E) { *why = "path must be printable ASCII"; return -1; }
    while (*p) {
        const char *s;
        size_t l;
        while (*p == '/') p++;
        if (!*p) break;
        s = p;
        while (*p && *p != '/') p++;
        l = (size_t)(p - s);
        if (!comp_ok(s, l)) { *why = "bad path component (., .., reserved character, leading/trailing space or trailing dot)"; return -1; }
        if (o + 1 + l + 1 > n || o + 1 + l > MGR_MAX_PATH) { *why = "path too long"; return -1; }
        out[o++] = '/';
        memcpy(out + o, s, l);
        o += l;
    }
    if (!o) {
        if (n < 2) return -1;
        out[o++] = '/';
    }
    out[o] = 0;
    return 0;
}

const char *mgr_path_last(const char *norm)
{
    const char *s = strrchr(norm, '/');
    return s ? s + 1 : norm;
}

static int ieq(const char *a, const char *b)
{
    for (; *a && *b; a++, b++) {
        char x = *a, y = *b;
        if (x >= 'a' && x <= 'z') x -= 32;
        if (y >= 'a' && y <= 'z') y -= 32;
        if (x != y) return 0;
    }
    return *a == *b;
}

int mgr_path_is_tmp(const char *norm) { return ieq(mgr_path_last(norm), MGR_TMP_NAME); }

void mgr_path_fat(const char *norm, char *out, size_t n)
{
    if (!strcmp(norm, "/")) snprintf(out, n, "0:/");
    else snprintf(out, n, "0:%s", norm);
}

int mgr_path_parent(const char *norm, char *out, size_t n)
{
    const char *s = strrchr(norm, '/');
    size_t l;
    if (!strcmp(norm, "/") || !s) return -1;
    l = (size_t)(s - norm);
    if (l == 0) { snprintf(out, n, "/"); return 0; }
    if (l >= n) return -1;
    memcpy(out, norm, l);
    out[l] = 0;
    return 0;
}

/* both through ngfs_norm_path ("A/B", no slashes at the ends), then a case-folded prefix compare */
int mgr_path_under(const char *path, const char *base)
{
    char a[NG_PATH_BUF], b[NG_PATH_BUF];
    size_t n;
    ngfs_norm_path(path, a, sizeof a);
    ngfs_norm_path(base, b, sizeof b);
    if (!b[0]) return 1;                        /* everything is under the root */
    n = strlen(b);
    if (strlen(a) < n) return 0;
    for (size_t i = 0; i < n; i++) {
        char x = a[i], y = b[i];
        if (x >= 'a' && x <= 'z') x -= 32;
        if (y >= 'a' && y <= 'z') y -= 32;
        if (x != y) return 0;
    }
    return a[n] == 0 || a[n] == '/';
}

/* ------------------------------------------------------------------ guard */

/* Does a component look like a FAT short-name alias ("LONGFO~1", "MYGAME~2.GDI")?  FatFs (FF_USE_LFN) finds an
   entry by its long name AND by its generated 8.3 name, so "/SONICA~1" can be the protected "/Sonic Adventure":
   the guard compares names, it cannot see that.  No change goes through such a name (reads do). */
static int alias_like(const char *s, size_t l)
{
    const char *dot = memchr(s, '.', l), *t;
    size_t base = dot ? (size_t)(dot - s) : l, i;
    if (base > 8 || l - base > 4) return 0;     /* not an 8.3 shape */
    if (dot && memchr(dot + 1, '.', l - base - 1)) return 0;
    t = memchr(s, '~', base);
    while (t && memchr(t + 1, '~', (size_t)(s + base - t - 1))) t = memchr(t + 1, '~', (size_t)(s + base - t - 1));
    if (!t || t + 1 == s + base) return 0;
    for (i = (size_t)(t + 1 - s); i < base; i++) {
        char c = s[i];
        if (!((c >= '0' && c <= '9') || (c >= 'A' && c <= 'F') || (c >= 'a' && c <= 'f'))) return 0;
    }
    return 1;
}

static int has_alias(const char *norm)
{
    const char *p = norm;
    while (*p) {
        const char *s;
        while (*p == '/') p++;
        s = p;
        while (*p && *p != '/') p++;
        if (p > s && alias_like(s, (size_t)(p - s))) return 1;
    }
    return 0;
}

static const char *const system_files[] = { "/NETGD.BIT", "/NETGD.OGF" };
static const char *const config_files[] = { "/GDEMU.INI", "/GDEMU.CFG" };

void mgr_guard_set(const char *mounted, const char *how, const char *self)
{
    snprintf(g_mounted, sizeof g_mounted, "%s", mounted ? mounted : "");
    snprintf(g_mounted_how, sizeof g_mounted_how, "%s", how ? how : "");
    snprintf(g_self, sizeof g_self, "%s", self ? self : "");
}

void mgr_guard_set_busy_folder(const char *norm) { snprintf(g_busy_folder, sizeof g_busy_folder, "%s", norm ? norm : ""); }
int mgr_guard_in_busy_folder(const char *norm) { return g_busy_folder[0] && mgr_path_under(norm, g_busy_folder); }

/* is `p` (normalized) one of the things G2..G5 keep? reason or NULL */
static const char *kept(const char *p)
{
    for (unsigned i = 0; i < 2; i++)
        if (ieq(p, system_files[i])) return "system_file";
    if (mgr_path_under(p, "/01")) return "menu";
    if (g_mounted[0] && mgr_path_under(p, g_mounted)) return "mounted";
    if (g_self[0] && mgr_path_under(p, g_self)) return "self";
    return NULL;
}

int mgr_guard_check(const char *norm, int op, const char **reason)
{
    const char *r;
    *reason = NULL;
    (void)op;
    if (!strcmp(norm, "/")) { *reason = "root"; return GUARD_PROTECTED; }     /* G1 (nothing changes the root itself) */
    if ((r = kept(norm)) != NULL) { *reason = r; return GUARD_PROTECTED; }     /* G2..G5 */
    if (has_alias(norm)) { *reason = "alias"; return GUARD_PROTECTED; }         /* G2..G6 through an 8.3 alias */
    if (op == GUARD_REMOVE) {                   /* G6: a folder that holds one of them */
        static const char *const fixed[] = { "/NETGD.BIT", "/NETGD.OGF", "/01" };
        for (unsigned i = 0; i < 3; i++)
            if (mgr_path_under(fixed[i], norm)) { *reason = "ancestor"; return GUARD_PROTECTED; }
        if ((g_mounted[0] && mgr_path_under(g_mounted, norm)) || (g_self[0] && mgr_path_under(g_self, norm))) {
            *reason = "ancestor";
            return GUARD_PROTECTED;
        }
    }
    for (unsigned i = 0; i < 2; i++)            /* G7 */
        if (ieq(norm, config_files[i])) return GUARD_READONLY;
    return GUARD_OK;
}

const char *mgr_guard_flag(const char *norm)
{
    const char *r;
    int g = mgr_guard_check(norm, GUARD_REMOVE, &r);
    if (g == GUARD_PROTECTED) return r;
    if (g == GUARD_READONLY) return "readonly";
    return NULL;
}

void mgr_guard_json(jw_t *j)
{
    jw_obj(j, "guard");
    jw_arr(j, "protected");
    jw_str(j, NULL, "/");
    jw_str(j, NULL, "/NETGD.BIT");
    jw_str(j, NULL, "/NETGD.OGF");
    jw_str(j, NULL, "/01");
    if (g_mounted[0] && !mgr_path_under(g_mounted, "/01")) jw_str(j, NULL, g_mounted);
    if (g_self[0] && !mgr_path_under(g_self, "/01") && (!g_mounted[0] || !mgr_path_under(g_self, g_mounted)))
        jw_str(j, NULL, g_self);
    jw_end(j);
    jw_arr(j, "readonly");
    jw_str(j, NULL, "/GDEMU.INI");
    jw_str(j, NULL, "/GDEMU.CFG");
    jw_end(j);
    jw_str(j, "mounted", g_mounted[0] ? g_mounted : NULL);
    jw_str(j, "self", g_self[0] ? g_self : NULL);
    jw_end(j);
}

void mgr_mounted_json(jw_t *j)
{
    if (!g_mounted[0]) { jw_null(j, "mounted"); return; }
    jw_obj(j, "mounted");
    jw_str(j, "folder", g_mounted);
    jw_str(j, "how", g_mounted_how);
    jw_end(j);
}

/* GDEMU.INI's reset_goto (the folder b4 boots, mcu/netgd/src/b4.rs), else GDEMU.CFG's image= (ngfs_default_image).
   NetGD b4 has no command that names the mounted folder (spec 15), so "firmware" is never the source. */
static int ini_reset_goto(void)
{
    FIL fp;
    char buf[2048];
    UINT got = 0;
    int val = 0;
    if (f_open(&fp, "0:/GDEMU.INI", FA_READ) != FR_OK) return 0;
    if (f_read(&fp, buf, sizeof buf - 1, &got) != FR_OK) got = 0;
    f_close(&fp);
    buf[got] = 0;
    for (char *line = buf; line && *line;) {
        char *nl = strchr(line, '\n'), *k = line, *eq, *e;
        if (nl) *nl = 0;
        while (*k == ' ' || *k == '\t') k++;
        eq = strchr(k, '=');
        if (eq && *k != '#' && *k != ';') {
            *eq = 0;
            for (e = eq; e > k && (e[-1] == ' ' || e[-1] == '\t'); e--) e[-1] = 0;
            if (ieq(k, "reset_goto")) {
                char *v = eq + 1;
                long x = 0;
                int digits = 0;
                while (*v == ' ' || *v == '\t') v++;
                while (*v >= '0' && *v <= '9' && digits < 6) { x = x * 10 + (*v - '0'); v++; digits++; }
                val = (digits && x >= 1 && x <= 9999) ? (int)x : 0;
            }
        }
        line = nl ? nl + 1 : NULL;
    }
    return val;
}

void mgr_guard_detect_mounted(char *out, size_t n, const char **how)
{
    char img[NG_PATH_BUF], nrm[NG_PATH_BUF];
    int rg = ini_reset_goto();
    out[0] = 0;
    *how = NULL;
    if (rg) {
        snprintf(out, n, "/%02d", rg);
        *how = "default_cfg";
        return;
    }
    if (ngfs_default_image(img, sizeof img)) {
        ngfs_norm_path(img, nrm, sizeof nrm);
        if (nrm[0]) {
            snprintf(out, n, "/%s", nrm);
            *how = "default_cfg";
        }
    }
}
