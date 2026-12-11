# netgd-mgr - KallistiOS build (the Dreamcast server of the NetGD manager, docs/design/netgd-manager.md).
# Build inside the DreamSDK shell (build.ps1 does that from PowerShell):
#     make              release ELF: netgd-mgr.elf          make DEBUG=1   (-g -O0)
#     make cdi          + netgd-mgr.cdi and build/sd/netgd-mgr/ (the SD folder for GDmenu, standalone)
#     make NET_IP=192.168.10.2 (the default)
#     make clean
# netgd-recv's FatFs layer is compiled IN PLACE from ../netgd-recv (read-only: the objects go to build/kos/), and
# netgd-menu's network layer (net_kos.c + nm_netup.c, the BBA bring-up without DHCP), its ASCII text
# cleaner (nm_text.c, for the IP.BIN titles) and its firmware position of a folder (nm_fwpos.c + nm_slot.c, for "back"
# to the DC Toolbox menu, mgr_back.c) from ../netgd-menu the same way.
# Host build and tests: Makefile.host.

TARGET = netgd-mgr.elf
CDI ?= netgd-mgr.cdi
MKDCDISC ?= /h/DC/tools/mkdcdisc_bin/mkdcdisc_win/mkdcdisc64.exe
# -N: no padding of the data track (a few MB instead of mkdcdisc's ~740 MB full disc; NetGD's CDI reader does not care
# where the data track ends).  CDI_FLAGS= gives the padded disc again.
CDI_FLAGS ?= -N
# `make cdi` also stages the SD folder to copy to the card (README_ja.md "単体起動"): the CDI, name.txt for GDmenu,
# and NETGD-MGR.TAG, the marker by which netgd-mgr protects its own folder in standalone mode (guard G5)
SDDIR ?= build/sd/netgd-mgr

RECV  = ../netgd-recv
MENU  = ../netgd-menu
FATFS = $(RECV)/third_party/fatfs
B     = build/kos

MGR_SRCS  = main_kos plat_kos mgr_http mgr_json mgr_core mgr_session mgr_guard mgr_sd mgr_title mgr_image mgr_ui mgr_back mgr_vmu vmu_kos
RECV_SRCS = crc32 manifest ngblk fwctl ngfs diskio dev_kos fwxfer_kos
FF_SRCS   = ff ffunicode ffsystem
SAVEMGR   = third_party/savemgr
SM_SRCS   = vmucore vmuapi store
MENU_SRCS = net_kos nm_netup nm_text nm_fwpos nm_slot

OBJS = $(addprefix $(B)/,$(addsuffix .o,$(MGR_SRCS))) \
       $(addprefix $(B)/recv_,$(addsuffix .o,$(RECV_SRCS))) \
       $(addprefix $(B)/ff_,$(addsuffix .o,$(FF_SRCS))) \
       $(addprefix $(B)/sm_,$(addsuffix .o,$(SM_SRCS)))        $(addprefix $(B)/menu_,$(addsuffix .o,$(MENU_SRCS)))

CFLAGS_COMMON = -I src -I $(RECV)/src -I $(FATFS) -I $(SAVEMGR) -std=gnu11 -Wall -Wno-unused-function -Wno-format-truncation
MGR_CFLAGS = $(CFLAGS_COMMON) -I $(MENU)/src -Wextra -Wno-unused-parameter -Wno-missing-field-initializers
ifdef NET_IP
  MGR_CFLAGS += -DNET_IP=\"$(NET_IP)\"
endif
ifeq ($(DEBUG),1)
  OPT = -g -O0
else
  OPT = -O2
endif

all: rm-elf $(TARGET)

include $(KOS_BASE)/Makefile.rules

$(B):
	mkdir -p $(B)

$(B)/%.o: src/%.c src/*.h | $(B)
	kos-cc $(MGR_CFLAGS) $(OPT) -c $< -o $@

$(B)/recv_%.o: $(RECV)/src/%.c | $(B)
	kos-cc $(CFLAGS_COMMON) $(OPT) -c $< -o $@

$(B)/ff_%.o: $(FATFS)/%.c | $(B)
	kos-cc $(CFLAGS_COMMON) $(OPT) -c $< -o $@

$(B)/menu_%.o: $(MENU)/src/%.c $(MENU)/src/*.h | $(B)
	kos-cc -I $(MENU)/src -I $(RECV)/src -I $(FATFS) -std=gnu11 -Wall -Wno-unused-function -Wno-format-truncation $(OPT) -c $< -o $@

$(B)/sm_%.o: $(SAVEMGR)/%.c $(SAVEMGR)/*.h | $(B)
	kos-cc $(CFLAGS_COMMON) -Wextra -Wno-unused-parameter $(OPT) -c $< -o $@

$(TARGET): $(OBJS)
	kos-cc -o $(TARGET) $(OBJS) -lm

cdi: rm-elf $(TARGET)
	$(MKDCDISC) $(CDI_FLAGS) -e $(TARGET) -o $(CDI) -n "NETGD MANAGER"
	rm -rf $(SDDIR)
	mkdir -p $(SDDIR)
	cp $(CDI) $(SDDIR)/netgd-mgr.cdi
	printf 'NetGD manager\r\n' > $(SDDIR)/name.txt
	printf 'netgd-mgr runs from this folder: it does not let the PC change it (guard G5)\r\n' > $(SDDIR)/NETGD-MGR.TAG

clean: rm-elf
	-rm -rf $(B) $(CDI)

rm-elf:
	-rm -f $(TARGET)

# make run DC_IP=192.168.10.2   (dc-tool-ip -x: dcload mode; HTTP only, /pc/ sources are off: KOS owns the BBA)
run: $(TARGET)
	dc-tool-ip -t $(DC_IP) -x $(TARGET)

.PHONY: all cdi clean rm-elf run
