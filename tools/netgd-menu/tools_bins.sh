#!/bin/sh
# tools_bins.sh <outdir> <dcload-ip source> <dcload IP>   (make tools-bins; DreamSDK shell)
# Builds the two programs of the Tools menu as UNSCRAMBLED binaries (what arch_exec loads at 0x8C010000):
#   <outdir>/NGMGR.BIN   tools/netgd-mgr: a clean build (its own object folder build/toolsbin, emptied first, so no object
#                        built with another NET_IP is linked in) with NET_IP = the same IP, then
#                        sh-elf-objcopy -R .stack -O binary netgd-mgr.elf
#   <outdir>/DCLOAD.BIN  dcload-ip (GPL-2.0-or-later), built as H:\DC\tools\dc-bba-tools\scripts\make_dcload_disc.ps1 -Ip
#                        builds the dcload-ip disc: the source (default DreamSDK's dcload-ip 2.0.3, its Makefile.cfg as
#                        DreamSDK Manager patched it) is COPIED to build/dcload-ip (the source folder is never built in or
#                        changed), only DREAMCAST_IP is changed in the copy's Makefile.cfg, `make -C target-src clean` then
#                        `make -C target-src`, and the loader (target-src/1st_read/loader.bin = loader + dcload + exception
#                        handler, linked at 0x8C010000, before `scramble`) is taken
#   <outdir>/BUILDINFO.txt  what was built from what (commits, IP, sizes, cksum)
# Both files can also go to the SD card as /NETGD/TOOLS/NGMGR.BIN and /NETGD/TOOLS/DCLOAD.BIN.
set -e
OUT=$1
DSRC=$2
DIP=$3
HERE=$(pwd)
mkdir -p "$OUT"
# dcload-ip 2.0.x reads 192.168.10.2 as well as 192.168.010.002 (dcload.c set_ip_from_file); 1.0.5 needs 3 digits per octet
echo "$DIP" | grep -Eq '^[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}$' || { echo "tools_bins.sh: not an IPv4 address: '$DIP'" >&2; exit 1; }
# netgd-mgr's NET_IP (tools/netgd-mgr/Makefile: make NET_IP=192.168.10.2) in the plain form: no leading zeros
# (192.168.010.002 -> 192.168.10.2), as its parse_ip and its screen want it
NIP=$(echo "$DIP" | awk -F. '{ for (i = 1; i <= 4; i++) if ($i + 0 > 255) exit 1; printf "%d.%d.%d.%d", $1, $2, $3, $4 }') ||
    { echo "tools_bins.sh: not an IPv4 address: '$DIP'" >&2; exit 1; }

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

# ---- netgd-mgr, a clean build with the same IP ----
# Its own object folder (B) and ELF: emptied every time, so objects of an earlier build with another NET_IP (or of
# `make` in tools/netgd-mgr) are never linked in, and tools/netgd-mgr's own build/kos and netgd-mgr.elf are left alone.
MB=build/toolsbin
rm -rf "../netgd-mgr/$MB"
make -C ../netgd-mgr B="$MB" TARGET="$MB/netgd-mgr.elf" NET_IP="$NIP"
sh-elf-objcopy -R .stack -O binary "../netgd-mgr/$MB/netgd-mgr.elf" "$OUT/NGMGR.BIN"
# the IP must be in the binary (main_kos.c keeps the NET_IP string: the static IP and the screen)
grep -aqF "$NIP" "$OUT/NGMGR.BIN" || { echo "tools_bins.sh: $NIP is not in NGMGR.BIN" >&2; exit 1; }

# ---- dcload-ip, from a copy ----
B=build/dcload-ip
rm -rf "$B"
mkdir -p "$B"
for f in Makefile.cfg Makefile.hostdetect COPYING README README.md target-src target-inc; do
    [ -e "$DSRC/$f" ] && cp -r "$DSRC/$f" "$B/"
done
sed -i "s/^DREAMCAST_IP[[:space:]]*=.*/DREAMCAST_IP	  = $DIP/" "$B/Makefile.cfg"
grep -q "^DREAMCAST_IP[[:space:]]*= $DIP" "$B/Makefile.cfg" || { echo "tools_bins.sh: DREAMCAST_IP not set in the copy" >&2; exit 1; }
# The source tree may hold objects built with another IP (DreamSDK's does): with them make would not recompile and the old
# DREAMCAST_IP would stay.  `clean` keeps dcload.bin / exception.bin, so distclean, then remove whatever build output is left.
make -C "$B/target-src" distclean >/dev/null 2>&1 || true
find "$B/target-src" -type f \( -name '*.o' -o -name '*.bin' -o -name '*.elf' -o -name '*.map' -o -name '*.asm' \
     -o -name dcload -o -name exception \) -delete
make -C "$B/target-src"
cp "$B/target-src/1st_read/loader.bin" "$OUT/DCLOAD.BIN"
# the IP must be in the binary (dcload.c keeps the DREAMCAST_IP string and parses it at start)
grep -aqF "$DIP" "$OUT/DCLOAD.BIN" || { echo "tools_bins.sh: $DIP is not in DCLOAD.BIN" >&2; exit 1; }
cp "$B/COPYING" "$OUT/DCLOAD-COPYING.txt" 2>/dev/null || true

{
    echo "DC TOOLBOX: the built-in programs (tools_bins.sh, $(date '+%Y-%m-%d %H:%M'))"
    echo "NGMGR.BIN   $(wc -c < "$OUT/NGMGR.BIN" | tr -d ' ') bytes  cksum $(cksum < "$OUT/NGMGR.BIN" | cut -d' ' -f1)"
    echo "            tools/netgd-mgr of $(commit_of "$HERE/../..") (the work tree as built; uncommitted changes are not listed)"
    echo "            NET_IP = $NIP (clean build in tools/netgd-mgr/$MB)"
    echo "DCLOAD.BIN  $(wc -c < "$OUT/DCLOAD.BIN" | tr -d ' ') bytes  cksum $(cksum < "$OUT/DCLOAD.BIN" | cut -d' ' -f1)"
    echo "            dcload-ip $(sed -n 's/^VERSION[[:space:]]*=[[:space:]]*//p' "$B/Makefile.cfg" | head -1) from $DSRC"
    echo "            commit $(commit_of "$DSRC"), DREAMCAST_IP = $DIP, target-src/1st_read/loader.bin (unscrambled)"
    echo "            Makefile.cfg of the copy: $(grep -v '^[[:space:]]*#' "$B/Makefile.cfg" | grep -E '^(VERSION|STANDALONE_BINARY|USING_KOS_GCC|DREAMCAST_IP|DREAMCAST_[A-Z_]*FIFO[A-Z_]*|SAVE_MY_FANS)[[:space:]]*=' | tr -s ' \t' ' ' | tr '\n' ';')"
    echo "            license GPL-2.0-or-later (DCLOAD-COPYING.txt); the source is that commit (and the Makefile.cfg as copied)"
    echo "            compiler: $(sh-elf-gcc --version | head -1)"
} > "$OUT/BUILDINFO.txt"
cat "$OUT/BUILDINFO.txt"
