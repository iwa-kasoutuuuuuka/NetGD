# netgd-menu - the NetGD menu, KallistiOS build (Dreamcast).  Compile-checked by CI (.github/workflows/kos.yaml);
# there is no KOS toolchain on the development PC.  Build inside the DreamSDK shell or any KOS environment:
#     make             (release)         make DEBUG=1   (-g -O0)
#     make tcpfix      netgd-menu-tcpfix.elf: KOS's net_tcp.c replaced by a patched copy (../kos-patches), NGTP window
#                      16 KiB x 1 for now, like the default build (64 KiB x 2 is the shape that hung the real Dreamcast in
#                      g2netbench p4, cause unknown).  make NM_WANT=65536 NM_DEPTH=2 asks for it.  As tools/netgd-t2.
#     make NM_IP=0xC0A80A02 NM_RCVBUF=20480   the static IP (no DHCP) and the TCP receive window (numbers only)
#     make clean
#     make cdi         netgd-menu.cdi for the SD card folder 01 (needs makeip, scramble, mkisofs, cdi4dc; see README_ja.md)
#     make NM_TOOL_NGMGR=<netgd-mgr.bin> NM_TOOL_DCLOAD=<dcload-ip loader.bin>
#                      the Tools menu's built-in copies (unscrambled binaries; either may be left out: that entry then
#                      starts only from /NETGD/TOOLS/<NAME>.BIN on the card, or shows "not available")
#     make tools-bins  build/tools/NGMGR.BIN (tools/netgd-mgr) and build/tools/DCLOAD.BIN (dcload-ip, built from a copy of
#                      DCLOAD_SRC, default DreamSDK's dcload-ip 2.0.3 - the one dc-bba-tools builds for the dcload-ip disc -
#                      with DCLOAD_IP, default 192.168.10.2; netgd-mgr gets the same IP as NET_IP): tools_bins.sh
#     make toolsdisc   the DC TOOLBOX disc: netgd-tools.elf with build/tools/*.BIN built in (or NM_TOOL_*=...),
#                      DC-Toolbox.cdi (mkdcdisc, as netgd-mgr's) and build/sd/dc-toolbox/ (the SD folder: CDI, name.txt,
#                      NETGD-MGR.TAG; copy it to any free folder)
# build.ps1 runs this Makefile from PowerShell (DreamSDK).  Host tests: Makefile.host / test/run_tests.py.
# Output: netgd-menu.elf  (dc-tool-ip -x netgd-menu.elf for development)
#
# The object files go to build/kos/ (never next to the sources, so the netgd-recv build is not disturbed):
#   src/X.c -> build/kos/X.o      ../netgd-recv/src/X.c -> build/kos/recv_X.o      FatFs -> build/kos/ff_X.o
# Do not pass a -D with a quoted string: it does not survive kos-cc (see tools/netgd-recv/README_ja.md).

RECV   = ../netgd-recv
FATFS  = $(RECV)/third_party/fatfs
PATCH  = ../kos-patches/net_tcp-rx-fix.patch
KOS_NET_SRC = $(KOS_BASE)/kernel/net

# DreamSDK is not modified: for tcpfix, $(KOS_BASE)/kernel/net/net_tcp.c is copied, patched and compiled here, and the link map
# is checked (the patched copy is in, libkallisti.a(net_tcp.o) is not), exactly as tools/netgd-t2/Makefile.
ifeq ($(TOOLS),1)
  TARGET = netgd-tools.elf
  OBJDIR = build/kos-tools
  KOS_CFLAGS += -DNM_TOOLBOX=1
  FIX_OBJS =
  MAP =
else ifeq ($(TCPFIX),1)
  TARGET = netgd-menu-tcpfix.elf
  OBJDIR = build/kos-fix
  KOS_CFLAGS += -DNM_TCPFIX=1
  FIX_OBJS = $(OBJDIR)/net_tcp_fix.o
  MAP = -Wl,-Map,$(OBJDIR)/menu.map
else
  TARGET = netgd-menu.elf
  OBJDIR = build/kos
  FIX_OBJS =
  MAP =
endif

MENU_OBJS = $(addprefix $(OBJDIR)/, nm_text.o nm_slot.o nm_cfgparse.o nm_ipbin.o nm_list.o nm_input.o nm_screen.o \
              nm_scan.o nm_launch.o nm_disc.o nm_art.o nm_ui.o ngtp_frame.o ngtp_srv.o main_kos.o plat_kos.o net_kos.o nm_netup.o nm_sd.o nm_fwpos.o \
              nm_tools.o tools_kos.o tools_embed.o)
RECV_OBJS = $(addprefix $(OBJDIR)/recv_, crc32.o manifest.o diskio.o ngblk.o ngfs.o fwctl.o recv_core.o dev_kos.o fwxfer_kos.o)
FATFS_OBJS = $(addprefix $(OBJDIR)/ff_, ff.o ffunicode.o ffsystem.o)
OBJS = $(MENU_OBJS) $(RECV_OBJS) $(FATFS_OBJS) $(FIX_OBJS)

KOS_CFLAGS += -I src -I $(RECV)/src -I $(FATFS) -std=gnu11 -Wall -Wno-unused-function -Wno-format-truncation
# a different default hand-off: make NM_HANDOFF_DEFAULT=1 (0 = BIOS menu, 1 = restart); NM_SHOW_SLOT1=1 lists folder 01 too
ifneq ($(NM_HANDOFF_DEFAULT),)
  KOS_CFLAGS += -DNM_HANDOFF_DEFAULT=$(NM_HANDOFF_DEFAULT)
endif
ifneq ($(NM_SHOW_SLOT1),)
  KOS_CFLAGS += -DNM_SHOW_SLOT1=$(NM_SHOW_SLOT1)
endif
# the hand-off variant (R104 finding 3; hardware test H2): make NM_HANDOFF_TUR=1 polls TEST UNIT READY before the hand-off;
# the default (0) hands over right after `52 82` succeeded
ifneq ($(NM_HANDOFF_TUR),)
  KOS_CFLAGS += -DNM_HANDOFF_TUR=$(NM_HANDOFF_TUR)
endif
ifneq ($(NM_IP),)
  KOS_CFLAGS += -DNM_NET_STATIC_IP=$(NM_IP)
endif
ifneq ($(NM_RCVBUF),)
  KOS_CFLAGS += -DNM_RCVBUF=$(NM_RCVBUF)
endif
# the window override is for tcpfix builds only: on stock KOS TCP a larger window stalls (R178)
ifneq ($(NM_WANT)$(NM_DEPTH),)
ifeq ($(TCPFIX),1)
ifneq ($(NM_WANT),)
  KOS_CFLAGS += -DNM_WANT=$(NM_WANT)
endif
ifneq ($(NM_DEPTH),)
  KOS_CFLAGS += -DNM_DEPTH=$(NM_DEPTH)
endif
else
$(info NM_WANT / NM_DEPTH ignored: this is the stock TCP build, which stays at 16 KiB x 1)
endif
endif
ifeq ($(DEBUG),1)
  KOS_CFLAGS += -g -O0
else
  KOS_CFLAGS += -O2
endif

# a failed recipe (a bad patch, the link-map check) must not leave a fresh-looking target behind (as netgd-t2)
.DELETE_ON_ERROR:

all: rm-elf $(TARGET)

tcpfix:
	$(MAKE) TCPFIX=1

include $(KOS_BASE)/Makefile.rules

clean:
	-rm -rf build/kos build/kos-fix build/kos-tools
	-rm -f netgd-menu.elf netgd-menu-tcpfix.elf netgd-tools.elf

rm-elf:
	-rm -f $(TARGET)

$(OBJDIR):
	mkdir -p $(OBJDIR)

$(OBJDIR)/%.o: src/%.c | $(OBJDIR)
	kos-cc $(KOS_CFLAGS) -c $< -o $@

$(OBJDIR)/recv_%.o: $(RECV)/src/%.c | $(OBJDIR)
	kos-cc $(KOS_CFLAGS) -c $< -o $@

$(OBJDIR)/ff_%.o: $(FATFS)/%.c | $(OBJDIR)
	kos-cc $(KOS_CFLAGS) -c $< -o $@

# the Tools menu's built-in copies: tools_embed.sh rewrites the .S (and its copies of the files) only when they change
$(OBJDIR)/tools_embed.S: tools_embed.sh FORCE | $(OBJDIR)
	sh tools_embed.sh $(OBJDIR) "$(NM_TOOL_NGMGR)" "$(NM_TOOL_DCLOAD)"

$(OBJDIR)/tools_embed.o: $(OBJDIR)/tools_embed.S
	kos-cc -c $< -o $@

FORCE:

$(OBJDIR)/net_tcp_fix.c: $(KOS_NET_SRC)/net_tcp.c $(PATCH) | $(OBJDIR)
	tr -d '\r' < $(KOS_NET_SRC)/net_tcp.c > $(OBJDIR)/net_tcp.orig.c
	tr -d '\r' < $(PATCH) > $(OBJDIR)/fix.patch
	patch -s -o $@ $(OBJDIR)/net_tcp.orig.c $(OBJDIR)/fix.patch

$(OBJDIR)/net_tcp_fix.o: $(OBJDIR)/net_tcp_fix.c
	kos-cc $(KOS_CFLAGS) -I$(KOS_NET_SRC) -c $< -o $@

# the headers are not tracked per object: a header change needs a make clean (CI always builds from clean)
$(OBJS): $(wildcard src/*.h) $(wildcard $(RECV)/src/*.h)

$(TARGET): $(OBJS)
	kos-cc -o $(TARGET) $(OBJS) -lm $(MAP)
ifeq ($(TCPFIX),1)
	@grep -q 'net_tcp_fix_wnd_updates' $(OBJDIR)/menu.map || { echo 'patched net_tcp.c not linked'; rm -f $(TARGET); exit 1; }
	@if grep -q 'libkallisti.a(net_tcp.o)' $(OBJDIR)/menu.map; then echo "KOS's own net_tcp.o was linked too"; rm -f $(TARGET); exit 1; fi
	@echo 'tcpfix: patched net_tcp.c linked, libkallisti.a(net_tcp.o) not pulled'
endif

# make run DC_IP=192.168.1.200
run: $(TARGET)
	dc-tool-ip -t $(DC_IP) -x $(TARGET)

# ---- netgd-menu.cdi (NOT built by CI).  The tools are variables so that another one can be named. ----
OBJCOPY  ?= sh-elf-objcopy
SCRAMBLE ?= scramble
MAKEIP   ?= makeip
MKISOFS  ?= mkisofs
CDI4DC   ?= cdi4dc
CDIDIR    = build/cdi

# the disc of whichever program this make builds: netgd-menu.cdi, or netgd-tools.cdi with TOOLS=1 (title from src/nm.h; make toolsdisc
# TOOLS_CDI_VIA=ipbin uses this route for the Tools disc; its default is mkdcdisc)
CDINAME = $(basename $(TARGET))
cdi: $(TARGET) ip.txt
	rm -rf $(CDIDIR)
	mkdir -p $(CDIDIR)/root
	$(OBJCOPY) -R .stack -O binary $(TARGET) $(CDIDIR)/$(CDINAME).bin
	$(SCRAMBLE) $(CDIDIR)/$(CDINAME).bin $(CDIDIR)/root/1ST_READ.BIN
ifeq ($(TOOLS),1)
	sed 's/^Game Title    : .*/Game Title    : $(TOOLBOX_TITLE)/' ip.txt > $(CDIDIR)/ip.txt
else
	cp ip.txt $(CDIDIR)/ip.txt
endif
	$(MAKEIP) $(CDIDIR)/ip.txt $(CDIDIR)/IP.BIN
	$(MKISOFS) -C 0,11702 -V NETGD_MENU -G $(CDIDIR)/IP.BIN -l -o $(CDIDIR)/$(CDINAME).iso $(CDIDIR)/root
	$(CDI4DC) $(CDIDIR)/$(CDINAME).iso $(CDINAME).cdi
	@echo "Built $(CDINAME).cdi"

# ---- the DC TOOLBOX disc (GDmenu starts it from any folder; it replaces the dcload-ip and netgd-mgr discs) ----
# its name comes from src/nm.h (NM_TOOLBOX_TITLE), the one definition
TOOLBIN  = build/tools
MKDCDISC ?= /h/DC/tools/mkdcdisc_bin/mkdcdisc_win/mkdcdisc64.exe
TOOLBOX_TITLE := $(shell sed -n 's/^\#define NM_TOOLBOX_TITLE "\(.*\)".*/\1/p' src/nm.h)
TOOLS_CDI ?= DC-Toolbox.cdi
TOOLS_SD  = build/sd/dc-toolbox
DCLOAD_SRC ?= /c/DreamSDK/opt/toolchains/dc/dcload/dcload-ip
DCLOAD_IP  ?= 192.168.10.2

tools-bins:
	sh tools_bins.sh "$(TOOLBIN)" "$(DCLOAD_SRC)" "$(DCLOAD_IP)"

# NM_TOOL_* default to build/tools/*.BIN when those exist (make tools-bins); give them to use other files
TOOLS_CDI_VIA ?= mkdcdisc
TOOL_VARS = NM_TOOL_NGMGR="$(or $(NM_TOOL_NGMGR),$(wildcard $(TOOLBIN)/NGMGR.BIN))" \
            NM_TOOL_DCLOAD="$(or $(NM_TOOL_DCLOAD),$(wildcard $(TOOLBIN)/DCLOAD.BIN))"
toolsdisc:
	@test -n "$(TOOLBOX_TITLE)" || { echo "NM_TOOLBOX_TITLE not found in src/nm.h"; exit 1; }
	$(MAKE) TOOLS=1 $(TOOL_VARS)
ifeq ($(TOOLS_CDI_VIA),ipbin)
	$(MAKE) TOOLS=1 $(TOOL_VARS) cdi
	mv -f netgd-tools.cdi $(TOOLS_CDI) 2>/dev/null || true
else
	$(MKDCDISC) -N -e netgd-tools.elf -o $(TOOLS_CDI) -n "$(TOOLBOX_TITLE)"
endif
	rm -rf $(TOOLS_SD)
	mkdir -p $(TOOLS_SD)
	cp $(TOOLS_CDI) $(TOOLS_SD)/$(notdir $(TOOLS_CDI))
	printf '$(TOOLBOX_TITLE)\r\n' > $(TOOLS_SD)/name.txt
	printf 'netgd-mgr runs from this folder ($(TOOLBOX_TITLE)): it does not let the PC change it (guard G5)\r\n' > $(TOOLS_SD)/NETGD-MGR.TAG
	@echo "Built $(TOOLS_CDI); SD folder: $(TOOLS_SD) (copy it as one folder to any free folder number)"

.PHONY: all tcpfix clean rm-elf run cdi tools-bins toolsdisc FORCE
