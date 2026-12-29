# For deploying rust-motor-api as a TrueNAS SCALE "Custom App" (Docker),
# which is the supported way to run a persistent custom service on SCALE --
# TrueNAS's own host OS is an appliance too, same reasoning as Home
# Assistant OS: don't hand-install a systemd unit directly on it, anything
# outside the supported mechanisms (Apps) can be wiped or ignored by an
# update.
#
# Build (on the TrueNAS box itself, over SSH, so the image is available
# locally without needing a registry):
#   docker build -t rust-motor-api:latest .
#
# Then in the TrueNAS SCALE UI: Apps -> Discover Apps -> Custom App
# (sometimes called "Launch Docker Image"):
#   Image repository: rust-motor-api      Image tag: latest
#   Image pull policy: IfNotPresent (or "Never" if available) -- otherwise
#     it tries to pull "rust-motor-api" from Docker Hub instead of using
#     the one you just built locally, and fails.
#   Container port: 5002 -> Node port: 5002 (or your choice)
#   Environment: CAMERA_IP, CAMERA_TOKEN, BIND_ADDR=0.0.0.0:5002
#   Storage: mount a host path (an app dataset, e.g.
#     /mnt/<pool>/ix-apps/rust-motor-api) to /data, and set
#     STATE_FILE=/data/motor_state.json so the home position survives
#     container restarts/updates.
#
# Reachability: Home Assistant (in its HAOS VM) needs to reach this on the
# network -- confirm the VM's network is bridged onto the same LAN as
# TrueNAS's own management interface, not an isolated/NAT-only virtual
# switch, or this container's port won't be reachable from it.

FROM rust:1-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
COPY --from=builder /build/target/release/ipc009-motor /usr/local/bin/ipc009-motor
EXPOSE 5002
ENTRYPOINT ["/usr/local/bin/ipc009-motor"]
