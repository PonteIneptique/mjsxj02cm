#!/bin/sh
# Installed as U-Boot's init= target in place of /linuxrc. Does NOT replace
# the stock boot: it kicks off our WiFi+SSH bring-up in the background, then
# hands off to the real /linuxrc exactly as if it had been init all along.
# To fully undo: in U-Boot, `setenv bootargs <original>; saveenv` to restore
# init=/linuxrc (original value is kept in logs/ and in the camera's own
# printenv output captured before this change).
( /mnt/data/hack/camera_hack_setup.sh & ) >/dev/null 2>&1
exec /linuxrc "$@"
