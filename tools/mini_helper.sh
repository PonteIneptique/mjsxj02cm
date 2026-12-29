#!/bin/sh
# Minimal miio_client helper: answers _internal.request_dinfo only.
# Never touches WiFi (no wifi_start.sh dependency, no wifi_conf/req_wifi_conf_status handling).
export LD_LIBRARY_PATH=/mnt/data/lib
export PATH=/mnt/data/bin:$PATH
MIIO_RECV_LINE="/mnt/data/bin/miio_recv_line"
MIIO_SEND_LINE="/mnt/data/bin/miio_send_line"
FACTORY="/mnt/data/bin/factory"

send_helper_ready() {
    $MIIO_SEND_LINE '{"method":"_internal.helper_ready"}'
}

respond_dinfo() {
    did=`$FACTORY get did`
    key=`$FACTORY get key`
    vendor=`$FACTORY get vendor`
    mac=`$FACTORY get mac`
    model=`$FACTORY get model`
    resp="{\"method\":\"_internal.response_dinfo\",\"params\":{"
    [ x"$did" != x ] && resp="$resp\"did\":$did"
    [ x"$key" != x ] && resp="$resp,\"key\":\"$key\""
    [ x"$vendor" != x ] && resp="$resp,\"vendor\":\"$vendor\""
    [ x"$mac" != x ] && resp="$resp,\"mac\":\"$mac\""
    [ x"$model" != x ] && resp="$resp,\"model\":\"$model\""
    resp="$resp}}"
    echo "responding: $resp"
    $MIIO_SEND_LINE "$resp"
}

respond_dtoken() {
    miio_token=`$FACTORY get miio_token`
    if [ x"$miio_token" = x ]; then
        miio_token=`mortoxc get nvram default miio_token`
    fi
    miio_country=`mortoxc get nvram default miio_country`
    echo "responding token: $miio_token"
    $MIIO_SEND_LINE "{\"method\":\"_internal.response_dcountry\",\"params\":\"${miio_country}\"}"
    $MIIO_SEND_LINE "{\"method\":\"_internal.response_dtoken\",\"params\":\"${miio_token}\"}"
}

respond_wifi_conf_status() {
    # Pure status query (read-only) - never calls wifi_start.sh.
    bind_status=`mortoxc get nvram default bind_status`
    if [ x"$bind_status" = x"ok" ]; then
        $MIIO_SEND_LINE '{"method":"_internal.res_wifi_conf_status","params":1}'
    else
        $MIIO_SEND_LINE '{"method":"_internal.res_wifi_conf_status","params":0}'
    fi
}

send_helper_ready
while true; do
    BUF=`$MIIO_RECV_LINE`
    if [ $? -ne 0 ]; then
        sleep 1
        continue
    fi
    echo "got: $BUF"
    case "$BUF" in
        *_internal.request_dinfo*) respond_dinfo ;;
        *_internal.request_dtoken*) respond_dtoken ;;
        *_internal.req_wifi_conf_status*) respond_wifi_conf_status ;;
        *_internal.wifi_start*) : ;; # deliberately ignored - never touch WiFi
        *) : ;;
    esac
done
