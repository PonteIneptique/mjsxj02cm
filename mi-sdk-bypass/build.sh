#!/bin/sh
# Build mi_sys_init_test.c against the real vendor libmi.so/libmi_isp.so,
# bypassing fetch_av/miio_devicekit entirely. See the main README section
# "Calling Sigmastar's ISP SDK directly" for the full story.
#
# Requires: arm-linux-gnueabihf-gcc (any recent distro package is fine --
# the whole point of the -nostdlib/-nostartfiles/custom-_start trick below
# is that the host's glibc version becomes irrelevant).
set -e
arm-linux-gnueabihf-gcc -marm -nostdlib -nostartfiles \
  -o mi_sys_init_test mi_sys_init_test.c \
  -L. -lmi -lmi_isp \
  -Wl,-rpath,/mnt/data/lib:/lib -Wl,-e,_start
echo "built ./mi_sys_init_test -- push with tools/push_to_camera.py and run as:"
echo "  timeout 20 env LD_LIBRARY_PATH=/mnt/data/lib:/lib LD_PRELOAD=/lib/libm.so.6 ./mi_sys_init_test"
echo "(stop fetch_av first: cd /etc/perp && perpctl d fetch_av -- MI_SYS is a"
echo " singleton-style resource manager, do not race it against a live fetch_av)"
echo
echo "LD_PRELOAD=/lib/libm.so.6 is required: libOMX_BELA.so uses sqrt() but"
echo "doesn't declare libm as NEEDED, relying on fetch_av having already"
echo "loaded it. Without this MI_SYS_Init fails with 'undefined symbol: sqrt'"
echo "inside its OMX component setup (see dlopen_interpose.c for how this was"
echo "actually diagnosed -- an LD_PRELOAD dlopen() logger, far more reliable"
echo "than guessing from disassembly)."
echo
echo "The timeout is NOT optional: a successful-enough MI_SYS_Init() spawns"
echo "background threads; this test's exit_group kills the process cleanly,"
echo "but if something still goes wrong, a shell-side timeout is the only"
echo "thing standing between you and a hung SSH session needing a physical"
echo "power cycle to recover (this happened once already -- see README)."
