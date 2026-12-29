# rust-camera-service — pan/tilt + night mode, served from the camera itself

A small static (musl, `+crt-static`) Rust binary that runs directly on the
camera and exposes pan/tilt motor control and night-mode switching over
plain HTTP, for Home Assistant (or anything else on the LAN) to call.

This replaces `../rust-motor-api/`, which did the same thing but ran on a
*separate* machine, sending commands to the camera over the network. The
insight that made moving it onto the camera possible: `rust-motor-api`
was never talking to motor hardware directly — it's a pure network client
speaking the camera's own **miIO LAN protocol** (UDP 54321, AES-128-CBC)
to request `set_motor`. The camera's own vendor firmware (`miio_agent`/
`miio_devicekit`, already running, unmodified) is what actually drives the
motor. So this binary just sends the exact same protocol to
`127.0.0.1:54321` instead of over LAN from another host — no separate
machine needed at all.

No vendor `.so` FFI here (unlike `../rust-framegrabber/`) — pure Rust
(`tiny_http`, `aes`, `cbc`, `md-5`, all from crates.io), so instead of the
no-CRT/raw-syscall trick, this is built as a **fully static musl binary**
(`armv7-unknown-linux-musleabihf`, `-C target-feature=+crt-static`),
which sidesteps the glibc-version-mismatch problem a different way:
no dynamic linking against the device's libc at all.

## `set_night_mode` — found the same way `set_motor` was

Confirmed in `/mnt/data/bin/miio_devicekit`'s strings (`set_night_mode`,
`"Got miIO.night_mode..."`). Exact params confirmed against the
`python-miio` project's `chuangmi_camera.py` (same reference already
trusted for `set_motor`'s wire format): `set_night_mode` takes a
single-element array — `[0]` = auto, `[1]` = off, `[2]` = on. Verified
live: `POST /night_mode/on` and `/night_mode/auto` both returned a real
`{"result":["OK"]}` from the device.

## Build

```sh
rustup target add armv7-unknown-linux-musleabihf
cargo build --release --target armv7-unknown-linux-musleabihf
```

Needs a musl cross-gcc on `PATH`/in `.cargo/config.toml`'s `linker` —
this project used an existing one at
`~/wpa-build/toolchain/bin/armv7l-linux-musleabihf-gcc` (from an earlier,
unrelated project); any armv7 musl cross-gcc works.

## Deploy

```sh
python3 ../tools/push_to_camera.py \
  target/armv7-unknown-linux-musleabihf/release/ipc009-camera-service \
  /mnt/data/hack/camera-service/ipc009-camera-service 755

# the device's own miIO token (same one rust-motor-api's CAMERA_TOKEN used) —
# keep this file mode 600, it's a real device secret:
echo -n "<token hex>" > /tmp/camera_token
python3 ../tools/push_to_camera.py /tmp/camera_token /mnt/data/hack/camera-service/camera_token 600
rm /tmp/camera_token

python3 ../tools/push_to_camera.py start_camera_service.sh \
  /mnt/data/hack/camera-service/start_camera_service.sh 755
```

`start_camera_service.sh` is both the launcher and its own watchdog (not
perp-supervised, same as `rust-framegrabber`'s video service) — wired into
the existing `/mnt/data/hack/camera_hack_setup.sh` boot hook, so it comes
up automatically after every reboot (confirmed with a real reboot test).

## Endpoints

- `POST /move/<left|right|up|down>[/<count>]` — single step or burst
  (max 30), same as `rust-motor-api`
- `POST /center`, `POST /autohome`, `POST /sethome`, `GET /position` —
  unchanged from `rust-motor-api`
- `POST /night_mode/<auto|off|on>` — new
- `GET /health`

**Home Assistant**: point `rest_command`/`switch`/whatever previously
hit `http://<old-host>:5002/...` at `http://<camera-ip>:8081/...` instead.
