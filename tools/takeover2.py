#!/usr/bin/env python3
"""Boot straight to a live, interactive shell session and keep it open for a
sequence of commands, properly synchronized (wait for each real prompt before
sending the next). Watchdog is petted first, before anything slow.
Never saveenv, never sf write/erase/update."""
import datetime, glob, os, re, sys, time
import serial

port = next(iter(glob.glob("/dev/serial/by-id/*CP2102*")), "/dev/ttyUSB0")
here = os.path.dirname(os.path.abspath(__file__))
os.makedirs(os.path.join(here, "logs"), mode=0o700, exist_ok=True)
name = os.path.join(here, "logs", f"takeover2-{datetime.datetime.now():%Y%m%d-%H%M%S}.bin")
PROMPT = rb"/ # "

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
        return None
    def send(line, pattern, limit=15):
        print(">>", line, flush=True)
        s.write(line.encode() + b"\r")
        r = wait(pattern, limit)
        if r is None:
            sys.exit(f"Stopped: no match for {pattern!r} after {line!r}. Log: {name}")
        return r
    def shell(line, limit=20):
        """Run inside the live Linux shell; wait for the real prompt to come back."""
        return send(line, PROMPT, limit)

    print("Waiting for the camera to power on (120 s)...", flush=True)
    if wait(rb".", 120) is None:
        sys.exit(f"Stopped: no bytes seen at all in 120 s. Log: {name}")
    print("Saw first bytes, racing U-Boot with Enter...", flush=True)
    if wait(rb"MStar # ", 15, tick=b"\r") is None:
        sys.exit(f"Stopped: boot ran past U-Boot before Enter landed. Log: {name}")
    time.sleep(1); s.reset_input_buffer()
    s.write(b"\x03"); wait(rb"MStar # $", 5)

    env = send("printenv bootargs", rb"MStar # $").decode("utf-8", "replace")
    default_args = "console=ttyS0,115200n8r init=/linuxrc rootfstype=squashfs root=/dev/mtdblock2 rw isp_flag=0x0"
    m = re.search(r"^bootargs=(.*?)\r?$", env, re.M)
    args = m[1] if m else default_args
    if "init=/linuxrc" not in args or not re.fullmatch(r"[\w=,./ -]+", args):
        print(env); sys.exit("Stopped: bootargs not what was expected. Nothing changed.")
    args = args.replace("init=/linuxrc", "init=/sbin/getty") + " -- -L -n -l /bin/sh 115200 ttyS0"

    cmd = send("printenv bootcmd", rb"MStar # $").decode("utf-8", "replace")
    if "saveenv" in cmd or re.search(r"sf (write|erase|update)", cmd):
        print(cmd); sys.exit("Stopped: bootcmd contains a flash write. Nothing changed.")

    send(f"setenv bootargs {args}", rb"MStar # $")
    send("run bootcmd", PROMPT, 60)
    time.sleep(1); s.reset_input_buffer()

    # One big combined command: the hardware watchdog armed way back in U-Boot
    # may not actually be resettable by a plain userspace write on this chip
    # (observed: petting "succeeds" with no error, reset still happens on schedule),
    # so treat each boot as one race against a ~45-50s hard window instead of
    # relying on petting to buy more time.
    # Kick off a normal stock boot (mounts + every /etc/init.d/S* script, exactly
    # what the real init would have run) in the background so this call returns
    # fast; progress and logs are polled afterward with shcmd.py over a fresh
    # connection (safe: only GND/TX/RX are wired, no DTR/RTS, so reconnecting
    # cannot disturb anything already running on the camera).
    kickoff = (
        "echo w >/dev/watchdog 2>&1; "
        "mount -t proc proc /proc 2>&1; "
        "mount -t sysfs sysfs /sys 2>&1; "
        "mount -t tmpfs tmpfs /tmp 2>&1; "
        "mount -t devpts devpts /dev/pts 2>&1; "
        "mkdir -p /dev/shm /run 2>&1; "
        "mount -t tmpfs tmpfs /dev/shm 2>&1; "
        "mount -t tmpfs tmpfs /run 2>&1; "
        "( while true; do echo w >/dev/watchdog 2>/dev/null; sleep 5; done & ) 2>&1; "
        # Curated subset only: S10ko (modprobe), S00init (dmem/ISP setup),
        # S11GPIO (sensor/IR-cut power). Deliberately NOT S60service: that one
        # calls the vendor's own "runlevel" binary, which (we found the hard
        # way) permanently grabs the serial console for its own login prompt,
        # cutting off our own shell. fetch_av is started directly instead of
        # through the vendor's perp/runlevel service manager, so our console
        # access stays exclusively ours for the whole session.
        "( mount /dev/mtdblock3 /mnt/data -t jffs2 2>&1"
        "  && set -a && . /etc/environment.base && set +a"
        "  && /etc/init.d/S10ko start"
        "  && /etc/init.d/S00init start"
        "  && /etc/init.d/S11GPIO start"
        "  && ( cd /mnt/data/bin && ulimit -s 256"
        "       && ./fetch_av >/tmp/fetch_av.log 2>&1 & )"
        "  ; echo SETUP-DONE-$?"
        "  ; mkdir -p /mnt/sdcard"
        "  ; for d in /dev/mmcblk0p1 /dev/mmcblk0 /dev/mmcblk1p1; do"
        "      [ -b \"$d\" ] && mount -o umask=0000 \"$d\" /mnt/sdcard 2>&1 && echo SD-MOUNTED-\"$d\" && break;"
        "    done"
        "  ; ls -la /mnt/sdcard 2>&1"
        "  ; sh /mnt/sdcard/run_rtsp_test.sh"
        "  ) >/tmp/boot.log 2>&1 &"
    )
    shell(kickoff, 15)
    print(f"\nKicked off normal bring-up in the background. Log: {name}")
