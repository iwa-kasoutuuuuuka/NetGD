# cdvar - CD_READ variant test (KallistiOS), LOG R224. Build in the DreamSDK shell (KOS_BASE set):
#   make GDI=<n> CDI=<n> [RET=<n>] [STOCK=1]     -> cdvar.elf
# GDI / CDI = the position (1-based) of the `mksdcard.py --set cdvar` images 20 / 21 in the menu's list
# (`52 82 n`; the folder number when the card's folders are 01, 02, .. without a gap); 0 = skip that image.
# RET = the position to mount at the end (dcload's disc), 0 = stay. STOCK=1: only reads stock was measured on.
# The transport is gdprobe's (../gdprobe/gdraw.c, hash.c).

TARGET = cdvar.elf
OBJS = main.o gdraw.o hash.o

GDI ?= 0
CDI ?= 0
RET ?= 0
STOCK ?= 0

KOS_CFLAGS += -Wall -Wextra -Wno-unused-parameter -I../gdprobe \
	-DCV_GDI=$(GDI) -DCV_CDI=$(CDI) -DCV_RET=$(RET) -DCV_STOCK=$(STOCK)

vpath %.c ../gdprobe

# main.o holds GDI / CDI / RET / STOCK: always rebuilt, so a new value takes without `make clean`.
all: rm-elf rm-main $(TARGET)

rm-main:
	-rm -f main.o

include $(KOS_BASE)/Makefile.rules

clean: rm-elf
	-rm -f $(OBJS)

rm-elf:
	-rm -f $(TARGET)

$(TARGET): $(OBJS)
	kos-cc -o $(TARGET) $(OBJS)

# make run DC_IP=192.168.10.2
run: $(TARGET)
	dc-tool-ip -t $(DC_IP) -x $(TARGET)
