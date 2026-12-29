// Minimal, dependency-light replacement for the Python webapp's motor API,
// for use from Home Assistant's rest_command (video stays on RTSP straight
// from the camera -- HA's own `generic` camera platform / stream component
// handles that with no Python or custom code needed at all).
//
// Implements just enough of the miIO LAN protocol (UDP 54321, AES-128-CBC)
// to send `set_motor`. Ported directly from python-miio's protocol.py /
// miioprotocol.py (same project this whole camera takeover used), so the
// wire format here is proven, not guessed:
//
//   header (16 bytes, big-endian):
//     magic: u16 = 0x2131
//     length: u16 = 32 + len(encrypted_payload)
//     unknown: u32 = 0x00000000  (0xFFFFFFFF for the hello/discovery packet)
//     device_id: u32
//     ts: u32 (unix timestamp)
//   checksum (16 bytes):
//     MD5(header || token || encrypted_payload)
//     -- for hello packets this is just 16 bytes of 0xFF instead, since
//        there is no payload and no checksum is actually verified
//   payload: AES-128-CBC(key=MD5(token), iv=MD5(key || token),
//            PKCS7(json_bytes + b'\x00'))
//
// Discovery is redone fresh on every single `set_motor` call rather than
// cached across calls -- this matches what we found empirically works
// reliably for this specific device (a fresh handshake each time was fast
// and solid; reusing a cached session object was what caused the original
// Python webapp's intermittent "No response from the device" failures).
//
// Position tracking: the device's own response carries an `angle`/
// `elevation` pair, but on this unit it turned out to be a monotonically
// increasing lifetime odometer (kept climbing past 100+ with no sign of
// saturating at the physical end of travel), not a bounded absolute
// position -- so there's no live position feedback to read from the
// firmware. What we track instead is *our own* relative pan/tilt counter,
// persisted to STATE_FILE on this host (not the camera): every accepted
// move nudges it by +/-1.
//
// There IS a real, reproducible hardware reference, though: `set_motor`
// returns a genuine `*** overflow` error exactly when an axis hits its
// physical hard stop (confirmed: pan's full range is 48 steps between
// `left overflow` and `right overflow`; tilt's is 18 steps between `down
// overflow` and `up overflow` -- both measured by walking to each limit and
// counting). `/autohome` uses that directly: drive to one hard stop on
// each axis (an absolute, physically-anchored reference point, so it
// self-corrects any drift in the tracked counter), measure the full range
// by driving to the opposite stop, then walk back to the midpoint and
// store that as home. `/center` stays fast for everyday use -- it just
// walks back to whatever `/autohome` (or manual `/sethome`) last
// established, using the tracked counter.

use std::collections::HashMap;
use std::io::Write;
use std::net::UdpSocket;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::Aes128;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use md5::{Digest, Md5};
use tiny_http::{Method, Response, Server};

type Aes128CbcEnc = cbc::Encryptor<Aes128>;
type Aes128CbcDec = cbc::Decryptor<Aes128>;

const PORT: u16 = 54321;
const RECV_TIMEOUT: Duration = Duration::from_secs(5);
// Gap between steps in a burst/center walk: fast enough to feel responsive,
// slow enough that the physical motor (confirmed ~a step every 150-400ms)
// actually keeps up instead of commands queuing/dropping silently.
const STEP_GAP: Duration = Duration::from_millis(250);
const MAX_BURST: u32 = 30; // sanity cap, in case of a bad request

struct Device {
    ip: String,
    token: [u8; 16],
    key: [u8; 16],
    iv: [u8; 16],
}

#[derive(Debug)]
enum DevError {
    Io(std::io::Error),
    NoResponse,
    BadToken,
    Device(String),
}

impl std::fmt::Display for DevError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DevError::Io(e) => write!(f, "io error: {e}"),
            DevError::NoResponse => write!(f, "no response from the device"),
            DevError::BadToken => write!(f, "checksum mismatch (wrong token?)"),
            DevError::Device(s) => write!(f, "device error: {s}"),
        }
    }
}
impl From<std::io::Error> for DevError {
    fn from(e: std::io::Error) -> Self {
        DevError::Io(e)
    }
}

fn md5(data: &[u8]) -> [u8; 16] {
    let mut h = Md5::new();
    h.update(data);
    h.finalize().into()
}

impl Device {
    fn new(ip: &str, token_hex: &str) -> Self {
        let token: [u8; 16] = hex_decode16(token_hex);
        let key = md5(&token);
        let mut key_token = Vec::with_capacity(32);
        key_token.extend_from_slice(&key);
        key_token.extend_from_slice(&token);
        let iv = md5(&key_token);
        Device {
            ip: ip.to_string(),
            token,
            key,
            iv,
        }
    }

    /// Hello/discovery: returns (device_id, device_ts) from the device's reply.
    fn discover(&self, sock: &UdpSocket) -> Result<(u32, u32), DevError> {
        let hello: [u8; 32] = {
            let mut p = [0xffu8; 32];
            p[0] = 0x21;
            p[1] = 0x31;
            p[2] = 0x00;
            p[3] = 0x20;
            p
        };
        sock.send_to(&hello, (self.ip.as_str(), PORT))?;
        let mut buf = [0u8; 1024];
        let (n, _) = sock.recv_from(&mut buf)?;
        if n < 32 {
            return Err(DevError::NoResponse);
        }
        let device_id = u32::from_be_bytes(buf[8..12].try_into().unwrap());
        let ts = u32::from_be_bytes(buf[12..16].try_into().unwrap());
        Ok((device_id, ts))
    }

    fn encrypt(&self, plaintext: &[u8]) -> Vec<u8> {
        let enc = Aes128CbcEnc::new(&self.key.into(), &self.iv.into());
        enc.encrypt_padded_vec_mut::<Pkcs7>(plaintext)
    }

    fn decrypt(&self, ciphertext: &[u8]) -> Option<Vec<u8>> {
        let dec = Aes128CbcDec::new(&self.key.into(), &self.iv.into());
        dec.decrypt_padded_vec_mut::<Pkcs7>(ciphertext).ok()
    }

    /// Send one miIO method call and return its JSON "result"/whole payload as text.
    fn send(&self, method: &str, params_json: &str) -> Result<String, DevError> {
        let sock = UdpSocket::bind("0.0.0.0:0")?;
        sock.set_read_timeout(Some(RECV_TIMEOUT))?;

        let (device_id, device_ts) = self.discover(&sock)?;
        let send_ts = device_ts.wrapping_add(1);

        let req_id = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis()
            % 10000) as u32;
        let body = format!(
            r#"{{"id":{},"method":"{}","params":{}}}"#,
            req_id, method, params_json
        );
        let mut plaintext = body.into_bytes();
        plaintext.push(0u8); // matches python-miio: json + b"\x00" before padding
        let encrypted = self.encrypt(&plaintext);

        let mut header = [0u8; 16];
        header[0] = 0x21;
        header[1] = 0x31;
        let total_len = (32 + encrypted.len()) as u16;
        header[2..4].copy_from_slice(&total_len.to_be_bytes());
        // header[4..8] unknown = 0 already
        header[8..12].copy_from_slice(&device_id.to_be_bytes());
        header[12..16].copy_from_slice(&send_ts.to_be_bytes());

        let mut checksum_input = Vec::with_capacity(16 + 16 + encrypted.len());
        checksum_input.extend_from_slice(&header);
        checksum_input.extend_from_slice(&self.token);
        checksum_input.extend_from_slice(&encrypted);
        let checksum = md5(&checksum_input);

        let mut packet = Vec::with_capacity(32 + encrypted.len());
        packet.extend_from_slice(&header);
        packet.extend_from_slice(&checksum);
        packet.extend_from_slice(&encrypted);

        sock.send_to(&packet, (self.ip.as_str(), PORT))?;

        let mut buf = [0u8; 4096];
        let (n, _) = sock.recv_from(&mut buf)?;
        if n < 32 {
            return Err(DevError::NoResponse);
        }
        let resp = &buf[..n];
        let resp_payload = &resp[32..];
        let decrypted = self.decrypt(resp_payload).ok_or(DevError::BadToken)?;
        let text = String::from_utf8_lossy(&decrypted)
            .trim_end_matches('\u{0}')
            .to_string();

        if text.contains("\"error\"") {
            return Err(DevError::Device(text));
        }
        Ok(text)
    }

    fn rotate(&self, direction: u8) -> Result<String, DevError> {
        self.send("set_motor", &format!(r#"{{"operation":{}}}"#, direction))
    }
}

fn hex_decode16(s: &str) -> [u8; 16] {
    assert_eq!(s.len(), 32, "token must be 32 hex chars (16 bytes)");
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).expect("invalid hex in token");
    }
    out
}

/// left/right move the pan axis, up/down move the tilt axis.
fn direction_code(name: &str) -> Option<u8> {
    match name {
        "left" => Some(1),
        "right" => Some(2),
        "up" => Some(3),
        "down" => Some(4),
        _ => None,
    }
}

/// Signed delta this direction applies to our relative (pan, tilt) tracker.
fn direction_delta(name: &str) -> Option<(i64, i64)> {
    match name {
        "left" => Some((-1, 0)),
        "right" => Some((1, 0)),
        "up" => Some((0, -1)),
        "down" => Some((0, 1)),
        _ => None,
    }
}

#[derive(Clone, Copy, Default)]
struct Position {
    pan: i64,
    tilt: i64,
    home_pan: i64,
    home_tilt: i64,
}

struct State {
    pos: Position,
    path: String,
}

impl State {
    fn load(path: &str) -> Self {
        let pos = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| parse_position(&s))
            .unwrap_or_default();
        State {
            pos,
            path: path.to_string(),
        }
    }

    fn save(&self) {
        let s = format!(
            r#"{{"pan":{},"tilt":{},"home_pan":{},"home_tilt":{}}}"#,
            self.pos.pan, self.pos.tilt, self.pos.home_pan, self.pos.home_tilt
        );
        if let Ok(mut f) = std::fs::File::create(&self.path) {
            let _ = f.write_all(s.as_bytes());
        }
    }
}

// Tiny hand-rolled parser: this is the only file we read back, and its
// shape is fixed (written by `save` above), so a full JSON crate is
// unwarranted here -- just pull out the four integer fields.
fn parse_position(s: &str) -> Option<Position> {
    let mut fields: HashMap<&str, i64> = HashMap::new();
    for key in ["pan", "tilt", "home_pan", "home_tilt"] {
        let needle = format!("\"{}\":", key);
        let start = s.find(&needle)? + needle.len();
        let rest = &s[start..];
        let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '-'))?;
        fields.insert(key, rest[..end].parse().ok()?);
    }
    Some(Position {
        pan: *fields.get("pan")?,
        tilt: *fields.get("tilt")?,
        home_pan: *fields.get("home_pan")?,
        home_tilt: *fields.get("home_tilt")?,
    })
}

/// Fire `count` single-step moves in `dir`, spaced for the real motor
/// cadence, updating the shared position tracker after each accepted move.
/// Returns (successes, last_device_response_or_error).
fn walk(dev: &Device, state: &Mutex<State>, dir: &str, count: u32) -> (u32, String) {
    let delta = direction_delta(dir).unwrap();
    let code = direction_code(dir).unwrap();
    let mut ok_count = 0;
    let mut last = String::new();
    for i in 0..count {
        match dev.rotate(code) {
            Ok(resp) => {
                ok_count += 1;
                last = resp;
                let mut st = state.lock().unwrap();
                st.pos.pan += delta.0;
                st.pos.tilt += delta.1;
                st.save();
            }
            Err(e) => {
                last = e.to_string();
            }
        }
        if i + 1 < count {
            thread::sleep(STEP_GAP);
        }
    }
    (ok_count, last)
}

// Safety cap for drive_to_limit: both real limits are known to be well
// under this (48 steps for pan, 18 for tilt) -- this just guards against
// looping forever if an overflow response is ever missed/malformed.
const MAX_LIMIT_STEPS: u32 = 80;

/// Drive in `dir` until the device reports `*** overflow`, updating the
/// tracker as normal along the way. Returns the number of successful steps
/// taken before the limit was hit (0 if already at the limit).
fn drive_to_limit(dev: &Device, state: &Mutex<State>, dir: &str) -> u32 {
    let delta = direction_delta(dir).unwrap();
    let code = direction_code(dir).unwrap();
    let mut steps = 0;
    for _ in 0..MAX_LIMIT_STEPS {
        match dev.rotate(code) {
            Ok(_) => {
                steps += 1;
                let mut st = state.lock().unwrap();
                st.pos.pan += delta.0;
                st.pos.tilt += delta.1;
                st.save();
            }
            Err(e) => {
                if e.to_string().contains("overflow") {
                    break;
                }
                // any other error: stop trying rather than hammer a fault
                break;
            }
        }
        thread::sleep(STEP_GAP);
    }
    steps
}

/// Self-calibrating home: for each axis, drive to one hard stop (an
/// absolute, physically-anchored reference -- this is what makes it
/// self-correcting even if the tracked counter had drifted), measure the
/// full range by driving to the opposite stop, then walk back to the
/// midpoint and store that as the new home.
fn autohome(dev: &Device, state: &Mutex<State>) -> String {
    drive_to_limit(dev, state, "left");
    {
        let mut st = state.lock().unwrap();
        st.pos.pan = 0;
        st.save();
    }
    let pan_range = drive_to_limit(dev, state, "right");
    let pan_mid = pan_range / 2;
    walk(dev, state, "left", pan_range - pan_mid);

    drive_to_limit(dev, state, "down");
    {
        let mut st = state.lock().unwrap();
        st.pos.tilt = 0;
        st.save();
    }
    let tilt_range = drive_to_limit(dev, state, "up");
    let tilt_mid = tilt_range / 2;
    walk(dev, state, "down", tilt_range - tilt_mid);

    let mut st = state.lock().unwrap();
    st.pos.home_pan = st.pos.pan;
    st.pos.home_tilt = st.pos.tilt;
    st.save();
    format!(
        r#"{{"ok":true,"pan_range":{},"tilt_range":{},"home_pan":{},"home_tilt":{}}}"#,
        pan_range, tilt_range, st.pos.home_pan, st.pos.home_tilt
    )
}

fn json_err(msg: &str) -> String {
    format!(r#"{{"ok":false,"error":"{}"}}"#, msg.replace('"', "'"))
}

fn main() {
    let camera_ip = std::env::var("CAMERA_IP")
        .expect("CAMERA_IP must be set (your camera's LAN IP)");
    let camera_token = std::env::var("CAMERA_TOKEN")
        .expect("CAMERA_TOKEN must be set (the device's own miIO token)");
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:5002".to_string());
    let state_file =
        std::env::var("STATE_FILE").unwrap_or_else(|_| "./motor_state.json".to_string());

    let state = Mutex::new(State::load(&state_file));

    let server = Server::http(&bind_addr).expect("failed to bind HTTP server");
    eprintln!("ipc009-motor listening on {bind_addr}, camera {camera_ip}, state {state_file}");

    for request in server.incoming_requests() {
        let url = request.url().to_string();
        let method = request.method().clone();
        let dev = Device::new(&camera_ip, &camera_token);

        // CORS preflight: lets the web app's page (served from a different
        // port) call this API directly from browser JS instead of proxying
        // through a slower server-side hop.
        if method == Method::Options {
            let response = Response::from_string("")
                .with_status_code(204)
                .with_header(cors_header())
                .with_header(
                    tiny_http::Header::from_bytes(
                        &b"Access-Control-Allow-Methods"[..],
                        &b"GET, POST, OPTIONS"[..],
                    )
                    .unwrap(),
                )
                .with_header(
                    tiny_http::Header::from_bytes(
                        &b"Access-Control-Allow-Headers"[..],
                        &b"Content-Type"[..],
                    )
                    .unwrap(),
                );
            let _ = request.respond(response);
            continue;
        }

        let (status, body) = if method == Method::Post && url.starts_with("/move/") {
            // POST /move/<dir>          -> 1 step
            // POST /move/<dir>/<count>  -> burst of <count> steps (max 30)
            let rest = &url["/move/".len()..];
            let mut parts = rest.splitn(2, '/');
            let dir = parts.next().unwrap_or("");
            let count: u32 = parts
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(1)
                .clamp(1, MAX_BURST);
            if direction_code(dir).is_none() {
                (400, json_err("unknown direction"))
            } else {
                let (ok_count, last) = walk(&dev, &state, dir, count);
                let pos = state.lock().unwrap().pos;
                (
                    200,
                    format!(
                        r#"{{"ok":{},"moved":{},"requested":{},"pan":{},"tilt":{},"device_response":{}}}"#,
                        ok_count > 0,
                        ok_count,
                        count,
                        pos.pan,
                        pos.tilt,
                        if last.starts_with('{') { last } else { format!("\"{}\"", last.replace('"', "'")) }
                    ),
                )
            }
        } else if method == Method::Post && url == "/center" {
            let (needed_pan, needed_tilt) = {
                let st = state.lock().unwrap();
                (st.pos.home_pan - st.pos.pan, st.pos.home_tilt - st.pos.tilt)
            };
            let mut total_ok = 0;
            if needed_pan != 0 {
                let dir = if needed_pan > 0 { "right" } else { "left" };
                let (ok, _) = walk(&dev, &state, dir, needed_pan.unsigned_abs() as u32);
                total_ok += ok;
            }
            if needed_tilt != 0 {
                let dir = if needed_tilt > 0 { "down" } else { "up" };
                let (ok, _) = walk(&dev, &state, dir, needed_tilt.unsigned_abs() as u32);
                total_ok += ok;
            }
            let pos = state.lock().unwrap().pos;
            (
                200,
                format!(
                    r#"{{"ok":true,"steps_taken":{},"pan":{},"tilt":{},"at_home":{}}}"#,
                    total_ok,
                    pos.pan,
                    pos.tilt,
                    pos.pan == pos.home_pan && pos.tilt == pos.home_tilt
                ),
            )
        } else if method == Method::Post && url == "/autohome" {
            (200, autohome(&dev, &state))
        } else if method == Method::Post && url == "/sethome" {
            let mut st = state.lock().unwrap();
            st.pos.home_pan = st.pos.pan;
            st.pos.home_tilt = st.pos.tilt;
            st.save();
            (
                200,
                format!(
                    r#"{{"ok":true,"home_pan":{},"home_tilt":{}}}"#,
                    st.pos.home_pan, st.pos.home_tilt
                ),
            )
        } else if method == Method::Get && url == "/position" {
            let pos = state.lock().unwrap().pos;
            (
                200,
                format!(
                    r#"{{"pan":{},"tilt":{},"home_pan":{},"home_tilt":{}}}"#,
                    pos.pan, pos.tilt, pos.home_pan, pos.home_tilt
                ),
            )
        } else if method == Method::Get && url == "/health" {
            (200, r#"{"ok":true}"#.to_string())
        } else {
            (404, json_err("not found"))
        };

        let response = Response::from_string(body)
            .with_status_code(status)
            .with_header(
                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                    .unwrap(),
            )
            .with_header(cors_header());
        let _ = request.respond(response);
    }
}

fn cors_header() -> tiny_http::Header {
    tiny_http::Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap()
}
