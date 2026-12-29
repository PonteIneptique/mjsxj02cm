# rust-framegrabber — real video capture from Rust, no vendor binaries

A `#![no_std]` Rust program that captures real HEVC video directly
from the camera's shared-buffer broadcast system (`libshbf.so`), completely
bypassing the vendor's own `framegrabber` binary (ffmpeg and `rtspserver`
are still used, see "RTSP service" below — reimplementing RTSP/RTP itself
was explicitly scoped out as a much bigger project). See
`sample_captured_frame.jpg` — a real frame decoded from a capture this
produced, and the main project README's "Rust video capture" section for
the full story of how this was reverse-engineered.

## RTSP service (for Home Assistant etc.)

`src/main.rs` currently builds the **service** variant: instead of writing
to a plain file, it opens the real `rtspserver`'s own named pipe
(`/mnt/data/etc/framegrabber/rtsp_mainstream`) and feeds it continuously,
replacing the vendor `framegrabber` process as that pipe's writer.
`rtspserver` itself (vendor binary, unmodified, already working) then
serves real RTSP on port 8554 exactly as before — just sourced entirely
from our own code now. Verified: pulling frames live over
`rtsp://<camera-ip>:8554/mainstream` with `ffmpeg`/`ffprobe` while this
runs produces real, correct video.

**Home Assistant**: add a generic RTSP camera pointed at
`rtsp://<camera-ip>:8554/mainstream` — no new integration code needed,
HA's stock `camera: - platform: generic` (or the "Generic Camera" config
flow) handles RTSP out of the box.

**Gotcha found empirically, the same way as the FFI signature above**: a
first version blocked forever (then got killed by the default `SIGPIPE`
action) on every `write()` to the pipe whenever no RTSP client was
connected — `rtspserver` only actively drains the pipe while a client is
attached. Fix: `rt_sigaction(SIGPIPE, SIG_IGN)` at startup, so a write with
nobody watching just fails fast with `EPIPE` and the frame is silently
dropped, instead of killing the process — matching how the vendor
`framegrabber` survives the same situation.

**Persistence across reboots**: `start_video_service.sh`, copied to
`/mnt/data/hack/rust-framegrabber/` on the camera and invoked from the
existing `/mnt/data/hack/camera_hack_setup.sh` boot hook (same mechanism
already relied on for WiFi/SSH coming up after every boot). It starts
`rtspserver` if not already running, kills any leftover vendor
`framegrabber` still writing to the pipe, and runs a simple watchdog loop
that restarts `rust-fg-rtsp` if it ever exits (e.g. if `fetch_av` wasn't
up yet at boot — it'll just retry every 10s until `shbfev_rcv_create`
succeeds).

## Build

```sh
rustup target add armv7-unknown-linux-gnueabihf
cargo build --release --target armv7-unknown-linux-gnueabihf
```

`.cargo/config.toml` does the real work: links against the vendor's own
pulled `.so` files (`libshbf.so`, `libshbfev.so`, `libev.so` — present in
this directory, unversioned-renamed so `-lshbf` etc. find them) and skips
glibc's CRT entirely (`-nostdlib -nostartfiles -Wl,-e,_start` + a custom
`_start` in `main.rs`), the same trick proven in `../mi-sdk-bypass/` — any
host's `arm-linux-gnueabihf-gcc`/Rust toolchain works regardless of its own
glibc version, because the resulting binary has zero compile-time GLIBC
version requirement; the vendor `.so` files get resolved against the
*device's* real glibc 2.25 at runtime.

## Run

```sh
python3 ../tools/push_to_camera.py \
  target/armv7-unknown-linux-gnueabihf/release/rust-framegrabber /tmp/rfg 755
```

Then on-device, **always with a watchdog** (this busybox has no `timeout`
applet, and a stuck capture here is not reversible remotely — see the
"careful" notes below):

```sh
export LD_LIBRARY_PATH=/mnt/data/lib:/lib:/usr/lib
/tmp/rfg &
PID=$!
( sleep 10; kill -9 $PID 2>/dev/null ) &
wait $PID
```

Safe to run **concurrently with `fetch_av` and the real `framegrabber`** —
this is a pure consumer of the shared-buffer broadcast, exactly like
`framegrabber` itself; it does not touch `MI_SYS_Init`/the ISP pipeline at
all (that's the much riskier, separate `mi-sdk-bypass/` experiment).

## What it actually does

1. `shbf_rcv_global_init()`
2. `ev_default_loop(0)` — a *real* `libev` event loop (the vendor's own
   `libev.so.4`, linked normally; libev's public ABI is well-documented
   upstream, so no guessing needed here)
3. `shbfev_rcv_create(loop, "/run/video_mainstream", 1, NULL)` — connects
   to the mainstream broadcast
4. `shbfev_rcv_event(handle, 2, our_callback, &channel_id)` — registers our
   own callback for event type 2, which is specifically the "frame ready"
   event (confirmed empirically: type 0 = `on_stream_start`, type 1 =
   `receiver_closed_callback`, type 2 = `on_recv_video_stream`, in the real
   `framegrabber` binary)
5. `shbfev_rcv_start(handle)`
6. `ev_run(loop, 0)` — blocks, invoking our callback for each frame

Our callback receives a raw buffer from `shbf_get_size()`/the buffer
pointer; bytes `[0x20..size)` are the real HEVC payload (the first 32
bytes are a header — frame sequence number at offset 4 — this exact
layout was confirmed by disassembling `framegrabber`'s own
`on_recv_video_stream`).

## How the exact API usage was actually figured out

Not by fully reverse-engineering `libshbf.so`'s wire protocol (that's a
real shared-memory + Unix-socket broadcast framework, with its own
fd-passing handshake — a project on the scale of the SPI motor work, not
finished here). Instead: built small `LD_PRELOAD` interposer shims
(`.so` files with no glibc dependency of their own, same no-CRT trick)
that logged the *real* arguments the vendor's own working `framegrabber`
binary passes to `shbfev_rcv_create`/`shbfev_rcv_event`/`shbfev_rcv_start`
— dumping raw bytes at every pointer-looking argument rather than trusting
guessed C types. This is what actually revealed: `shbfev_rcv_create`'s
second argument is literally the ASCII path string (`"/run/video_mainstream"`),
and that event type 2's registered callback address, when the interposer's
own base-relative offset was computed, matched `framegrabber`'s own
`on_recv_video_stream` symbol exactly. Manual disassembly had this
subtly wrong in a couple of places (argument *meaning*, not just values) —
the interposer is what actually nailed it. The same "empirical ground
truth beats hand-traced disassembly" lesson that cracked the `libm`/`sqrt`
issue in `mi-sdk-bypass/` earlier in this project.
