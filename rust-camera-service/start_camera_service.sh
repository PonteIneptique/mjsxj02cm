#!/bin/sh
# Starts the on-camera HTTP service (pan/tilt + night mode, both via the
# camera's own miIO agent on 127.0.0.1:54321) and keeps it running. Not
# perp-supervised, so this is also its watchdog loop, same pattern as
# start_video_service.sh.
SVC_DIR=/mnt/data/hack/camera-service
LOG="$SVC_DIR/service.log"
exec >>"$LOG" 2>&1
echo "=== start_camera_service.sh starting $(date) ==="

export CAMERA_TOKEN="$(cat "$SVC_DIR/camera_token")"
export CAMERA_IP=127.0.0.1
export BIND_ADDR=0.0.0.0:8081
export STATE_FILE="$SVC_DIR/motor_state.json"

while true; do
    if ! ps w | grep -v grep | grep -q "$SVC_DIR/ipc009-camera-service"; then
        echo "$(date): (re)starting ipc009-camera-service"
        "$SVC_DIR/ipc009-camera-service" &
    fi
    sleep 10
done
