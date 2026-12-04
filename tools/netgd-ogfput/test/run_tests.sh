#!/bin/sh
# netgd-ogfput host tests (plain gcc, no KOS):  sh test/run_tests.sh
# fwcore.c / fwmsg.c are netgd-fwupd's, built here for the 16 KB layout (-DFW_LAYOUT_16K).
set -e
cd "$(dirname "$0")"
FW=../../netgd-fwupd
SRC="test_ogfput.c fakedrive.c ../src/ogfput.c $FW/fwcore.c $FW/fwmsg.c"
FLAGS="-std=gnu11 -Wall -Wextra -g -DFW_LAYOUT_16K -I../src -I$FW"
gcc $FLAGS -fsanitize=address,undefined -o test_ogfput $SRC 2>/dev/null \
  || gcc $FLAGS -o test_ogfput $SRC
./test_ogfput
