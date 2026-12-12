/* The Tools menu's programs (X in the list): "SD / VMU Manager" (tools/netgd-mgr) and dcload-ip, started with KOS arch_exec()
   from an unscrambled binary (the bytes a CD's 1ST_READ.BIN has before `scramble`, loaded at 0x8C010000).
   Where a tool comes from, in this order:
     1. /NETGD/TOOLS/<NAME>.BIN on the SD card (8.3 names: NGMGR.BIN, DCLOAD.BIN), read through the menu's FatFs light mount,
        when it is there and sane (NM_TOOL_MIN..NM_TOOL_MAX bytes, not an ELF file);
     2. else the copy built into this program (make NM_TOOL_NGMGR=... NM_TOOL_DCLOAD=..., nm_plat_tool_builtin);
     3. else the entry is shown as unavailable.
   Y on an entry starts the built-in copy even when the card has one (a broken copy on the card never locks the tool out).
   Platform independent: the card through FatFs, the built-in copies and the start through nm_plat.h.  Host-tested. */
#ifndef NM_TOOLS_H
#define NM_TOOLS_H
#include <stdint.h>
#include <stddef.h>

#define NM_TOOL_MIN 1024u                       /* smaller is no program (dcload-ip's loader.bin is about 24 KiB) */
/* Larger is refused: arch_exec copies the image to 0x8C010000 from a trampoline on the main thread's stack near the top of
   the 16 MiB, and the image read from the card needs a buffer of its size besides the running menu (tools_kos.c checks the
   copy never reaches the trampoline).  netgd-mgr.bin is about 0.5 MiB. */
#define NM_TOOL_MAX (4u * 1024u * 1024u)

enum { NM_TOOL_NGMGR = 0, NM_TOOL_DCLOAD, NM_TOOL_COUNT };

/* what the card holds at the tool's path (nm_tools_probe) */
enum {
    NM_TSD_NOCARD = 0,                          /* the card is not mounted (no SD access from this screen) */
    NM_TSD_ABSENT,                              /* no such file */
    NM_TSD_OK,                                  /* a file of a size that can be started */
    NM_TSD_SMALL,                               /* < NM_TOOL_MIN */
    NM_TSD_BIG,                                 /* > NM_TOOL_MAX */
    NM_TSD_ELF,                                 /* an ELF file (the .elf, not the binary) */
    NM_TSD_IOERR                                /* the card could not be read */
};

/* the source a start uses */
enum { NM_TSRC_NONE = 0, NM_TSRC_SD, NM_TSRC_BUILTIN };

typedef struct {
    int sd;                                     /* NM_TSD_* */
    uint32_t sd_size;                           /* its size (NM_TSD_OK, SMALL, BIG, ELF) */
    const uint8_t *builtin;                     /* the built-in copy, NULL = none */
    uint32_t builtin_size;
    int needs_netgd;                            /* 1: only with the NetGD firmware (netgd-mgr) */
} nm_tool_t;

const char *nm_tool_name(int id);               /* "SD / VMU Manager", "dcload-ip" */
const char *nm_tool_file(int id);               /* "NGMGR.BIN", "DCLOAD.BIN" */
void nm_tool_path(int id, char *out, size_t n); /* "0:/NETGD/TOOLS/NGMGR.BIN" */
/* 0 = a size the menu starts, else NM_TSD_SMALL / NM_TSD_BIG */
int nm_tool_size_check(uint32_t size);
/* Fill t: the card's file (card = 1: the light mount is there; 0: NM_TSD_NOCARD, no card access) and the built-in copy. */
void nm_tools_probe(int id, int card, nm_tool_t *t);
/* the source A (force_builtin = 0) or Y (1) starts: SD when NM_TSD_OK and not forced, else the built-in copy, else none */
int nm_tool_choose(const nm_tool_t *t, int force_builtin);
/* Read the card's copy into buf (cap bytes, at least the size rounded up to 4; the rest is zero).  The file must still have
   `size` bytes, read in full, and must not be an ELF.  0 = ok; -1 = failed, *why says why (one screen line). */
int nm_tool_read_sd(int id, uint32_t size, uint8_t *buf, uint32_t cap, char *why, size_t whyn);
/* 1: A starts the card's copy (NM_TSD_OK) and there is a built-in copy of another size: the menu says so ("SD card
   (differs)"), as an old /NETGD/TOOLS file would otherwise silently win over a newer build.  Only the sizes (f_stat), the
   card's file is not read for this (a copy of the same size and other bytes is not told apart). */
static inline int nm_tool_sd_differs(const nm_tool_t *t)
{
    return t->sd == NM_TSD_OK && t->builtin && t->sd_size != t->builtin_size;
}
/* the size arch_exec copies: rounded up to whole 32-bit words */
static inline uint32_t nm_tool_exec_size(uint32_t size) { return (size + 3u) & ~3u; }

#endif
