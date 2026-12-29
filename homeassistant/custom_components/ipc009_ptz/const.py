"""Constants for the IPC009 PTZ integration.

This integration deliberately does not re-implement the miIO LAN protocol in
Python. It is a thin UI/entity wrapper around rust-motor-api (see
../../rust-motor-api/), which already does that encrypted UDP talking to the
camera, reliably, and is kept running as its own small process/service. All
this integration does is issue plain HTTP calls to it and expose the result
as Home Assistant entities under one device.
"""

DOMAIN = "ipc009_ptz"

CONF_NAME = "name"
CONF_API_URL = "api_url"
CONF_RTSP_URL = "rtsp_url"

DEFAULT_NAME = "IPC009"

# (key, button label, icon, HTTP path on rust-motor-api, request timeout)
# /autohome drives both axes to their hardware hard stops to self-calibrate
# a true center (see rust-motor-api's README/source) -- takes 30-60s for
# real, so it needs a much longer timeout than the rest.
BUTTONS = [
    ("move_left", "Pan left", "mdi:arrow-left-bold", "/move/left/5", 10),
    ("move_right", "Pan right", "mdi:arrow-right-bold", "/move/right/5", 10),
    ("move_up", "Tilt up", "mdi:arrow-up-bold", "/move/up/2", 10),
    ("move_down", "Tilt down", "mdi:arrow-down-bold", "/move/down/2", 10),
    ("center", "Center", "mdi:image-filter-center-focus", "/center", 15),
    ("set_home", "Set current position as home", "mdi:home-plus", "/sethome", 10),
    ("autohome", "Find center (self-calibrating)", "mdi:crosshairs-gps", "/autohome", 90),
]
