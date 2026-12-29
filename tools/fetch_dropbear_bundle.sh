#!/bin/sh
# Downloads and assembles a self-contained dropbear SSH server (+ matching
# glibc 2.23) for the camera's armv7 / Linux 3.18 environment, using
# pre-built Entware packages (no cross-compiling needed).
#
# Output: ./dropbear_bin/  -- copy to the camera's writable jffs2 partition,
# e.g. /mnt/data/hack/dropbear_bin/ (this one's small enough for jffs2,
# unlike the alsa-utils bundle).
set -e
BASE="http://bin.entware.net/armv7sf-k3.2"
WORK="$(pwd)/dropbear_work"
OUT="$(pwd)/dropbear_bin"
rm -rf "$WORK" "$OUT"
mkdir -p "$WORK" "$OUT/lib" "$OUT/sbin"

fetch() { curl -sfO "$BASE/$1"; }

cd "$WORK"
fetch dropbear_2022.82-5_armv7-2.6.ipk
fetch libc_2.23-11_armv7-2.6.ipk
fetch libpthread_2.23-11_armv7-2.6.ipk
fetch librt_2.23-11_armv7-2.6.ipk
fetch libssp_8.4.0-11_armv7-2.6.ipk
fetch libgcc_8.4.0-11_armv7-2.6.ipk 2>/dev/null || fetch libgcc_8.4.0-11_armv7-2.6.ipk

extract() {
  d="extracted_$1"
  mkdir -p "$d"
  tar -xf "$1" -C "$d"
  mkdir -p "$d/data"
  tar -xzf "$d/data.tar.gz" -C "$d/data"
}
for f in *.ipk; do extract "$f"; done

cp extracted_dropbear*/data/opt/sbin/dropbear "$OUT/sbin/"
cp extracted_libc*/data/opt/lib/*.so* "$OUT/lib/"
cp extracted_libpthread*/data/opt/lib/*.so* "$OUT/lib/"
cp extracted_librt*/data/opt/lib/*.so* "$OUT/lib/"
cp extracted_libssp*/data/opt/lib/*.so* "$OUT/lib/"
cp extracted_libgcc*/data/opt/lib/*.so* "$OUT/lib/" 2>/dev/null || true

echo "Bundle assembled in $OUT"
echo "Copy to the camera's jffs2, e.g.:"
echo "  scp -r $OUT root@<camera-ip>:/mnt/data/hack/dropbear_bin"
echo
echo "Generate host keys once (on the camera, or anywhere and copy over):"
echo '  DB=/mnt/data/hack/dropbear_bin'
echo '  KEYS=/mnt/data/hack/dropbear_keys'
echo '  mkdir -p $KEYS'
echo '  $DB/lib/ld-2.23.so --library-path $DB/lib $DB/sbin/dropbearkey -t rsa -f $KEYS/rsa'
echo '  $DB/lib/ld-2.23.so --library-path $DB/lib $DB/sbin/dropbearkey -t ecdsa -f $KEYS/ecdsa'
echo '  $DB/lib/ld-2.23.so --library-path $DB/lib $DB/sbin/dropbearkey -t ed25519 -f $KEYS/ed25519'
echo
echo "Run it (see camera_hack_setup.sh for the full idempotent bring-up,"
echo "including the /opt passwd/shadow bind-mount dropbear needs for NSS):"
echo '  $DB/lib/ld-2.23.so --library-path $DB/lib $DB/sbin/dropbear \'
echo '      -E -r $KEYS/rsa -r $KEYS/ecdsa -r $KEYS/ed25519 -p 22'
