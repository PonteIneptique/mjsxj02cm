#!/bin/sh
# Downloads and assembles a self-contained ALSA toolset (aplay/arecord/amixer
# + matching glibc 2.27 + libasound/libatopology/libgcc_s) for the camera's
# armv7 / Linux 3.18 environment. Run on a Linux/x86 dev host with curl + tar.
#
# Output: ./alsa_bin/  (copy this whole tree to the camera's SD card, e.g.
# /mnt/sdcard/hacks/alsa/ -- the camera's own jffs2 (/mnt/data) is only ~6MB
# and far too small for this).
#
# Why this exists: the vendor firmware ships no aplay/amixer/arecord at all,
# so there is no way to test the speaker/mic hardware directly without
# fighting through devicekit's buggy sound_play plumbing. This bundle lets
# you bypass it and talk to ALSA (hw:0) directly.
set -e
BASE="http://bin.entware.net/armv7sf-k3.2"
WORK="$(pwd)/alsa_work"
OUT="$(pwd)/alsa_bin"
rm -rf "$WORK" "$OUT"
mkdir -p "$WORK" "$OUT/bin" "$OUT/lib" "$OUT/newlib" "$OUT/share/alsa"

fetch() { curl -sfO "$BASE/$1"; }

cd "$WORK"
# alsa-utils + alsa-lib (armv7-3.2 variant: these happen to need a newer
# glibc than the armv7-2.6 packages used elsewhere in this project)
fetch alsa-utils_1.2.11-1_armv7-3.2.ipk
fetch alsa-lib_1.2.11-2_armv7-3.2.ipk
fetch alsa-ucm-conf_1.2.16.1-1_all.ipk   # only used for share/alsa/alsa.conf path; ucm2/ itself is skipped (FAT32 can't hold its symlinks)
# matching glibc 2.27 + friends (NOT the 2.23 build used for dropbear elsewhere)
fetch libc_2.27-12_armv7-3.2.ipk
fetch libpthread_2.27-12_armv7-3.2.ipk
fetch librt_2.27-12_armv7-3.2.ipk
fetch libssp_8.4.0-12_armv7-3.2.ipk
fetch libgcc_8.4.0-12_armv7-3.2.ipk

extract() {
  d="extracted_$1"
  mkdir -p "$d"
  tar -xf "$1" -C "$d"
  mkdir -p "$d/data"
  tar -xzf "$d/data.tar.gz" -C "$d/data"
}
for f in *.ipk; do extract "$f"; done

cp extracted_alsa-utils*/data/opt/bin/aplay "$OUT/bin/"
cp extracted_alsa-utils*/data/opt/bin/amixer "$OUT/bin/"
cp extracted_alsa-utils*/data/opt/bin/arecord "$OUT/bin/"
cp extracted_alsa-lib*/data/opt/lib/libasound.so.2.0.0 "$OUT/lib/libasound.so.2"
cp extracted_alsa-lib*/data/opt/lib/libatopology.so.2.0.0 "$OUT/lib/libatopology.so.2"
cp extracted_alsa-lib*/data/opt/share/alsa/alsa.conf "$OUT/share/alsa/" 2>/dev/null || true
cp -r extracted_alsa-lib*/data/opt/share/alsa/cards "$OUT/share/alsa/" 2>/dev/null || true
cp -r extracted_alsa-lib*/data/opt/share/alsa/pcm "$OUT/share/alsa/" 2>/dev/null || true
cp -r extracted_alsa-lib*/data/opt/share/alsa/ctl "$OUT/share/alsa/" 2>/dev/null || true
# NOTE: deliberately NOT copying alsa-ucm-conf's ucm2/ tree -- it's full of
# symlinks that busybox tar can extract fine on ext/jffs2 but FAIL on the
# camera's FAT32 SD card ("Operation not permitted"). Not needed for raw
# hw: device access anyway.

cp extracted_libc*/data/opt/lib/*.so* "$OUT/newlib/"
cp extracted_libpthread*/data/opt/lib/*.so* "$OUT/newlib/"
cp extracted_librt*/data/opt/lib/*.so* "$OUT/newlib/"
cp extracted_libssp*/data/opt/lib/*.so* "$OUT/newlib/"
cp extracted_libgcc*/data/opt/lib/*.so* "$OUT/newlib/"

echo "Bundle assembled in $OUT"
echo "Copy it to the camera's SD card (NOT /mnt/data -- too small), e.g.:"
echo "  scp -r $OUT root@<camera-ip>:/mnt/sdcard/hacks/alsa"
echo
echo "Usage on camera (the ELF interpreter path is hardcoded, must invoke explicitly):"
echo '  A=/mnt/sdcard/hacks/alsa'
echo '  LD=$A/newlib/ld-linux.so.3'
echo '  export ALSA_CONFIG_PATH=$A/share/alsa/alsa.conf'
echo '  $LD --library-path $A/newlib:$A/lib $A/bin/amixer -D hw:0 scontrols'
echo '  $LD --library-path $A/newlib:$A/lib $A/bin/aplay   -D hw:0 some.wav'
