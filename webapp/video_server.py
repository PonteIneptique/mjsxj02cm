#!/usr/bin/env python3
"""Separate process, separate port, on purpose: the MJPEG frame-parsing loop
below is CPU-hot enough (continuous bytes.find() scanning) to starve the GIL
if it shares a process with app.py's motor-control requests, making the
motor feel unresponsive whenever the video stream is open. Keeping it in its
own OS process means the kernel scheduler -- not the GIL -- handles the
contention, so the two stay independent regardless of load."""
import os
import subprocess
import sys

from flask import Flask, Response

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tools"))
import camera_env

CAMERA_IP = camera_env.require("CAMERA_IP")
RTSP_URL = f"rtsp://{CAMERA_IP}:8554/mainstream"

app = Flask(__name__)


def mjpeg_generator():
    cmd = [
        "ffmpeg",
        "-fflags", "nobuffer",
        "-flags", "low_delay",
        "-probesize", "32",
        "-analyzeduration", "0",
        "-rtsp_transport", "tcp",
        "-i", RTSP_URL,
        "-f", "mjpeg",
        "-q:v", "5",
        "-r", "10",
        "-an",
        "-",
    ]
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    boundary = b"--frame"
    buf = b""
    try:
        while True:
            chunk = proc.stdout.read(4096)
            if not chunk:
                break
            buf += chunk
            while True:
                start = buf.find(b"\xff\xd8")
                end = buf.find(b"\xff\xd9")
                if start != -1 and end != -1 and end > start:
                    jpg = buf[start:end + 2]
                    buf = buf[end + 2:]
                    yield (boundary + b"\r\n"
                           b"Content-Type: image/jpeg\r\n"
                           b"Content-Length: " + str(len(jpg)).encode() + b"\r\n\r\n"
                           + jpg + b"\r\n")
                else:
                    break
    finally:
        proc.kill()


@app.route("/stream.mjpg")
def stream():
    return Response(mjpeg_generator(),
                     mimetype="multipart/x-mixed-replace; boundary=frame")


if __name__ == "__main__":
    app.run(host="0.0.0.0", port=5001, threaded=True)
