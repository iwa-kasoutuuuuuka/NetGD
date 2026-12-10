#!/bin/sh
# tools_bins.sh <outdir> <dcload-ip source> <dcload IP, 3 digits per octet>   (make tools-bins; DreamSDK shell)
# Builds the two programs of the Tools menu as UNSCRAMBLED binaries (what arch_exec loads at 0x8C010000):
#   <outdir>/NGMGR.BIN   tools/netgd-mgr: make, then sh-elf-objcopy -R .stack -O binary netgd-mgr.elf
#   <outdir>/DCLOAD.BIN  dcload-ip (GPL-2.0-or-later): the source is COPIED to build/dcload-ip (the source folder is never
#                        built in or changed), DREAMCAST_IP is set in the copy's Makefile.cfg, `make -C target-src`, and the
#                        loader (target-src/1st_read/loader.bin = loader + dcload + exception handler, before `scramble`) is
#                        taken
#   <outdir>/BUILDINFO.txt  what was built from what (commits, IP, sizes, cksum)
# Both files can also go to the SD card as /NETGD/TOOLS/NGMGR.BIN and /NETGD/TOOLS/DCLOAD.BIN.
set -e
OUT=$1
DSRC=$2
DIP=$3
HERE=$(pwd)
mkdir -p "$OUT"
case "$DIP" in
    [0-9][0-9][0-9].[0-9][0-9][0-9].[0-9][0-9][0-9].[0-9][0-9][0-9]) ;;
    *) echo "tools_bins.sh: DCLOAD_IP must have 3 digits per octet (192.168.010.002), not '$DIP'" >&2; exit 1 ;;
esac

# the commit of a git work tree, without needing git (DreamSDK's shell has none)
commit_of() {
    d=$1
    if command -v git >/dev/null 2>&1; then git -C "$d" rev-parse HEAD 2>/dev/null && return 0; fi
    g=$d/.git
    [ -f "$g" ] && g=$(sed -n 's/^gitdir: //p' "$g" | tr -d '\r')      # a linked work tree
    [ -f "$g/HEAD" ] || { echo unknown; return 0; }
    c=$g
    [ -f "$g/commondir" ] && c=$g/$(tr -d '\r' < "$g/commondir")
    h=$(tr -d '\r' < "$g/HEAD")
    case "$h" in
        "ref: "*) r=${h#ref: }
                  if [ -f "$g/$r" ]; then cat "$g/$r"
                  elif [ -f "$c/$r" ]; then cat "$c/$r"
                  else grep " $r\$" "$c/packed-refs" 2>/dev/null | cut -d' ' -f1 || echo unknown; fi ;;
        *) echo "$h" ;;
    esac
}

# ---- netgd-mgr ----
make -C ../netgd-mgr
sh-elf-objcopy -R .stack -O binary ../netgd-mgr/netgd-mgr.elf "$OUT/NGMGR.BIN"

# ---- dcload-ip, from a copy ----
B=build/dcload-ip
rm -rf "$B"
mkdir -p "$B"
for f in Makefile.cfg Makefile.hostdetect COPYING README target-src target-inc; do
    [ -e "$DSRC/$f" ] && cp -r "$DSRC/$f" "$B/"
done
sed -i "s/^DREAMCAST_IP[[:space:]]*=.*/DREAMCAST_IP	  = $DIP/" "$B/Makefile.cfg"
grep -q "^DREAMCAST_IP[[:space:]]*= $DIP" "$B/Makefile.cfg" || { echo "tools_bins.sh: DREAMCAST_IP not set in the copy" >&2; exit 1; }
make -C "$B/target-src"
cp "$B/target-src/1st_read/loader.bin" "$OUT/DCLOAD.BIN"
cp "$B/COPYING" "$OUT/DCLOAD-COPYING.txt" 2>/dev/null || true

{
    echo "DC TOOLBOX: the built-in programs (tools_bins.sh, $(date '+%Y-%m-%d %H:%M'))"
    echo "NGMGR.BIN   $(wc -c < "$OUT/NGMGR.BIN" | tr -d ' ') bytes  cksum $(cksum < "$OUT/NGMGR.BIN" | cut -d' ' -f1)"
    echo "            tools/netgd-mgr of $(commit_of "$HERE/../..") (the work tree as built; uncommitted changes are not listed)"
    echo "DCLOAD.BIN  $(wc -c < "$OUT/DCLOAD.BIN" | tr -d ' ') bytes  cksum $(cksum < "$OUT/DCLOAD.BIN" | cut -d' ' -f1)"
    echo "            dcload-ip $(sed -n 's/^VERSION[[:space:]]*=[[:space:]]*//p' "$B/Makefile.cfg" | head -1) from $DSRC"
    echo "            commit $(commit_of "$DSRC"), DREAMCAST_IP = $DIP, target-src/1st_read/loader.bin (unscrambled)"
    echo "            license GPL-2.0-or-later (DCLOAD-COPYING.txt); the source is that commit"
    echo "            compiler: $(sh-elf-gcc --version | head -1)"
} > "$OUT/BUILDINFO.txt"
cat "$OUT/BUILDINFO.txt"
