# Xiaomi/Chuangmi IPC009 ("mijia_camera") — cloud-free local takeover

## TL;DR

Took over a Xiaomi `chuangmi.camera.ipc009` through its UART debug header
(no flash reflash, no soldering to the flash chip, nothing written to
squashfs) so it runs fully on the local network with **no Xiaomi cloud
account**. Persistent SSH + WiFi survive reboots. Live RTSP video, pan/tilt
motor control (via the real miIO protocol, plus a fully reverse-engineered
direct-SPI path), and night-mode IR control all work locally, wired into
Home Assistant through a small custom Rust HTTP API — speaker/mic are the
only things that don't work. Everything here is parameterized through a
`.env` file (see `.env.example`) so the repo can be shared without leaking
real WiFi/SSH credentials. Start at [Hardware](#hardware) for the physical
access method, or [Replay checklist](#replay-checklist-for-a-new-unit) for
the condensed step list if you have another unit in hand.

Full writeup of taking over a `chuangmi.camera.ipc009` (firmware 3.4.6) via its
UART debug header, so it can be used entirely on the local network with no
Xiaomi cloud account, while keeping every change reversible (nothing written
to squashfs; everything lives in the writable jffs2 partition or the SD card).

This device: `did=262544203`, `mac=50:EC:50:25:60:24`, `model=chuangmi.camera.ipc009`.

**If you find another of these cameras**: this directory plus `tools/`,
`webapp/`, and `rust-motor-api/` should get you from "camera in hand" to
"video + motor + SSH, no cloud" again. See
[Replay checklist](#replay-checklist-for-a-new-unit) at the bottom for the
condensed step list.

**Setup**: this repo is written to be shareable without leaking anyone's
network credentials. Copy `.env.example` to `.env` at the repo root, fill
in your own `CAMERA_IP`, `CAMERA_SSH_PASSWORD`, `CAMERA_TOKEN`, WiFi
SSID/password, etc. Everything below reads from that file (nothing is
hardcoded); `.env` itself is gitignored.

## Hardware

![Board photo 1](images/board1.jpg)
![Board photo 2](images/board2.jpg)
![Board UART pads, measured](images/board_uart_pads_annotated.png)
![Board diagram](images/board_diagram.svg)

- SoC: MStar/Sigmastar `INFINITY3 MSC000A-S03A-64M`, board marked `LSAM023E1-1`.
- Linux 3.18.30, armv7, squashfs root (`/dev/mtdblock2`, read-only) + jffs2
  data partition (`/dev/mtdblock3` -> `/mnt/data`, writable, only ~6MB).
- A microSD card is mounted at `/mnt/sdcard` — 20GB+ typically, FAT32,
  **does not support symlinks** (bit us twice, see tools/alsa-bundle notes).
- UART debug header on the board: 3.3V TTL, `115200 8N1`. Used with a CP2102
  USB-UART adapter (`/dev/ttyUSB0` on the dev host). This did require
  soldering a wire down for a stable, permanent connection (the header pads
  are not pin-through, so an alligator-clip/pogo-pin approach didn't hold
  reliably for repeated reboots) — flash chip was never removed or touched.
- **Soldering note, honestly**: the designated `GND` pad (top-left of the
  board, see the annotated photo/diagram above) was hard to get solder to
  stick to — a large ground-plane pour under that pad pulls heat away
  faster than a small iron/hand can keep up with, a very common beginner
  trap and not a sign anything was wrong with the board. It never took a
  clean joint. The round pad just north of the camera lens/sensor module
  (visible in the diagram, also tied to ground) worked fine as a substitute
  and is what's actually used.
- We could **not** identify the camera sensor's own FPC/ZIF connector from
  photos alone; the board regions we *could* identify are the motor driver
  outputs (`OUTA1/A2`, `OUTB1/B2`, `OUTC1/C2`), IR illuminator (`IRP`/`IRN`,
  `VLEDA`/`VLEDB`), and audio (`SPK+`/`SPK-`/`MIC`).

## What works

| Feature | Status | Notes |
|---|---|---|
| WiFi + SSH, survives reboot | ✅ | via a crontab hook, see [Persistence](#persistence-wifi--ssh-across-reboots) |
| Live video (local, no cloud) | ✅ | RTSP relay of the vendor's own `fetch_av`, see [Video](#video) |
| Pan/tilt motor control | ✅ | direct encrypted miIO LAN protocol, see [Motor](#motor-control) |
| Speaker (play sound) | ❌ | raw ALSA playback succeeds (confirmed via direct `aplay`) but nothing audible; see [Audio](#audio-speakermic----not-working) |
| Microphone capture | ❌ | raw ALSA capture gets permanent `overrun`, never produces samples |
| Local web app (video + motor buttons) | ✅ | `webapp/app.py` + `video_server.py`, see [Web app](#local-web-app) |
| Rust motor API (no Python) | ✅ | `rust-motor-api/`, see [Rust motor API](#rust-motor-api) |
| Home Assistant | ✅ | generic camera + Rust motor API, no Python, no custom component; see `homeassistant/` |

Audio (both directions) is suspected to be a **physical connector issue**,
not firmware — the entire software stack was verified working right up to
the ALSA hardware boundary (correct volume, correct mixer routing, correct
negotiated sample format, successful PCM write with zero errors) with
nothing left unverified except the physical `SPK+`/`SPK-`/`MIC` wiring,
which was disturbed during reassembly. Worth checking that connector first
if you want working audio.

## Persistence: WiFi + SSH across reboots

`/etc/crontab` on this firmware is a **symlink to `/mnt/data/etc/crontab`**
(writable), and `/etc/init.d/S61crond` installs it fresh on every boot via
`crontab -c /var/run/cron /mnt/data/etc/crontab`. That's the hook: append a
job there and it runs every boot without ever touching squashfs.

Two **separate, independently-buggy** vendor scripts fight over WiFi if left
enabled (the device was never genuinely cloud-paired, so their nvram
credentials are empty/wrong, causing endless competing `wpa_supplicant`
instances that prevent the network from ever coming up cleanly):

- `/mnt/data/bin/miio_client_helper_nomqtt.sh` — disable: `mv` it to `.disabled`.
- `/mnt/data/bin/wifi_start.sh` (invoked directly by `/etc/init.d/S41wifi`) —
  **this was the actual main culprit**, found only after disabling the first
  script wasn't sufficient alone. Disable the same way.

But disabling `miio_client_helper_nomqtt.sh` entirely breaks something you
*do* need: it also answers `_internal.request_dinfo`, which `miio_client`
needs to learn its own real `device_id`. Without that, the device reports
`device_id=0` and **every encrypted LAN command silently fails** (this is
what breaks motor control if you only did the "obvious" fix). The real fix:
a minimal replacement, `tools/mini_helper.sh`, which answers only
`_internal.request_dinfo` / `_internal.request_dtoken` /
`_internal.req_wifi_conf_status` and never touches WiFi at all.

Also needed once: `mortoxc set nvram default power normal` — otherwise
`miio_devicekit` logs `"Power status current is OFF, Could not set motor"`
and refuses all motor commands.

Everything above (dropbear SSH + `mini_helper.sh` + the nvram fix) is
brought up idempotently every boot by `tools/camera_hack_setup.sh`, installed
via that crontab hook (see the file's header comment for the exact cron
line). **Important**: `tools/mini_helper.sh` itself is invoked from inside
`camera_hack_setup.sh` — if you change one, keep the other in sync.

## Video

The vendor's own `fetch_av` binary (OMX/MStar ISP capture+encode) already
produces real HEVC video once the system boots normally — the thing you're
actually missing is a way to *view* it locally, since the vendor pipeline
(`miio_stream`) only does TUTK P2P cloud relay (needs a cloud-issued
`p2p_uid`, won't work in this setup).

Fix: a small home-grown tool (`framegrabber`, built against the vendor's own
`libshbf.so`/`libshbfev.so` shared-buffer broadcast library that `fetch_av`
already publishes frames on — it's a *consumer*, not a competing process, so
no resource contention with `fetch_av`) writes frames to a named pipe, and
`rtspserver` serves that pipe as RTSP:

```sh
export LD_LIBRARY_PATH=/mnt/data/lib
cd /mnt/sdcard/hacks/framegrabber/bin/ipc009
./framegrabber -f /mnt/data/etc/framegrabber/rtsp_mainstream -c 1 &   # -c 1 = substream, see below
cd /mnt/sdcard/hacks/rtsp-server/bin
./rtspserver -c ../config/config.json -m /mnt/data/etc/framegrabber/rtsp_mainstream &
```

View with: `ffplay rtsp://<camera-ip>:8554/mainstream` or any RTSP client.
**Not yet persisted across reboots** — these two binaries live on the SD
card (not jffs2, too small) and need to be started by hand (or wired into
`camera_hack_setup.sh`) after every boot.

### Reducing camera CPU usage: channel 0 vs channel 1

`fetch_av` actually encodes **two channels continuously, regardless of
what's being watched** — `-c 0` (the full 1920x1088 "mainstream") and `-c 1`
(a 640x360 "substream", per the vendor's own boot-time config in
`/etc/init.d/S00init`: `mi.vi.sub.width 640` / `mi.vi.sub.height 360`).
`framegrabber`'s `-c` flag just picks which one *you* consume — it doesn't
change what `fetch_av` is doing internally either way.

Measured impact on this hardware (single ARM core): `fetch_av` at idle
(nobody watching) sits around 8% CPU; with an active viewer it rises to
~18-24% on channel 0, vs. ~10-12% on channel 1 — roughly **half the CPU for
an active stream**, for a real (not just relabeled) 640x360 vs 1920x1088
picture. `rtspserver`'s advertised SDP resolution stays "1920x1088" either
way (hardcoded in that binary, not in `config.json`) — cosmetic only, every
RTSP client we tried (ffmpeg/ffplay) correctly autocorrects from the actual
HEVC bitstream headers regardless.

Channel 1 is the better default if you mainly want "is anything there" /
motor-control monitoring; switch to channel 0 only when you actually need
full detail for something specific, and expect it to cost real CPU shared
with the motor driver (see
[Motor latency while video is streaming](#motor-latency-while-video-is-streaming)
— that section's fix plus this one together got a channel-0 stream's motor
response from routinely failing after 20-40s down to consistently
sub-40ms).

(Earlier in this project, intermittent `POLLERR`/`VSRC_ERR` video failures
were wrongly diagnosed as a hardware fault — they turned out to be an
artifact of a partial/manual boot sequence missing something the real stock
init chain does correctly. A fully-stock boot has clean, stable video.)

## Motor control

The pan/tilt motor is driven through the device's own **encrypted miIO LAN
protocol** (UDP 54321, AES-128-CBC, key/iv derived from the token) using the
`set_motor` method — this is the same protocol the Mi Home app would use,
just sent directly instead of through Xiaomi's cloud.

```python
from miio import ChuangmiCamera
from miio.chuangmi_camera import Direction
cam = ChuangmiCamera("<camera-ip>", "<token-hex>", model="chuangmi.camera.ipc009")
cam.rotate(Direction.Left)   # Left=1, Right=2, Up=3, Down=4
```

Token: read from this unit's own nvram, never hardcoded anywhere in this
repo (see `.env.example` -> `CAMERA_TOKEN`) — every unit has a different
one. Get yours over SSH with `factory get miio_token` or `mortoxc get nvram
default miio_token`; it comes back as ASCII (e.g. `AbCdEfGhIjKlMnOp`), but
the Python `miio` library and this repo's Rust services both want it
hex-encoded — convert with `python3 -c "import sys; print(sys.argv[1].encode().hex())" '<ascii-token>'`.

A `right overflow` / `down overflow` error response is **success**, not
failure — it means the command reached the motor driver fine and the arm is
just at its physical travel limit in that direction.

**Known fragile point**: `miio_devicekit` (the process that owns the motor
driver) can get permanently wedged — stops ACKing `set_motor` commands at
all, with no error in its own log — if it receives **overlapping/concurrent**
commands, or if you restart it with `perpctl` instead of a full reboot (a
perp-level restart does not redo the GPIO/PWM hardware setup that only runs
at boot). If the motor ever stops responding: don't bother restarting the
`miio_devicekit` process, just reboot the whole camera — this reliably fixes
it, and persistence (above) means it survives.

### Motor latency while video is streaming

Motor commands were initially flaky (multi-second delay, occasionally
outright "no response") *specifically while the video stream was actively
being pulled*, even though CPU wasn't fully pegged (~60-70% idle). Root
cause: this SoC's single ARM core is shared between `fetch_av` (encoding
video, ~18-24% CPU on its own) and `miio_devicekit`/`miio_agent` (handling
the motor command), and several **unused vendor cloud/OTA daemons were also
running and adding scheduling noise** on top of that — none of them do
anything useful in a cloud-free local setup:

- `miio_stream` — TUTK P2P cloud video relay (useless here; was also
  uselessly polling for a `p2p_uid` that will never arrive, every few
  seconds, forever)
- `miio_cloud` — cloud connection/heartbeat
- `miio_ota` — auto-update daemon (actively **risky** to leave running: a
  vendor OTA push would overwrite every hack in this document)
- `miio_record` — cloud-triggered recording
- `miio_nas` — cloud/NAS sync

Disabled the same reversible way as `wifi_start.sh` earlier — **except**
these are perp-supervised services, not init.d scripts, so renaming the
directory (`mv /etc/perp/miio_stream miio_stream.disabled`, etc.) only takes
effect on perpd's *next fresh start* (i.e. next reboot); its already-running
supervisor loop for a service keeps respawning it from memory regardless of
what you do to the directory on disk until then. After one more reboot to
let perpd re-scan, motor commands typically return in well under a second
even with video actively streaming (down from routinely failing outright
after 20-40s). Some variance remains (a few seconds, occasionally) — this is
a single modest ARM core doing real work, not a bug, and no longer the
hard failures seen before.

**Left alone on purpose**: `miio_sdcard` (it's the process that actually
mounts `/mnt/sdcard` at boot — the video pipeline and the ALSA bundle both
depend on that mount existing) and `miio_algo` (motion-detection, harmless
at idle, left in case you want that feature later).

### Step size and centering

`set_motor` has no client-settable step size — `miio_devicekit`'s own log
strings mention a `"set_motor step: %d"` value, but it's computed
internally per fixed operation, not read from the request JSON (confirmed:
adding an extra `"step"` key to the params had zero effect on movement).
Each call is one small fixed physical increment, always.

For a *visibly* bigger movement per button press, the only real option is a
**burst of single-step calls** (see `rust-motor-api`'s `/move/<dir>/<n>`),
spaced ~250ms apart to match the motor's real physical cadence — send them
faster than that and they just queue/drop rather than actually moving
further.

The device's own response *does* carry an `angle`/`elevation` pair that
looked at first like live absolute position feedback — but on this unit it
turned out to be a **monotonically increasing lifetime odometer**: driving
one axis repeatedly just kept counting up past 100+ with no sign of
saturating, so it's not usable to compute a numeric "true center." The
`nvram:default:motor` value doesn't live-update either (checked earlier),
and the firmware's own `motor_reset` flag is read only once at
`devicekit`'s process startup, not live-triggerable without restarting
`devicekit` — which is the one thing known to wedge it (see above). So
there's no absolute center this hardware/firmware combination will hand
you.

What **is** reliable: `set_motor` does return a real `*** overflow` error
(`left overflow`/`right overflow`/`up overflow`/`down overflow`) exactly
when a hard physical travel limit is hit, and that response is
trustworthy and **reproducible** — measured by walking each axis to both
of its limits and counting steps between them: pan's full range is 48
steps (`left overflow` to `right overflow`), tilt's is ~18-23 steps (some
run-to-run variance here — real mechanical backlash/slop in a cheap geared
mechanism, not a bug; don't expect pixel-perfect repeatability from this).

This turned the original plan ("track a relative counter, you manually
point it and call it home") into something better: `rust-motor-api`'s
**`/autohome`** finds center *from the hardware itself*, with no manual
step at all — drive to one hard stop (an absolute, physically-anchored
reference, so it self-corrects any drift in the tracked counter), measure
the full range by driving to the opposite stop, walk back to the midpoint,
store that as home. Takes 30-60 seconds (it's really moving the motor to
both physical limits), but it's genuinely a from-scratch "find the spot
itself" homing, not a stored arbitrary point. `/center` stays fast for
everyday use — it just walks back to whatever `/autohome` (or a manual
`/sethome`, still available to fine-tune the default framing on top of the
discovered anchor) last established, using the same relative counter,
persisted to disk. Either way, it's a "return to a known, reproducible
position" button rather than a factory/vendor center (this hardware
doesn't expose one at the protocol level) — but it's now derived from real
physical reference points instead of an arbitrary one.

## Audio (speaker/mic) — not working

Full diagnostic trail, since it rules out everything *except* hardware:

- `devicekit`'s only exposed trigger (`sound_play`, set via nvram write +
  `mortoxd` notify) silently fails — logs `sound_play msg error: ready` with
  zero corresponding reaction in `fetch_av`'s log, meaning the request dies
  inside `devicekit` before ever reaching `fetch_av` (which is the process
  that actually owns the ALSA playback fd).
- Raw ALSA access (via `tools/alsa-bundle/`, bypassing `devicekit` entirely)
  shows: `Main` mixer volume already at 61%, correctly routed to `DMA
  Reader`, hardware accepts 48kHz mono S16_LE cleanly (within its supported
  `8000–48000` range), and `aplay` completes with **zero errors**. Nothing
  audible regardless.
- No GPIO-based amp-enable exists in `fetch_av`'s code (checked via
  `strings`) — this SoC drives the speaker purely through the ALSA codec
  itself, so there's no separate hardware-enable line to chase.
- Mic capture (`arecord` on `pcmC0D0c`) gets permanent `overrun!!!` from the
  first instant, even with a maxed-out buffer and the device confirmed
  exclusively free — a lower-level failure to ever get real samples flowing,
  not a timing/scheduling artifact.

Since mic and speaker are literally the same codec device pair
(`pcmC0D0c`/`pcmC0D0p`), a single disturbed connector explains both. If you
hit the same thing on another unit, check the `SPK+`/`SPK-`/`MIC` header
before assuming it's a firmware problem — the software stack checks out
clean all the way to the metal.

## Local web app

Two small processes, run **separately on purpose**:

- `webapp/app.py` (port 5000, Flask) — serves the page only. It does
  **not** talk to the camera at all anymore — the page's own JS calls
  `rust-motor-api` directly from the browser (CORS-enabled there for
  exactly this), cutting out a whole slow hop. The original design was
  browser → Flask → python-miio → camera; python-miio's per-call overhead
  (socket + handshake + construct-library parsing, all in Python) was the
  main remaining source of the "response time is a bit awful" complaint
  once the camera-side CPU contention was already fixed. Measured after
  this change, with video actively streaming: **consistently 28-50ms**
  end to end for a motor command, down from python-miio's roughly
  200ms-plus per call even in the best case. Flask is kept only because
  it's a trivial way to serve one static page.
- `webapp/video_server.py` (port 5001) — live MJPEG view, transcoded from
  the RTSP relay above. Unaffected by the above, still Python/ffmpeg.

```sh
pip install flask
# build rust-motor-api first (see its own section below) and run it on 5002
cd webapp && python3 app.py &
python3 video_server.py &
```

The page itself: a D-pad (left/right move 5 steps per tap, up/down 2 —
see [Step size and centering](#step-size-and-centering) for why they
differ), a center button, "set current position as home", and "find
center" (runs the full self-calibrating `/autohome`, ~30-60s, hits both
physical hard stops on each axis — see
[Rust motor API](#rust-motor-api)). Same control set as the Home Assistant
integration, same backend.

Gotchas that cost real debugging time:

- `-vsync 0` together with `-r 10` is **contradictory** in recent ffmpeg and
  makes it exit immediately with `Invalid argument` on every single
  invocation (silently — the Python generator just never yields anything,
  looks exactly like "video doesn't work" with no obvious error unless you
  run the ffmpeg command by hand and read stderr). Dropped `-vsync 0`
  entirely; `-r 10` alone is enough to pace the output.
- The video and motor routes were originally in **one process**. Even on
  separate threads, the MJPEG frame-parsing loop (continuous `bytes.find()`
  scanning) was CPU-hot enough that the real-world effect was identical to
  the camera-side CPU contention described in
  [Motor latency while video is streaming](#motor-latency-while-video-is-streaming) —
  moving video into its own OS process fixed the GIL-contention part of
  that; removing the Python motor path from the page entirely (this
  section) addressed the remaining, separate per-call-overhead part.

## Home Assistant

See `homeassistant/`, in two forms — pick whichever you'd rather maintain:

- **`homeassistant/custom_components/ipc009_ptz/`** — an actual installable
  custom integration (HACS-able as your own repo, or a manual folder copy;
  see `homeassistant/README.md`). Gives you a real config-flow setup (no
  YAML editing), one HA device grouping a camera entity + 6 button entities
  (pan/tilt/center/set-home), with an auto-generated device page. This is
  the recommended path — **this is what the install instructions below
  are for.**
- **`configuration.yaml.snippet` + `dashboard_card.yaml`** — the original
  YAML-paste approach (`rest_command:` + `script:` + a manual Lovelace
  card), kept for reference or if you'd rather not install a
  custom_component at all.

Either way: no Python runs *inside* Home Assistant talking to the camera
protocol directly — HA's own `generic`/`stream` component pulls RTSP
straight from the camera's relay, and pan/tilt goes through plain HTTP
calls to the Rust binary in `rust-motor-api/`. (The custom integration's
own glue code is necessarily Python, since all HA integrations are — but
it does no protocol work itself, just HTTP calls out to the already-proven
Rust server.) The standalone `webapp/` Flask app is unrelated to either —
it's only for the separate non-HA browser page.

Left/right move in 5-step bursts and up/down in 2-step bursts by default
(the tilt axis has much less physical travel — see
[Step size and centering](#step-size-and-centering)); tune to taste in
`custom_components/ipc009_ptz/const.py`'s `BUTTONS` list, or in
`configuration.yaml.snippet`'s `rest_command:` URLs if using the YAML path.

## Rust motor API

**Deployment note**: this needs to run somewhere always-on, which is *not*
your everyday desktop, and if Home Assistant itself runs as HA OS (an
appliance-style install, including "HA OS in a VM") that VM's own disk
isn't a safe place either — any OS update can wipe changes made outside
its supported mechanisms. Same story one level down if the hypervisor
underneath is **TrueNAS SCALE**: its own host OS is a managed appliance
too, so the supported way to run a persistent custom service there is a
**TrueNAS App** (Docker), not a hand-installed systemd unit. See
`Dockerfile` + `docker-compose.yml` in this folder, and their header
comments, for the TrueNAS Apps UI steps (build the image locally over SSH
so no registry is needed, "Custom App" / "Launch Docker Image", mount a
host path to `/data` so the home position in
[Step size and centering](#step-size-and-centering) survives
updates). Confirmed working end-to-end this way: built, ran as a
container, moved the real motor from inside it, state persisted under
`/data`. If your setup is plain Linux you fully control instead (not an
appliance), the simpler systemd-unit approach below still applies as-is.

`rust-motor-api/` — a ~500KB release binary, no runtime dependencies beyond
libc, implementing just enough of the miIO LAN protocol (UDP 54321,
AES-128-CBC) to send `set_motor`. Ported directly from python-miio's
`protocol.py`/`miioprotocol.py` (ground-truthed against this exact device
this session, not guessed), with the wire format documented in the source
comment at the top of `src/main.rs`.

```sh
cd rust-motor-api
cargo build --release
CAMERA_IP=<camera-ip> CAMERA_TOKEN=<token-hex> BIND_ADDR=0.0.0.0:5002 \
STATE_FILE=./motor_state.json \
  ./target/release/ipc009-motor
curl -X POST http://localhost:5002/move/left
```

Does a fresh discovery handshake on every single `set_motor` call rather
than caching a session — this is deliberate: it's what we found,
empirically, to be the *reliable* approach for this particular device (see
[Motor control](#motor-control)'s wedging notes); a cached/reused session
was part of what made the original Python webapp's motor endpoint flaky.
Round-trip per call in testing: consistently ~30-40ms, including the
handshake, even with the video stream actively running.

Endpoints:

| Route | Effect |
|---|---|
| `POST /move/<dir>` | one physical step, `dir` = `left`/`right`/`up`/`down` |
| `POST /move/<dir>/<n>` | burst of `n` steps (max 30), spaced 250ms apart to match the motor's real cadence — this is how a single button press gets a *visibly bigger* movement, since each individual `set_motor` call always moves the same small fixed amount (see [Step size and centering](#step-size-and-centering)) |
| `POST /center` | fast: walks back to wherever home is currently set, tracked via a relative pan/tilt counter persisted to `STATE_FILE` |
| `POST /autohome` | slow (30-60s): self-calibrating homing — drives both axes to their hardware hard stops, measures the real range, walks to the midpoint, and sets *that* as the new home. No manual positioning needed; see [Step size and centering](#step-size-and-centering) |
| `POST /sethome` | captures the current tracked position as the new center target, for fine-tuning the default framing on top of an autohomed anchor |
| `GET /position` | current `{pan, tilt, home_pan, home_tilt}`, for debugging |
| `GET /health` | liveness check |

A burst, `/center`, or `/autohome` walk all stop early (and report
accurately) if they hit a real `*** overflow` error partway through — the
position tracker only ever counts moves the device actually acknowledged
as `"OK"`, so it can't drift out of sync with reality from a failed step.

Responses carry `Access-Control-Allow-Origin: *`, so a browser page served
from a different port (like `webapp/app.py`'s) can call this API directly
with `fetch()` — no server-side proxying hop needed.

`mi-camera-motor.service` is a systemd unit (edit `CAMERA_TOKEN` in it
first; `STATE_FILE` defaults to a file next to the binary, so the "home"
position survives service restarts but not moving to a different host).

## The original firmware's toolchain, and building your own native binaries

Pulled straight from the device itself, no guessing:

- Root filesystem: **Buildroot**, glibc **2.25**, kernel **3.18.30**,
  busybox **1.28.1**, armv7l **hard-float** ABI (`ld-linux-armhf.so.3`) —
  all dated 2018-11-28 (`/lib/libc-2.25.so`'s own version banner says
  "GNU C Library (Buildroot) stable release version 2.25"; `uname -a` and
  the busybox banner match the same build date).
- App-level vendor code (`fetch_av` etc.) was compiled with
  `GCC (Buildroot 2017.08-gf8e1e38) 4.9.4` (found in the binary's embedded
  version strings — `strings fetch_av | grep -i gcc`).
- A *separate*, much older toolchain is also baked into the same binaries:
  `crosstool-NG, Linaro GCC 4.8-2014.04` — almost certainly Sigmastar/MStar's
  own proprietary ISP/OMX SDK, shipped to the OEM as a prebuilt static lib
  years before this unit's firmware was finalized. That part is closed
  vendor code regardless of toolchain knowledge — this just explains why
  `fetch_av` itself could never be rebuilt from scratch even in principle.

**What this unlocks**: rather than bridging Entware's prebuilt binaries
(mismatched glibc version, needing the whole explicit-interpreter dance —
see the dropbear/ALSA bundles above), you can cross-compile your **own**
binaries and run them natively with zero bridging at all, by sidestepping
glibc-version-matching entirely: target `armv7-unknown-linux-musleabihf`
(Rust, musl = fully static, no runtime libc dependency on the device
whatsoever) instead of a glibc target. Confirmed working, this session:

```sh
rustup target add armv7-unknown-linux-musleabihf
# .cargo/config.toml in your project:
#   [target.armv7-unknown-linux-musleabihf]
#   linker = "rust-lld"
cargo build --release --target armv7-unknown-linux-musleabihf
file target/armv7-unknown-linux-musleabihf/release/<bin>
# -> ELF 32-bit LSB executable, ARM, EABI5 version 1 (SYSV), statically linked
```

That binary then runs on the camera with no `LD_LIBRARY_PATH` dance, no
bundled `ld.so`, nothing — it's genuinely native. One wrinkle: dropbear on
this firmware has **no `scp` binary** on the remote side at all, and resets
the connection on any single SSH command string somewhere between 5-10KB
(confirmed empirically) — so there's no simple `scp`/one-shot-cat way to
get a binary over. `tools/push_to_camera.py` works around both: uuencodes
the file (busybox has a `uudecode` applet but no `base64` one, hence
uuencode, not base64), splits it into small chunks, and appends each chunk
over its own SSH call via `sshcam.py`'s existing password-auth plumbing.

This doesn't help with anything that must link against the vendor's own
shared libraries (`libshbf.so`, `libcamera.so`, etc. — those are glibc-ABI,
not musl-compatible, so a musl build can't use them), but it's exactly
what you want for any **new, standalone** tool you'd want running directly
on the camera itself, with no cross-version libc fragility at all.

## The motor's real protocol: SPI, not the vendor daemon

Reverse-engineered from a static disassembly of `libdevice_kit.so` (the
library `miio_devicekit` itself links against for all actual hardware
access — `miio_devicekit` is just the RPC dispatcher). No guessing: every
register/bit below was read directly out of the compiled code.

- The pan/tilt driver chip is an **MS41909**, on a completely standard
  Linux **`/dev/spidev0.0`**, mode 3, 8 bits/word, 2,000,000 Hz. No
  proprietary kernel driver involved at all on the SPI side.
- Each byte on the wire is **bit-reversed** in software (the chip shifts
  LSB-first; the controller can only do MSB-first, so the vendor code
  flips every byte before sending and after receiving).
- 16-bit registers, addressed by a 7-bit address byte; OR the address with
  `0x40` to read, leave it clear to write.
  - **Pan = register `0x29`, tilt = register `0x24`.**
  - **Direction** = bit 8 (read-modify-write: clear bit 8, OR in new value).
  - **Start/run** = clear the register's low byte + bit 10, then OR in
    `0x4FF` — the chip then free-runs **on its own**; there is no
    hardware step-count register at all.
  - **Stop** = clear those same bits (`& 0xFB00`), which incidentally also
    clears the direction bit, so a fully-stopped register reads `0x0000`.
- `motor_h_position_get`/`_v_` just return a **software counter** — never
  read from hardware. Confirms, independently, what `/autohome` already
  established: there is no real position feedback at all, only a tracked
  odometer and the two physical hard stops.

**This was built and tested live**, not just decoded on paper: a small
static-musl Rust tool (`tools/spi-motor` source) implements the exact
protocol above and talks to `/dev/spidev0.0` directly — no
`miio_devicekit`, no vendor library, no LAN protocol at all. A read-only
register dump worked cleanly with zero risk. A guarded write test (direct
SPI, `miio_devicekit` briefly stopped to avoid bus contention, an 80ms run
with a hard 500ms safety cap) **did physically move the camera** — further
than one 80ms pulse was expected to, which is a good caution: the real
per-step angular rate is faster than the vendor's own conservative 60ms/step
software timing assumes, so a naive "run for N milliseconds" approach
needs a much smaller calibrated time-per-degree constant (or a closed
feedback loop) before it's usable for controlled small moves. The camera
recovered cleanly — `miio_devicekit` was restarted (no reboot needed this
time), `/autohome` re-measured the exact same hardware ranges as every
prior run (pan 48, tilt ~18-23), confirming nothing was damaged.

**Conclusion**: direct SPI motor control bypassing the vendor stack is
real and working, but isn't yet a safe drop-in replacement for the
existing Rust API — it needs careful speed calibration (ideally by timing
many short pulses against the known 48-step/22-step hard-stop-to-hard-stop
range) before being trusted for fine movements. The existing LAN-protocol
Rust API remains the daily driver; this is a proven, documented capability
to pick up later, not something wired into the app tonight.

**Follow-up calibration attempt initially failed to reproduce the above,
then was fully solved with radare2.** On a later session, after a full
reboot, the same test procedure (stop `miio_devicekit`, send a short
direct-SPI pulse, check for movement via an RTSP frame grab before/after)
produced **zero visible movement at any pulse length tried**, up to and
including the full 500ms safety cap, in both directions. A guess that the
exported `VDFZ` helper (GPIO18 pulse 0→1→0) was a one-time chip-reset
step called from `motor_init` turned out to be **wrong** — and adding it
as a one-shot "init" didn't help either, since the regression predated
that change.

Installing `radare2` (see below) resolved it properly: disassembling the
**real** vendor functions `motor_h_start`/`motor_h_stop` (which is what
`mijia_motor_control` — and so `set_motor` — actually calls; `spi-motor`
had been built against the lower-level `motor_h_dir_set` instead) showed
that `VDFZ` is called **every time**, immediately after *each* register
write (direction set, start, and stop alike), as a **hardware latch/strobe
pulse** — the MS41909 doesn't act on a register write at all until this
GPIO18 pulse arrives. That's the actual missing piece: our SPI writes were
reaching the bus correctly the whole time, they just never got latched in,
so nothing physically moved regardless of pulse duration.

Fixed `spi-motor` to call this pulse after every `start_run`/`stop_run`
register write (not just once at startup), rebuilt, and retested: **a
30ms pulse now produces clear, visible pan movement**, confirmed via
RTSP frame grabs before/after. A follow-up calibration sweep — starting
from the known left hard stop (`pan=0` via the vendor API), then firing
twenty 25ms pulses to the right while diffing consecutive frames — showed
consistent movement the whole way with no plateau, and by the 500ms mark
(20 × 25ms) the frame closely matched the independently-known right
hard-stop composition (confirmed by eye, not just by diff, since ambient
daylight had shifted enough over the session to make raw pixel-diff
comparisons against older reference frames unreliable on their own).
That puts the full 48-step range at roughly **500ms total, ≈10ms/step** —
consistent with the original note that the real per-step rate is faster
than the vendor's conservative 60ms/step software assumption.
`miio_devicekit` was restored afterward and `/autohome` re-confirmed the
same ranges (pan 47, tilt 19 — within the ±1 noise band already seen
across multiple runs this session): **no hardware damage**. The
vendor-protocol `rust-camera-service` remains the daily driver; direct-SPI
control is now a genuinely proven, calibrated (if coarse) capability
rather than an open question, should it ever be worth wiring in.

**Important caution this calibration does *not* license**: don't use the
~10ms/step continuous-run number to retune `rust-camera-service`'s own
`STEP_GAP` (the pacing delay between its discrete, vendor-protocol steps).
Tried exactly that once (250ms → 30ms) and it caused real odometer drift —
confirmed via `/autohome`, pan_range jumped 47→80 and tilt_range 19→28,
meaning steps were being commanded faster than the vendor's discrete
`mijia_motor_control`/`motor_h_step` mechanism could physically settle
between them, so some were missed or partial. That's a *different*
mechanism from the continuous "hold start for N ms" mode the SPI
calibration above measured, and the two timings don't transfer. Reverted
`STEP_GAP` back to 250ms and `/autohome` confirmed the range returned to
normal (pan 48, tilt 18) — no lasting damage, just a software-side
odometer desync that self-corrected on the next `/autohome`. If
`STEP_GAP` is ever retuned, re-validate with a fresh `/autohome` range
check afterward before trusting it.

## Night mode's real hardware path: solved, with radare2

Unlike the motor, this was pinned down cleanly once `radare2` was installed
(manual `objdump` kept getting confused by an interleaved literal pool —
see the dead-end attempts below this section). The clean disassembly tells
a complete, unambiguous story:

- `miio_devicekit`'s `set_night_mode` RPC handler (inside `device_process`)
  does **not** touch any hardware at all. It just validates the mode value
  (0/1/2 — auto/off/on, rejects anything else), stamps the current time via
  `mortox_mem_set_uint64("time_night", now_ms)`, and persists the mode as a
  decimal string via `mortox_nvram_set_string("night_mode", "<0|1|2>")` —
  then immediately returns `{"result":["OK"]}`. `mortoxd` itself (its
  config at `/etc/mortoxd.conf` was checked) is a dumb key/value store with
  `mem`/`nvram` backends over a Unix socket — no rules or watchers of its
  own.
- The real actor is a **separate running process, `miio_algo`**
  (`/mnt/data/bin/miio_algo`, pid visible in `ps w`), which registers
  `notify_cb_night_mode`/`config_cb_night_mode`/`sync_cb_night_mode`
  callbacks — i.e. it watches the `night_mode` key `miio_devicekit` just
  wrote and reacts to changes.
- Its actual hardware driver, `_mstar_ircut_drv_sw(mode)`, is a classic
  **two-pin pulsed latching-solenoid IR-cut actuator** driver:
  `ircut_config_init` hardcodes the two GPIO numbers as literal strings
  `"98"` and `"99"` (`/sys/class/gpio/gpio98/value`,
  `/sys/class/gpio/gpio99/value` — plain sysfs, no custom chip protocol
  unlike the motor). To switch:
  - mode 0 (day): gpio98=1, gpio99=0, hold 500ms (`usleep(500000)`), then
    release both to 0.
  - mode 1 (night): gpio98=0, gpio99=1, hold 500ms, then release both to 0.
  - Both pins idle at 0 the rest of the time — it's a pulse, not a held
    state, consistent with a latching (bistable) actuator that only needs
    a brief current pulse to flip and then holds its position mechanically.
  - This instantly explains why the earlier GPIO-diffing session (see
    below) never caught it on gpio98/gpio99 even though both pins were
    already in its own snapshot list: a plain SSH round-trip easily takes
    longer than the 500ms pulse, so by the time any "after" snapshot was
    taken the pulse had already finished and both pins were back at idle
    `0`. The gpio78 "correlation" that session found was a real,
    independently-confirmed coincidence (see below), unrelated to this.

**Live-tested**: read gpio98/gpio99 (idle at `0`, both already configured
as outputs — `miio_algo`'s own init had already requested/configured them
this boot). Captured an RTSP frame, then drove the exact mode-1 pulse
pattern directly via raw sysfs writes (bypassing `miio_algo` and
`miio_devicekit` entirely), captured again — no visible change. As a
control, triggered the **vendor's own** `/night_mode/on` through the
already-working `rust-camera-service` under the same bright-daylight
conditions — also no visible change. Since the vendor's own officially
correct path produces the identical (non-)result, this isn't evidence our
pulse was wrong; it just means a visible day/night transition isn't
obtainable to check in bright daylight (the IR-cut decision is presumably
light-level-gated, or the visible effect is otherwise too subtle against
a bright scene). The static decode itself is unambiguous and not
speculative — exact GPIO numbers and exact pulse timing, both read
directly out of the compiled code, not guessed. A proper visual
confirmation (hearing the physical click, or testing in low light where
IR-cut engagement is dramatic and obvious) is the natural next step,
whenever it's dark enough to try.

### Earlier dead-end attempts (kept for the record)

Before `radare2` was available, three lower-tech approaches were tried and
explicitly ruled things out without finding the real path:

1. **Manual `objdump` disassembly** of `device_process` got confused by an
   interleaved string-pointer literal pool (same "`andeq r9, ...`"
   mis-disassembly problem seen before with PLT stubs) — found the
   dispatch region but couldn't reliably trace the exact branch by hand.
2. **LD_PRELOAD interposer** on `mijia_led_control`/`mijia_motor_control`
   confirmed `set_night_mode` calls **neither** of those (consistent with
   the radare2 finding that it only touches `mortox_nvram`). A follow-up
   interposer on `libmortox_set_value`/`GPIO_set_value`/`led_set_value`
   crashed the live `miio_devicekit` daemon (SIGSEGV) due to the
   interposer's own unsafe raw string-dereference of a non-string
   argument — fixed in the interposer but never retested, since the
   live-process-crash risk was judged too high to keep iterating that way.
   `miio_devicekit` was cleanly restored afterward.
3. **GPIO sysfs diffing** (snapshotting all 8 exported pins before/after a
   `night_mode` call) initially looked promising (`gpio78` flipped on one
   test), but a high-frequency polling test with *no* commands sent at all
   showed `gpio78` flickering entirely on its own (likely an unrelated
   watchdog/heartbeat signal) — the earlier "correlation" was pure
   sampling-phase coincidence, not causation. This is now understood: the
   real pins (98/99) pulse for only 500ms, far faster than this diffing
   method's sampling interval, which is why it never caught them.

## The sensor's identity and register map (reverse-engineered, not yet live-tested)

Where the motor turned out to be one small, self-contained library, the
camera sensor sits underneath a much bigger stack: `fetch_av` links
against Sigmastar's own closed `libmi.so`/`libmi_isp.so` (the real ISP
pipeline — AE/AWB algorithms, debayering, encoding — all proprietary,
all built with that ancient 2014 Linaro toolchain flagged earlier). That
part is not practically reverse-engineerable in any reasonable time frame.

But identifying the sensor itself, and its raw register protocol, turned
out to be very tractable, because the vendor's own per-sensor "plugin"
library is tiny and wasn't even stripped:

- **Sensor = SmartSens SC2235** (1080p CMOS), on I2C bus
  `ISP_I2C_EXTERNAL_1` (found directly: `/mnt/data/data/cfg/sensor_db.cfg`
  names the sensor, bus and IQ-tuning-data file by name — no disassembly
  needed for this part).
- The actual per-sensor code is `/lib/libdrv_ms_cus_sc2235.so` — only
  16KB, and shipped **unstripped**, so every function and data table has
  its real name: `pCus_init`, `pCus_poweron`/`poweroff`, `pCus_SetAEGain`/
  `GetAEGain`, `pCus_SetAEUSecs` (exposure time), `pCus_SetOrien` (mirror/
  flip), `pCus_GetSensorID`, and named register tables: `Sensor_init_table`,
  `expo_reg`, `gain_reg`, `vts_reg`, `mirror_reg`, `nr_reg`/`nr2_reg`/
  `nr3_reg`, `DPC_reg`.
- **Fully decoded the entire 488-byte `Sensor_init_table`** — 119
  register writes plus delay markers (format: 4-byte entries, `{u16 reg,
  s16 value}`, with `reg == 0xFFFF` meaning "this is a delay in ms, not a
  write"). The sequence is a textbook sensor bring-up: software reset
  (`0x0103=0x01`) → 5ms delay → stream-disable (`0x0100=0x00`) → 119
  analog/timing/noise-reduction config writes → stream-enable
  (`0x0100=0x01`) at the very end.
- **Cross-validated, not just guessed**: `Sensor_id_table` stores the
  *expected* chip-ID readback at registers `0x3107`/`0x3108` — `0x22` and
  `0x35`. Put together, that's "2235" — the sensor's own model number.
  That the decode spells out the sensor's name by itself is about as
  strong a confirmation of the byte order and field layout as you can get
  without a logic analyzer.
- Also decoded: **exposure** = registers `0x3e00`/`0x3e01`/`0x3e02` (a
  3-register, 20-bit exposure value — standard for this sensor family),
  **gain** = `0x3e07`/`0x3e08`/`0x3e09`, **VTS** (frame length) =
  `0x320e`/`0x320f`, **mirror/flip** = `0x3221`/`0x3213`.
- Decoder script and the pulled library itself are saved in
  `sensor-reverse-engineering/` for reproducibility.

**What's *not* yet established**: disassembling `pCus_init` showed that
this plugin library never touches I2C itself — every register write goes
through a function-pointer callback supplied by the caller (`libmi_isp.so`),
not something this file does on its own. That's a real difference from
the motor case, where `libdevice_kit.so` opened `/dev/spidev0.0` directly
and we could just copy its exact ioctl sequence. For the sensor, the I2C
slave address and exact wire framing (how the 16-bit register address and
8-bit value are packed into the I2C transaction) aren't in this file —
they live inside the much bigger `libmi_isp.so`/`libmi.so` blobs, or would
need to be determined empirically (SC-series sensors conventionally use
slave address `0x30`, per several other open-source camera projects using
the same sensor family, but that's an external convention, not something
pulled out of this binary). **No live I2C write test was attempted** —
unlike the motor's SPI bus, the sensor's I2C bus is also almost certainly
the one that looked "busy/noisy" when scanned with `i2cdetect` last
session, meaning it's actively in use by the running ISP pipeline, and a
wrong write here risks glitching a stream that depends on a lot of tuning
data we don't have (the IQ file), not just a register sequence — a
genuinely different, larger risk than the motor's isolated SPI bus.

## Calling Sigmastar's ISP SDK directly (bypassing fetch_av/miio_devicekit)

`fetch_av` itself is just a thin driver of Sigmastar's own closed SDK
(`libmi.so` + `libmi_isp.so`, the "MI" API — `MI_SYS_*`, `MI_VI_*`,
`MI_ISP_*`, `MI_VENC_*`). Rather than reverse-engineer the sensor/ISP
pipeline from scratch (not realistic — see above), the real opportunity is
to call that **same vendor SDK directly**, skipping `fetch_av`'s process
and `miio_devicekit`'s RPC layer entirely. This turned out to work, with
one real toolchain problem to solve along the way.

**The toolchain problem**: our musl-static trick (see below) can't be used
here, because these are real glibc shared libraries — musl and glibc
shared objects can't coexist in one process. A normal
`arm-linux-gnueabihf-gcc` (any current distro package) targets a *much*
newer glibc (2.43 here) than the camera's 2.25, and a normally-built
binary refuses to even start on-device:
`version GLIBC_2.34 not found (required by ./a.out)` — because
`__libc_start_main`'s own ABI changed at 2.34 (when libpthread merged into
libc). **Fix**: skip glibc's C runtime startup entirely. Build with
`-nostdlib -nostartfiles -Wl,-e,_start` and write your own trivial
`_start` (raw `svc 0` syscalls for exit, no `printf`/`malloc` needed for a
test program). That removes the only symbol-versioned dependency our own
code has — the actual vendor libraries (`libmi.so`/`libmi_isp.so`) get
loaded by the device's own real ld.so/libc at runtime regardless of what
glibc version built our stub, so there's no version mismatch left to hit.
`-marm` is also needed (Thumb reserves r7 for the frame pointer, which
conflicts with using r7 for the raw syscall number).

**Proven working, live, on hardware**: `mi-sdk-bypass/mi_sys_init_test.c`
links directly against the pulled `libmi.so`/`libmi_isp.so` and calls
`MI_SYS_Init()` — no `fetch_av`, no `miio_devicekit`, no RPC. Built and
ran cleanly (`fetch_av` stopped first, to avoid two processes fighting
over the same singleton-style ISP resource manager): real vendor code
executed (`ISP_Wraper_init`, OSD init, OMX component creation attempts),
proving the whole chain — cross-compile, direct linking against the real
`.so` files, loading on-device — genuinely works.

**Root cause, found and fixed**: `MI_SYS_Init()` internally tries to
`dlopen("libOMX_BELA.so", ...)` (to set up an OpenMAX JPEG/snapshot
component, `OMX.mstar.video_src.camera.vjpg`) and that dlopen was
genuinely failing — but not for a missing-library or bad-symbol reason.
Built an `LD_PRELOAD` shim that interposes `dlopen()` process-wide (a
much more reliable diagnostic than guessing from static disassembly —
logs every real `dlopen()` call, including the ones vendor code makes
internally, with the real `dlerror()` string) and got the actual answer
immediately: `libOMX_BELA.so: undefined symbol: sqrt`. `libOMX_BELA.so`
uses libm but doesn't declare it as a `NEEDED` dependency — it was built
assuming `libm.so.6` is *already* loaded in the process by the time
anything dlopens it, true for `fetch_av` (which links libm itself) but
not for our minimal test binary. Fix: add `/lib/libm.so.6` to
`LD_PRELOAD` alongside the real executable. With that, `MI_SYS_Init()`
visibly progressed much further — past the JPEG/OMX component entirely,
into real channel/OSD setup (`chnNum:7`, `_MI_OSD_Init`) — with no error
output at all, strongly suggesting it actually succeeded this time.

**A real cost of pushing further**: that run then hung — our process
never exited, and shortly after, SSH on the camera stopped completing
its handshake entirely (TCP connects, ping works, but the crypto
handshake never finishes). Almost certainly the vendor SDK spawns
background worker threads as part of a successful `MI_SYS_Init()`, and
our raw-syscall `_start` used `exit` (kills only the calling thread, not
`exit_group`), leaving those threads running; one of them likely runs at
an elevated/real-time scheduling priority (common for camera ISP pipelines)
and starved the whole system, including dropbear's handshake. No remote
recovery path existed (SSH was the only way in) — needed a physical power
cycle. After that, two things needed manual restarting, both already
documented above as "not yet persisted across reboots": `fetch_av` itself
(perp-supervised, came back on its own) and `framegrabber`/`rtspserver`
(SD-card binaries, **not** perp-supervised — these never survive any
reboot, ours or a real power outage, not just ones we cause). Confirmed
restored: RTSP stream live (`ffprobe` → real HEVC, 640x360), the app's
MJPEG relay serving real frames again, motor API and position both fine.

**Retested with both fixes in place** (`exit_group` instead of `exit` in
`_start`, plus a shell-side background+watchdog-kill wrapper since this
busybox has no `timeout` applet) — **clean success**:
`MI_SYS_Init()` returned `0`. The log shows both OMX components coming up
without error this time — `OMX.mstar.video_src.camera.vjpg` (snapshot) and
`OMX.mstar.video.splitter.video` (the actual video path) — followed by
channel/OSD setup (`chnNum:7`, `_MI_OSD_Init`). The process exited cleanly
on its own, well inside the watchdog window; no hang, no stuck SSH, no
power cycle needed. `fetch_av` restarted and video/motor API confirmed
fully healthy afterward.

**Where this actually stands**: `MI_SYS_Init()` — the first and most
foundational call in the whole pipeline — now reliably succeeds when
called directly, with zero `fetch_av`/`miio_devicekit` involvement. That
was the real blocker. Getting an actual frame out from here means
replicating the rest of `Mstar_stream_init`'s sequence (see the call list
above: `MI_VI_SetDevAttr`, per-channel `MI_VI_SetChnAttr` /
`MI_VI_EnableChn` / `MI_VENC_SetChnAttr` / `MI_VI_BindVenc` /
`MI_VENC_StartRecvPic`, then a `MI_SYS_GetData`-style read) — each of
those takes a nontrivial struct argument (`MI_VI_DEV_ATTR_S`,
`MI_VI_CHN_ATTR_S`, `MI_VENC_CHN_ATTR_S`, ...) whose exact field layout
isn't in anything we have; getting one wrong risks a crash or a bad
DMA/hardware config, a meaningfully bigger risk than anything attempted so
far. Deliberately stopped here rather than guessing at those layouts.

**Bottom line**: this is real, working, novel infrastructure — compiling
code against Sigmastar's actual ISP SDK and running it directly on the
camera, zero vendor daemons involved, and it now gets all the way through
a clean `MI_SYS_Init()` with no errors. The two blockers hit along the way
(`libOMX_BELA.so` missing `libm`, and `exit` vs `exit_group` leaving
background threads alive) are both understood, fixed, and reflected in
`mi-sdk-bypass/build.sh`. Actually capturing a frame is the next step, and
needs real struct layouts for the VI/VENC config calls that aren't
available from static analysis alone.

## Rust video capture — working, no vendor binaries at all

`rust-framegrabber/` is a working Rust reimplementation of the vendor's
own `framegrabber` tool: a `#![no_std]` binary, cross-compiled for the
camera, that pulls real 1920x1088 HEVC video straight out of `fetch_av`'s
shared-buffer broadcast (`libshbf.so`/`libshbfev.so`) — with zero use of
`framegrabber`, `rtspserver`, or ffmpeg. Verified end-to-end: ran it
on-device, captured ~200 real frames, pulled the raw `.hevc` file back,
and confirmed with `ffprobe`/`ffmpeg` that it's genuinely valid 1920x1088
HEVC — a decoded frame is saved as `rust-framegrabber/sample_captured_frame.jpg`.

This is a pure *consumer* of the broadcast fetch_av already produces —
it does not touch `MI_SYS_Init`/the ISP pipeline (that's the separate,
much riskier `mi-sdk-bypass/` work above), so it's safe to run alongside
the real `framegrabber`/`rtspserver` processes with no disruption.

The API usage (which event type means "frame ready", what the create
call's arguments really are) was figured out empirically, not by fully
reverse-engineering `libshbf.so`'s wire protocol: `LD_PRELOAD` interposer
shims (same no-CRT trick as `mi-sdk-bypass/`'s dlopen interposer) were run
against the *real* `framegrabber` binary to log its actual FFI call
arguments byte-for-byte, which is what revealed the create call's second
argument is literally the path string `"/run/video_mainstream"`, and that
registering a callback for event type `2` is what gets you frames (type 0
= stream start, type 1 = connection closed). Manual disassembly alone had
gotten this subtly wrong twice before switching to this approach — see
`rust-framegrabber/README.md` for the full story.

What's still unexplored: audio capture (the same mechanism, just the
`/run/audio_in` path and a different payload format), and the low-level
`libshbf.so` socket/shared-memory wire protocol itself (deliberately not
reverse-engineered — the high-level `shbfev_rcv_*` API covers everything
needed here).

**Follow-up: this now runs as a real, persistent RTSP service.** The tool
was pointed at `rtspserver`'s own named pipe instead of a file — replacing
the vendor `framegrabber` as that pipe's writer, while the real, unmodified
`rtspserver` keeps serving actual RTSP on port 8554. A second empirically-found
gotcha (writing with no RTSP client connected killed the process via the
default `SIGPIPE` action — fixed by ignoring it, same fix pattern vendor
`framegrabber` itself uses) is documented in `rust-framegrabber/README.md`.
Wired into the existing `/mnt/data/hack/camera_hack_setup.sh` boot hook
(`start_video_service.sh`, with its own watchdog loop) so it survives
reboots without perp supervision. **Confirmed with a real reboot** (not
just reasoned about): SSH, `fetch_av`, `rtspserver` and `rust-fg-rtsp` all
came back on their own, RTSP verified working again right after boot, with
no manual steps. **Home Assistant** just needs a generic RTSP camera
pointed at `rtsp://<camera-ip>:8554/mainstream` — no custom integration
required.

## Pan/tilt + night mode, also served from the camera itself

`rust-camera-service/` moves `rust-motor-api` (previously running on a
*separate* machine on the LAN) onto the camera too. The key realization:
`rust-motor-api` was never driving motor hardware directly — it's a pure
network client speaking the camera's own miIO LAN protocol (UDP 54321,
AES-128-CBC) to request `set_motor`; the camera's own vendor firmware
does the actual driving. So the exact same protocol code, pointed at
`127.0.0.1:54321` instead of over LAN, works identically from on the
camera — no separate machine needed. Also added `set_night_mode` (found
in `miio_devicekit`'s strings, params confirmed against `python-miio`'s
`chuangmi_camera.py`: `[0]`=auto, `[1]`=off, `[2]`=on — verified live).

No vendor `.so` FFI needed (pure Rust networking/crypto), so this one is
built as a fully static **musl** binary instead of the no-CRT/raw-syscall
trick `rust-framegrabber`/`mi-sdk-bypass` use — a different, simpler way
to sidestep the glibc-version mismatch (no dynamic libc linking at all).
Also wired into `camera_hack_setup.sh` with its own watchdog, same pattern
as the video service. **Home Assistant**: point whatever previously called
the old `rust-motor-api` host's port 5002 at `http://<camera-ip>:8081/...`
instead — same endpoints (`/move/<dir>`, `/center`, `/autohome`,
`/position`), plus the new `/night_mode/<auto|off|on>`.

- `mi-sdk-bypass/` — the pulled `libmi.so`, `libmi_isp.so`, `libboardav.so`,
  the working `mi_sys_init_test.c`, and `build.sh` with the exact compile
  line and the safety note about stopping `fetch_av` first.

- `rust-framegrabber/` — the working Rust capture tool: `src/main.rs`,
  `.cargo/config.toml`, the pulled `libshbf.so`/`libshbfev.so`/`libev.so`
  needed to link it, a prebuilt binary, and `sample_captured_frame.jpg`
  proving it really works.

- `rust-camera-service/` — the on-camera pan/tilt + night-mode HTTP
  service: `src/main.rs`, `.cargo/config.toml`, a prebuilt static musl
  binary, and `start_camera_service.sh`. Supersedes `rust-motor-api/`
  for day-to-day use (that project's writeup is kept for the protocol
  reverse-engineering story, which this one builds directly on).

## Tools reference

- `tools/takeover2.py`, `shcmd.py`, `uart_log.py`, `rootshell.py` — serial
  console automation: race U-Boot, send shell commands, passively log boot
  output. Use these for the very first access to a fresh unit, before SSH
  exists.
- `tools/sshcam.py` — password-auth SSH automation (`pexpect`) once dropbear
  is up. Reads `CAMERA_IP`/`CAMERA_SSH_PASSWORD` from `.env` (via
  `tools/camera_env.py`), nothing hardcoded.
- `spi-motor/` — standalone Rust crate, direct `/dev/spidev0.0` motor
  control bypassing `miio_devicekit` entirely — see
  [The motor's real protocol](#the-motors-real-protocol-spi-not-the-vendor-daemon).
  Experimental, not speed-calibrated; not used by the app.
- `sensor-reverse-engineering/` — the pulled `libdrv_ms_cus_sc2235.so` and
  `decode_init_table.py`, which decodes its register tables — see
  [The sensor's identity and register map](#the-sensors-identity-and-register-map-reverse-engineered-not-yet-live-tested).
  Reference/documentation only, no live I2C code.
- `mi-sdk-bypass/` — proven-working direct calls into Sigmastar's own ISP
  SDK, no `fetch_av`/`miio_devicekit`, plus `dlopen_interpose.c` (an
  `LD_PRELOAD` shim that logs every real `dlopen()` call process-wide,
  including ones vendor code makes internally — how the actual root cause
  below was found, much more reliably than guessing from disassembly) —
  see [Calling Sigmastar's ISP SDK directly](#calling-sigmastars-isp-sdk-directly-bypassing-fetch_avmiio_devicekit).
- `tools/push_to_camera.py` — pushes a local file to the camera without scp
  (not available on-device) or a single huge SSH command (dropbear resets
  the connection past ~5-10KB) — see
  [Building your own native binaries](#the-original-firmwares-toolchain-and-building-your-own-native-binaries).
  Same `.env`-backed credentials as `sshcam.py` above.
- `tools/mini_helper.sh` — see [Persistence](#persistence-wifi--ssh-across-reboots).
- `tools/camera_hack_setup.sh.template` — the full idempotent boot-time
  bring-up (WiFi, clock/timezone, dropbear, `mini_helper.sh`, nvram `power`
  fix). Installed via cron. WiFi SSID/password are
  `__WIFI_SSID__`/`__WIFI_PSK__` placeholders, timezone is `__TZ_NAME__` —
  render with `tools/render_camera_hack_setup.py` (reads `WIFI_SSID`,
  `WIFI_PSK`, `TZ_NAME` from `.env`) before pushing to the camera; the
  rendered output is gitignored, never commit it.
- **Clock has no battery**: this board has no RTC, so it boots at
  `1970-01-01` every single time and there's also **no WAN access** at all
  from the camera's network (confirmed: DNS resolves fine, but TCP/ICMP to
  any external IP times out — by design, this device should never need the
  internet), so public NTP servers are unreachable. The boot hook instead
  pulls the current time from **the LAN gateway's own web server**: a plain
  `curl -sI http://<gateway>/` works against virtually any router (ours is
  a UniFi gateway on `nginx`) and its `Date:` response header is accurate
  to the second — no auth, no WAN, no extra service needed. The hook then
  applies your chosen `TZ_NAME` (e.g. `Europe/Paris`) by repointing
  `/mnt/data/etc/TZ` (jffs2, writable) at the matching
  `/usr/share/zoneinfo/...` file already present in the squashfs. Runs on
  every boot/WiFi-reconnect, so the clock and timezone self-correct without
  manual intervention — just set `TZ_NAME` in `.env` once.
- `tools/camera_env.py` — tiny dependency-free `.env` loader shared by the
  Python tools above; see `.env.example` at the repo root for the full
  variable list.
- `tools/fetch_dropbear_bundle.sh` — downloads+assembles a self-contained
  dropbear SSH server (Entware prebuilt armv7 binaries, no cross-compiling)
  for jffs2.
- `tools/alsa-bundle/fetch_alsa_bundle.sh` — same idea for `aplay`/`amixer`/
  `arecord`, for the SD card (too big for jffs2). Needed a *different*,
  newer glibc (2.27) than the dropbear bundle (2.23) — both work fine
  side by side, each bundle carries its own.
- `webapp/app.py` — the local control app, see above.

## Replay checklist (for a new unit)

0. Copy `.env.example` to `.env` at the repo root and fill in this unit's
   real `CAMERA_IP`, `CAMERA_SSH_PASSWORD` (whatever you choose to set the
   root password hash to, see step 5), `CAMERA_TOKEN`, `WIFI_SSID`/`WIFI_PSK`,
   `TZ_NAME` (your zoneinfo name, see [Clock has no battery](#hardware)),
   `CAMERA_MAC`/`CAMERA_DID`. Every tool below reads from this file (via
   `tools/camera_env.py`) instead of anything being hardcoded, specifically
   so this repo can be shared without leaking your network's credentials.
1. Open the UART header (3.3V TTL, 115200 8N1), connect CP2102 adapter.
2. `tools/takeover2.py` to get an interactive root shell (races U-Boot).
3. Read this unit's token/did/mac: `factory get miio_token`, `factory get did`, `factory get mac`.
4. `tools/fetch_dropbear_bundle.sh` on your dev host, copy result + generate
   host keys on the camera under `/mnt/data/hack/dropbear_bin` /
   `dropbear_keys`.
5. Copy `tools/mini_helper.sh` to `/mnt/data/hack/`. For
   `camera_hack_setup.sh`, render it from the template first —
   `python3 tools/render_camera_hack_setup.py /tmp/camera_hack_setup.sh`
   (fills in `WIFI_SSID`/`WIFI_PSK` from `.env`) — then push that, adjusting
   paths/root password hash inside as needed. Never edit
   `camera_hack_setup.sh.template` with real credentials.
6. Disable `/mnt/data/bin/miio_client_helper_nomqtt.sh` and
   `/mnt/data/bin/wifi_start.sh` (rename to `.disabled`, never delete).
7. `mortoxc set nvram default power normal`.
8. Append the cron line from `camera_hack_setup.sh`'s header comment to
   `/mnt/data/etc/crontab`.
9. Reboot, confirm SSH comes up on its own, confirm `mini_helper.sh` and
   `mortoxc get nvram default did` resolve correctly (non-zero).
10. Copy `framegrabber`/`rtsp-server` binaries (not included here — vendor's
    own SD-card hack tool layout; check `/mnt/sdcard/hacks/` on a unit that
    already has it, or rebuild against `libshbf.so`) to the new unit's SD
    card, start them, confirm RTSP video.
11. `tools/alsa-bundle/fetch_alsa_bundle.sh` if you want to directly test
    speaker/mic hardware early (cheaper than discovering a dead connector
    after reassembly).
12. Rename `/etc/perp/{miio_stream,miio_cloud,miio_ota,miio_record,miio_nas}`
    to `.disabled` (leave `miio_sdcard` and `miio_algo` alone), then reboot
    once more so perpd's fresh boot-time scan actually drops them — see
    [Motor latency while video is streaming](#motor-latency-while-video-is-streaming).
13. `webapp/app.py` + `webapp/video_server.py` (run both — kept as **separate
    processes** on purpose, see `video_server.py`'s docstring) with the new
    token/IP, confirm motor + video through it.
14. Wire into Home Assistant per `homeassistant/` if desired.
