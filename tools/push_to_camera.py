#!/usr/bin/env python3
"""Push a local file to the camera over the password-auth dropbear SSH
session, without scp (dropbear on this firmware has no `scp` binary on the
remote side at all -- confirmed: `scp -O ... root@camera:...` fails with
"sh: scp: not found"), and without relying on a single giant SSH command
(dropbear on this firmware resets the connection somewhere between a 5000
and 10000-byte command string -- confirmed empirically).

Works around both: uuencodes the file locally (Python's `uu` module is gone
since 3.13, so this uses `binascii.b2a_uu` directly to build the same
standard format by hand), splits it into small chunks, and appends each
chunk to a remote file across many small `ssh ... "cat >> ... <<EOF"`
calls (reusing sshcam.py's existing password-auth plumbing) -- then
uudecodes it on-device with busybox's own `uudecode` applet (confirmed
present; busybox has no `base64` applet on this build, hence uuencode
instead of the more common base64 approach).

Usage:
    python3 push_to_camera.py <local_path> <remote_path> [mode_octal]

Example:
    python3 push_to_camera.py ./my-tool /tmp/my-tool 755
"""
import binascii
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import camera_env

PASSWORD = camera_env.require("CAMERA_SSH_PASSWORD")
HOST = camera_env.require("CAMERA_IP")
CHUNK_LINES = 60  # ~2.7KB of uuencoded text per SSH call -- safely under
                  # the ~5-10KB dropbear command-length limit found above


def ssh(cmd: str) -> str:
    import pexpect

    child = pexpect.spawn(
        "ssh",
        args=[
            "-o", "ConnectTimeout=5",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "StrictHostKeyChecking=no",
            "-o", "PreferredAuthentications=password",
            "-o", "PubkeyAuthentication=no",
            "root@%s" % HOST, cmd,
        ],
        timeout=25,
    )
    i = child.expect(["password:", pexpect.EOF, pexpect.TIMEOUT])
    if i == 0:
        child.sendline(PASSWORD)
        child.expect(pexpect.EOF)
    return child.before.decode(errors="replace")


def uuencode(data: bytes, name: str, mode: int) -> str:
    lines = [f"begin {mode:o} {name}"]
    for i in range(0, len(data), 45):
        chunk = data[i : i + 45]
        lines.append(binascii.b2a_uu(chunk).decode().rstrip("\n"))
    lines.append("`")
    lines.append("end")
    return "\n".join(lines) + "\n"


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        sys.exit(1)
    local_path, remote_path = sys.argv[1], sys.argv[2]
    mode = int(sys.argv[3], 8) if len(sys.argv) > 3 else 0o755

    with open(local_path, "rb") as f:
        data = f.read()

    remote_name = remote_path.rsplit("/", 1)[-1]
    remote_tmp_uu = remote_path + ".uu.tmp"
    encoded = uuencode(data, remote_name, mode)
    lines = encoded.splitlines()

    print(f"{local_path}: {len(data)} bytes -> {len(lines)} uuencoded lines")
    ssh(f"rm -f {remote_tmp_uu}")

    for i in range(0, len(lines), CHUNK_LINES):
        chunk = "\n".join(lines[i : i + CHUNK_LINES])
        ssh(f"cat >> {remote_tmp_uu} << 'CHUNKEOF'\n{chunk}\nCHUNKEOF")
        print(f"  sent lines {i}-{min(i + CHUNK_LINES, len(lines))}/{len(lines)}", end="\r")
    print()

    remote_dir = remote_path.rsplit("/", 1)[0] or "."
    out = ssh(
        f"cd {remote_dir} && busybox uudecode {remote_tmp_uu} "
        f"&& mv {remote_name} {remote_path} 2>/dev/null; "
        f"rm -f {remote_tmp_uu}; ls -la {remote_path}"
    )
    print(out)


if __name__ == "__main__":
    main()
