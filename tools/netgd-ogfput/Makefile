# netgd-ogfput - NetGD b4 firmware update over the BBA (LOG R212), KallistiOS build.  NOT run on hardware.
# Build in the DreamSDK shell (KOS_BASE set, environ.sh sourced), or with build.ps1 from PowerShell:
#     make                                  netgd-ogfput.elf, reads /pc/NETGD.OGF
#     make OGF_PATH=/pc/work/x/NETGD.OGF    another path through dc-tool-ip's /pc/ (no spaces)
#     make clean
# Host tests (gcc, no KOS):  sh test/run_tests.sh
# fwcore.c / fwmsg.c are netgd-fwupd's, compiled here for the 16 KB layout (-DFW_LAYOUT_16K).
# .github/workflows/kos.yaml builds every tools/*/Makefile that includes Makefile.rules: keep that line.

FW     = ../netgd-fwupd
OBJDIR = build/kos
TARGET = netgd-ogfput.elf

OBJS = $(addprefix $(OBJDIR)/, ogfput.o ata_kos.o main_kos.o fw_fwcore.o fw_fwmsg.o)

KOS_CFLAGS += -DFW_LAYOUT_16K -I src -I $(FW) -std=gnu11 -Wall -Wextra -Wno-unused-parameter -O2
ifneq ($(TEST_PAUSE_AT),)
  KOS_CFLAGS += -DOGP_TEST_PAUSE_AT=$(TEST_PAUSE_AT)
endif
ifneq ($(OGF_PATH),)
  KOS_CFLAGS += -DOGF_PATH_RAW=$(OGF_PATH)
endif

.DELETE_ON_ERROR:

all: rm-elf $(TARGET)

include $(KOS_BASE)/Makefile.rules

clean:
	-rm -rf build/kos
	-rm -f $(TARGET)

rm-elf:
	-rm -f $(TARGET)

$(OBJDIR):
	mkdir -p $(OBJDIR)

$(OBJDIR)/%.o: src/%.c | $(OBJDIR)
	kos-cc $(KOS_CFLAGS) -c $< -o $@

$(OBJDIR)/fw_%.o: $(FW)/%.c | $(OBJDIR)
	kos-cc $(KOS_CFLAGS) -c $< -o $@

$(OBJS): $(wildcard src/*.h) $(FW)/fwcore.h

$(TARGET): $(OBJS)
	kos-cc -o $(TARGET) $(OBJS)

# make run DC_IP=192.168.10.2
run: $(TARGET)
	dc-tool-ip -t $(DC_IP) -x $(TARGET)

test:
	sh test/run_tests.sh

.PHONY: all clean rm-elf run test
