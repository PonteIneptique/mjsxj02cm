#!/usr/bin/env python3
import os, sys, pexpect
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import camera_env

PASSWORD = camera_env.require("CAMERA_SSH_PASSWORD")
HOST = camera_env.require("CAMERA_IP")
cmd = sys.argv[1]
child = pexpect.spawn(
    "ssh",
    args=["-o","ConnectTimeout=5","-o","UserKnownHostsFile=/dev/null","-o","StrictHostKeyChecking=no",
          "-o","PreferredAuthentications=password","-o","PubkeyAuthentication=no",
          "root@%s" % HOST, cmd],
    timeout=25,
)
i = child.expect(["password:", pexpect.EOF, pexpect.TIMEOUT])
if i == 0:
    child.sendline(PASSWORD)
    child.expect(pexpect.EOF)
sys.stdout.write(child.before.decode(errors="replace"))
