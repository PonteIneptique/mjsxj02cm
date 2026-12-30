#!/usr/bin/env python3
"""Fill camera_hack_setup.sh.template's WiFi placeholders from .env and
write the real, deployable script. Never commit the output of this script
back into the repo -- it contains your real WiFi credentials.

Usage:
    python3 render_camera_hack_setup.py [output_path]

Then push the result, e.g.:
    python3 render_camera_hack_setup.py /tmp/camera_hack_setup.sh
    python3 push_to_camera.py /tmp/camera_hack_setup.sh \\
        /mnt/data/hack/camera_hack_setup.sh 755
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import camera_env

HERE = os.path.dirname(os.path.abspath(__file__))
TEMPLATE = os.path.join(HERE, "camera_hack_setup.sh.template")


def main():
    out_path = sys.argv[1] if len(sys.argv) > 1 else "/tmp/camera_hack_setup.sh"

    ssid = camera_env.require("WIFI_SSID")
    psk = camera_env.require("WIFI_PSK")
    tz_name = camera_env.get("TZ_NAME", "UTC")

    with open(TEMPLATE) as f:
        content = f.read()
    content = (
        content.replace("__WIFI_SSID__", ssid)
        .replace("__WIFI_PSK__", psk)
        .replace("__TZ_NAME__", tz_name)
    )

    with open(out_path, "w") as f:
        f.write(content)
    os.chmod(out_path, 0o755)
    print(f"Rendered {TEMPLATE} -> {out_path} (contains your real WiFi credentials, do not commit it)")


if __name__ == "__main__":
    main()
