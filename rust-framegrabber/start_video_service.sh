#!/bin/sh
# Starts rtspserver (vendor binary, unmodified) and feeds it from our own
# rust-fg-rtsp instead of the vendor framegrabber. Neither is perp-supervised,
# so this script also acts as their respawn/watchdog loop. Safe to run again
# by hand; it only starts what isn't already running.
LOG=/mnt/data/hack/rust-framegrabber/video_service.log
exec >>"$LOG" 2>&1
echo "=== start_video_service.sh starting $(date) ==="

RTSP_BIN=/mnt/sdcard/hacks/rtsp-server/bin/rtspserver
RTSP_PIPE=/mnt/data/etc/framegrabber/rtsp_mainstream
RUST_FG=/mnt/data/hack/rust-framegrabber/rust-fg-rtsp

[ -p "$RTSP_PIPE" ] || mkfifo "$RTSP_PIPE"

if ! ps w | grep -v grep | grep -q "$RTSP_BIN"; then
    (cd "$(dirname "$RTSP_BIN")" && ./rtspserver -c ../config/config.json -m "$RTSP_PIPE" &)
    sleep 1
fi

# Kill any leftover *vendor* framegrabber feeding the same pipe, so there's
# only ever one writer (ours).
for p in $(ps w | grep -v grep | grep 'framegrabber -f' | awk '{print $1}'); do
    kill -9 "$p" 2>/dev/null
done

export LD_LIBRARY_PATH=/mnt/data/lib:/lib:/usr/lib
while true; do
    if ! ps w | grep -v grep | grep -q "$RUST_FG"; then
        echo "$(date): (re)starting rust-fg-rtsp"
        "$RUST_FG" &
    fi
    sleep 10
done
