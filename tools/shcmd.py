#!/usr/bin/env python3
"""Send one or more commands to the already-running camera shell (reconnects
fresh each time; safe since only GND/TX/RX are wired, no DTR/RTS) and print
replies. Waits for the real "/ # " prompt after each command."""
import glob, re, sys, time
import serial

PROMPT = rb"/ # "
port = next(iter(glob.glob("/dev/serial/by-id/*CP2102*")), "/dev/ttyUSB0")
cmds = sys.argv[1:]

with serial.Serial(port, 115200, timeout=0.05, exclusive=True) as s:
    s.reset_input_buffer()
    s.write(b"\r")
    time.sleep(0.3)
    s.read(s.in_waiting or 0)
    for c in cmds:
        s.write(c.encode() + b"\r")
        buf, end = b"", time.time() + 20
        while time.time() < end:
            buf += s.read(s.in_waiting or 1)
            if re.search(PROMPT, buf):
                break
            if re.search(rb"login:|Password:", buf):
                print(f"$ {c}\n[console has reset to the real stock login prompt, stopping]\n")
                sys.exit(1)
        text = buf.decode("utf-8", "replace")
        # Drop the first line (the echoed command itself)
        body = re.sub(r"^.*?\r?\n", "", text, count=1)
        print(f"$ {c}\n{body.rstrip()}\n")
