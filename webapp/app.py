#!/usr/bin/env python3
"""Page server only -- motor control is NOT proxied through Python anymore.

The page's JS calls rust-motor-api directly from the browser (CORS-enabled
on that server), which is both simpler and faster than the original design:
browser -> Flask -> python-miio -> camera became just browser -> Rust API
-> camera, cutting out an entire slow hop (python-miio's per-call overhead
was the main remaining source of the "response time is a bit awful"
complaint, after the camera-side CPU-contention fix; see the main README's
"Motor latency while video is streaming" section for that part of the
story). Flask is kept only because it's a trivial way to serve one static
page -- any web server would do.
"""
from flask import Flask

# Video is served by video_server.py (MJPEG, transcoded from RTSP) and
# motor control by rust-motor-api (see ../rust-motor-api/) -- both on
# separate ports, in separate processes, same host as this page by default.
VIDEO_PORT = 5001
MOTOR_API_PORT = 5002

app = Flask(__name__)

PAGE = """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Camera Control</title>
<style>
  :root { color-scheme: dark; }
  body { background:#111; color:#eee; font-family: system-ui, sans-serif;
         display:flex; flex-direction:column; align-items:center; gap:16px;
         padding:24px; margin:0; }
  h1 { font-size:1.1rem; font-weight:600; color:#aaa; margin:0; }
  #view { width:min(90vw, 720px); aspect-ratio:16/9; background:#000;
          border-radius:8px; object-fit:contain; }
  .pad { display:grid; grid-template-columns:64px 64px 64px;
         grid-template-rows:64px 64px 64px; gap:8px; }
  .pad button { font-size:1.4rem; border:none; border-radius:10px;
                background:#2a2a2a; color:#eee; cursor:pointer; }
  .pad button:active { background:#444; }
  .pad button:disabled { opacity:0.4; cursor:default; }
  #up { grid-column:2; grid-row:1; }
  #left { grid-column:1; grid-row:2; }
  #center { grid-column:2; grid-row:2; font-size:1.1rem; }
  #down { grid-column:2; grid-row:3; }
  #right { grid-column:3; grid-row:2; }
  .row { display:flex; gap:8px; }
  .row button { border:none; border-radius:8px; background:#2a2a2a;
                color:#eee; cursor:pointer; padding:10px 14px;
                font-size:0.85rem; }
  .row button:active { background:#444; }
  .row button:disabled { opacity:0.4; cursor:default; }
  #status { min-height:1.2em; color:#f80; font-size:0.9rem; text-align:center; }
</style>
</head>
<body>
  <h1>IPC009 local control</h1>
  <img id="view" src="" alt="camera view">
  <div class="pad">
    <button id="up" onclick="move('up', 2)">&#8593;</button>
    <button id="left" onclick="move('left', 5)">&#8592;</button>
    <button id="center" onclick="centerCam()" title="Return to home">&#9678;</button>
    <button id="down" onclick="move('down', 2)">&#8595;</button>
    <button id="right" onclick="move('right', 5)">&#8594;</button>
  </div>
  <div class="row">
    <button id="sethome" onclick="setHome()">Set current position as home</button>
    <button id="autohome" onclick="autoHome()">Find center (~1 min)</button>
  </div>
  <div id="status"></div>
<script>
const host = window.location.hostname;
document.getElementById('view').src = 'http://' + host + ':VIDEO_PORT_PLACEHOLDER/stream.mjpg';
const motorApi = 'http://' + host + ':MOTOR_API_PORT_PLACEHOLDER';

function setButtonsDisabled(disabled) {
  document.querySelectorAll('button').forEach(b => b.disabled = disabled);
}

async function call(path, statusWhile, statusDone) {
  const status = document.getElementById('status');
  setButtonsDisabled(true);
  status.textContent = statusWhile;
  try {
    const res = await fetch(motorApi + path, {method: 'POST'});
    const data = await res.json();
    status.textContent = data.ok ? statusDone : (data.error || 'failed');
  } catch (e) {
    status.textContent = 'request failed: ' + e;
  } finally {
    setButtonsDisabled(false);
  }
}

function move(dir, steps) {
  call('/move/' + dir + '/' + steps, '', '');
}
function centerCam() {
  call('/center', 'centering...', '');
}
function setHome() {
  call('/sethome', '', 'home set');
}
function autoHome() {
  call('/autohome', 'finding center (hits both hardware limits, ~1 min)...', 'home found');
}
</script>
</body>
</html>
"""


@app.route("/")
def index():
    return (
        PAGE.replace("VIDEO_PORT_PLACEHOLDER", str(VIDEO_PORT))
        .replace("MOTOR_API_PORT_PLACEHOLDER", str(MOTOR_API_PORT))
    )


if __name__ == "__main__":
    app.run(host="0.0.0.0", port=5000, threaded=True)
