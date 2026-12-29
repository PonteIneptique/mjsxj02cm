#!/usr/bin/env python3
"""Listen-only UART logger: never writes to the port."""
import argparse, datetime, glob, os, sys
import serial

p = argparse.ArgumentParser()
p.add_argument("-b", "--baud", type=int, default=115200)
p.add_argument("-p", "--port")
a = p.parse_args()

port = a.port or next(iter(glob.glob("/dev/serial/by-id/*CP2102*")), "/dev/ttyUSB0")
logdir = os.path.join(os.path.dirname(os.path.abspath(__file__)), "logs")
os.makedirs(logdir, mode=0o700, exist_ok=True)
name = os.path.join(logdir, f"boot-{datetime.datetime.now():%Y%m%d-%H%M%S}-{a.baud}.bin")

with serial.Serial(port, a.baud, bytesize=8, parity="N", stopbits=1, timeout=0.1,
                   xonxoff=False, rtscts=False, dsrdtr=False, exclusive=True) as s, \
     open(os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as f:
    print(f"Listening on {port} at {a.baud} 8N1, saving to {name}. Ctrl-C to stop.", file=sys.stderr)
    total = 0
    try:
        while True:
            data = s.read(s.in_waiting or 1)
            if data:
                total += len(data)
                f.write(data)
                f.flush()
                sys.stdout.buffer.write(data)
                sys.stdout.flush()
    except KeyboardInterrupt:
        print(f"\n{total} bytes saved to {name}", file=sys.stderr)
