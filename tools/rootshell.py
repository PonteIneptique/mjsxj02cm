#!/usr/bin/env python3
"""Boot the camera once with a root shell on the serial port. RAM only: no saveenv, no flash write."""
import datetime, glob, os, re, sys, time
import serial

port = sys.argv[1] if len(sys.argv) > 1 else next(iter(glob.glob("/dev/serial/by-id/*CP2102*")), "/dev/ttyUSB0")
here = os.path.dirname(os.path.abspath(__file__))
os.makedirs(os.path.join(here, "logs"), mode=0o700, exist_ok=True)
name = os.path.join(here, "logs", f"shell-{datetime.datetime.now():%Y%m%d-%H%M%S}.bin")

with serial.Serial(port, 115200, timeout=0.02, exclusive=True) as s, \
     open(os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as f:
    def wait(pattern, limit, tick=None):
        buf, end = b"", time.time() + limit
        while time.time() < end:
            if tick: s.write(tick)
            d = s.read(s.in_waiting or 1)
            f.write(d); f.flush()
            buf = (buf + d)[-65536:]
            if re.search(pattern, buf):
                return buf
        sys.exit(f"Stopped: did not see {pattern!r}. Log: {name}")
    def send(line, pattern, limit=15):
        print(">>", line, flush=True)
        s.write(line.encode() + b"\r")
        return wait(pattern, limit)

    print("Power the camera now (60 s limit).", flush=True)
    wait(rb"MStar # ", 60, tick=b"\r")
    time.sleep(1); s.reset_input_buffer()
    s.write(b"\x03"); wait(rb"MStar # $", 5)
    env = send("printenv bootargs bootcmd", rb"MStar # $").decode("utf-8", "replace")
    args = re.search(r"^bootargs=(.*?)\r?$", env, re.M)
    cmd = re.search(r"^bootcmd=(.*?)\r?$", env, re.M)
    # No bootargs in the U-Boot environment: use the command line seen in this camera's boot log.
    if not args and '"bootargs" not defined' in env:
        args = re.match(r"(.*)", "console=ttyS0,115200n8r init=/linuxrc rootfstype=squashfs root=/dev/mtdblock2 rw isp_flag=0x0")
    if not args or not cmd or "bootargs" in cmd[1] or "init=/linuxrc" not in args[1] \
       or not re.fullmatch(r"[\w=,./ -]+", args[1]) or re.search(r"saveenv|sf (write|erase|update)", cmd[1]):
        print(env)
        sys.exit("Stopped: boot settings are not what was expected. Nothing changed.")
    print("bootcmd is:", cmd[1])
    send(f"setenv bootargs {args[1].replace('init=/linuxrc', 'init=/bin/sh')}", rb"MStar # $")
    send("run bootcmd", rb"(/ # |# $)", 60)
    time.sleep(3); s.reset_input_buffer()
    send("cp /etc/inittab /dev/inittab.ram", rb"# ")
    send("sed -i 's#^ttyS0::respawn:.*#ttyS0::respawn:-/bin/sh#' /dev/inittab.ram", rb"# ")
    send("mount -o bind /dev/inittab.ram /etc/inittab", rb"# ")
    print(">> exec /linuxrc  (normal boot, about 60 s)", flush=True)
    s.write(b"exec /linuxrc\r")
    end = time.time() + 60
    while time.time() < end:
        d = s.read(s.in_waiting or 1); f.write(d); f.flush()
    s.write(b"\r"); time.sleep(1)
    send("echo READY-$(id -u)", rb"READY-0")
    print(f"Root shell is up on the serial port. Log: {name}")
