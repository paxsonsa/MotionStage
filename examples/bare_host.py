#!/usr/bin/env python3
"""The protocol with nothing in between. A host is one TCP connection and some JSON.

It puts a swinging lamp with a brightness on stage and prints what other people do to it.
Nothing here comes from the motionstage package, so you can copy it into any language.
Read it next to PROTOCOL.md.

    python3 examples/bare_host.py
"""
import json
import math
import os
import pathlib
import select
import socket
import struct
import subprocess
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
HUB = os.environ.get("MOTIONSTAGE_HUB", ROOT / "hub/target/release" / ("motionstage.exe" if os.name == "nt" else "motionstage"))
DATA = os.environ.get("MOTIONSTAGE_DATA", ROOT / "dist/bare_host")

# The hub prints one line of JSON with its ports and the key for hosts. It stops when our end of its input closes.
hub = subprocess.Popen([HUB, "--child", "--name", "Lamp", "--data-dir", DATA], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
info = json.loads(hub.stdout.readline())
sock = socket.create_connection(("127.0.0.1", info["host_port"]))
sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)


def send(kind, body):
    sock.sendall(struct.pack(">IB", len(body) + 1, kind) + body)


def say(**message):
    send(1, json.dumps(message).encode())


def pose(handle, seq, position, rotation):
    send(2, struct.pack(">HHIQ7f", handle, 0, seq, 0, *position, *rotation))


LAMP = {"name": "Lamp", "kind": "light", "channels": {
    "power": {"label": "Brightness", "value": 40, "min": 0, "max": 100, "unit": "W"}}}

say(t="hello", msp=3, role="host", id="bare-host", name="Bare host", app="Bare host", key=info["key"])
say(t="call", id=1, m="stage.publish", p={"name": "Lamp", "app": "Bare host", "subjects": {"lamp": LAMP}})
say(t="call", id=2, m="hub.pairing", p={})

data, handle, seq, start, heard = b"", None, 0, time.monotonic(), 0
try:
    while True:
        if select.select([sock], [], [], 1 / 60)[0]:
            more = sock.recv(65536)
            if not more:
                break
            data += more
        while len(data) >= 4 and len(data) >= 4 + struct.unpack(">I", data[:4])[0]:
            size = struct.unpack(">I", data[:4])[0]
            kind, body, data = data[4], data[5:4 + size], data[4 + size:]
            if kind != 1:
                continue  # a pose, when somebody flies the lamp
            m = json.loads(body)
            if m["t"] == "denied" or (m["t"] == "ret" and not m["ok"]):
                print(m["message"], flush=True)
            elif m["t"] == "ret" and m["id"] == 1:
                handle = m["r"]["handles"]["lamp"]
            elif m["t"] == "ret" and m["id"] == 2:
                print(m["r"]["url"], flush=True)
            elif m["t"] == "patch":
                for path, *value in m["ops"]:
                    print("/".join(path), *value or ["is gone"], flush=True)
        now = time.monotonic() - start
        if now - heard > 1:
            heard = now
            say(t="ping", at=int(now * 1e6))  # the hub hangs up on a host after 10 quiet seconds
        if handle:
            seq, angle = seq + 1, 0.4 * math.sin(2 * now)
            pose(handle, seq, (math.sin(angle), 3 - math.cos(angle), 0), (0, 0, math.sin(angle / 2), math.cos(angle / 2)))
except KeyboardInterrupt:
    pass
hub.stdin.close()
hub.wait()
