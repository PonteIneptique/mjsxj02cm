# IPC009 PTZ Camera — Home Assistant integration

A real, installable custom integration: one HA "device" with a camera
entity (RTSP, via HA's own `stream` component — no video code of ours) and
six button entities (pan left/right, tilt up/down, center, set home), all
talking to `../rust-motor-api/` over plain HTTP. No YAML editing, no
Python reimplementation of the camera protocol inside Home Assistant —
this integration is a thin UI wrapper around the already-proven Rust
binary.

This replaces the older `configuration.yaml.snippet` + `dashboard_card.yaml`
approach (kept in this folder for reference / if you'd rather not install a
custom_component at all) with a proper config-flow-driven device.

## Requirements before installing

1. The camera's own `framegrabber` + `rtspserver` running (see the main
   README's "Video" section) — gives you the RTSP URL.
2. `rust-motor-api` running somewhere on your LAN (see its own README) —
   gives you the base URL (e.g. `http://192.168.1.50:5002`).

## Install option A: HACS custom repository

HACS installs from a *git repository whose root* contains `hacs.json` and
`custom_components/<domain>/` — which is exactly this `homeassistant/`
folder's layout, but **not** the layout of the whole `mi-camera-262544203`
project (that has tools/, webapp/, images/, etc. alongside it). To use
HACS, push just this folder's contents to their own git repo first:

```sh
cd homeassistant
git init
git add .
git commit -m "IPC009 PTZ Camera HA integration"
git remote add origin git@github.com:<you>/ipc009-ptz-ha.git
git push -u origin main
```

Then in Home Assistant: HACS → the "⋮" menu → **Custom repositories** →
paste your repo URL → category **Integration** → add → find "IPC009 PTZ
Camera" in HACS → Download → restart Home Assistant.

(Before pushing, replace the placeholder GitHub URLs in
`custom_components/ipc009_ptz/manifest.json` with your actual repo URL —
not required for it to work, just for HACS's own metadata links.)

## Install option B: manual copy (always works, no git/HACS needed)

```sh
# on the machine running Home Assistant:
cp -r custom_components/ipc009_ptz <your-ha-config-dir>/custom_components/
```

Then restart Home Assistant.

## Setup (either install path)

Settings → Devices & Services → **Add Integration** → search "IPC009 PTZ
Camera" → enter a name, the `rust-motor-api` base URL, and the camera's
RTSP URL. One device appears immediately with all 8 entities, ready to drop
onto a dashboard as a `picture-entity` card or an auto-generated device
page (Settings → Devices & Services → the device → it already groups
everything for you).

Left/right move in 5-step bursts, up/down in 2-step bursts (tilt has much
less physical travel before its hard stop) — to change this, edit the
`BUTTONS` list in `custom_components/ipc009_ptz/const.py` and reinstall/
restart.

Two different "go to a known position" buttons:

- **Find center (self-calibrating)** — runs `rust-motor-api`'s
  `/autohome`: drives both axes to their real hardware hard stops, measures
  the actual range, and walks to the midpoint. Takes 30-60 seconds for
  real (it's actually moving the motor against both physical limits), and
  needs no manual positioning at all — this is genuine "homing finds the
  spot itself." Run it once after setup, or any time you suspect drift.
- **Center** — the fast, everyday button. Just walks back to wherever
  "Find center" (or a manual "Set current position as home") last
  established, using a relative pan/tilt counter `rust-motor-api` tracks
  itself and persists across its own restarts.

See the main README's "Step size and centering" section for the full
reasoning and the measured hardware ranges (pan: 48 steps end to end;
tilt: ~18-23, with some run-to-run variance from real mechanical slop).
