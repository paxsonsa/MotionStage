#!/usr/bin/env python3
"""A complete MotionStage host with no 3D software behind it.

It draws a checkered floor under a sky, in plain Python, so you can point the app
at it and walk around. Read it next to docs/dcc-guide.md.

    python3 examples/tiny_host.py
"""
import math
import os
import pathlib
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "python"))
from motionstage import Host, HubProcess  # noqa: E402
from motionstage.host import camera  # noqa: E402

HUB = os.environ.get("MOTIONSTAGE_HUB", ROOT / "hub/target/release" / ("motionstage.exe" if os.name == "nt" else "motionstage"))

W, H = 192, 108


def turn(q, v):
    """Rotate v by the x y z w quaternion q."""
    x, y, z, w = q
    tx, ty, tz = 2 * (y * v[2] - z * v[1]), 2 * (z * v[0] - x * v[2]), 2 * (x * v[1] - y * v[0])
    return (v[0] + w * tx + y * tz - z * ty, v[1] + w * ty + z * tx - x * tz, v[2] + w * tz + x * ty - y * tx)


def draw(position, rotation, focal, sensor=36.0):
    """Top row first, RGBA."""
    half = sensor / 2 / focal
    right, up, back = turn(rotation, (1, 0, 0)), turn(rotation, (0, 1, 0)), turn(rotation, (0, 0, 1))
    px = bytearray()
    for j in range(H):
        v = (1 - 2 * (j + 0.5) / H) * half * H / W
        for i in range(W):
            u = (2 * (i + 0.5) / W - 1) * half
            dy = right[1] * u + up[1] * v - back[1]
            if dy > -0.02:
                px += b"\x5a\x7f\xa8\xff"
                continue
            k = -position[1] / dy
            x = position[0] + k * (right[0] * u + up[0] * v - back[0])
            z = position[2] + k * (right[2] * u + up[2] * v - back[2])
            px += b"\xc8\xc0\xb0\xff" if (math.floor(x) + math.floor(z)) % 2 else b"\x40\x44\x48\xff"
    return bytes(px)


def main():
    data = pathlib.Path(os.environ.get("MOTIONSTAGE_DATA", ROOT / "dist/tiny_host"))
    hub = HubProcess(HUB, name="Tiny host", data_dir=data)
    host = Host("Tiny host", hub.info)
    host.publish("Checkers", {"cam": camera("Camera", aspect=W / H)}, {"fps": 24, "start": 1, "end": 240},
                 str(data / "takes"), can=[])
    pose, stamp, last = ((0.0, 1.6, 0.0), (0.0, 0.0, 0.0, 1.0)), 0, 0.0
    host.send_pose(host.handles["cam"], 1, 0, *pose)

    link = host.request("hub.pairing")
    print("Pick 'Checkers' in the app and enter %s, or open %s" % (link["code"], link["url"]), flush=True)
    print("Watch it at %s" % hub.info["page"], flush=True)
    try:
        while not host.closed:
            host.poll()
            for p in host.take_poses():
                pose, stamp = (p.position, p.rotation), p.t
            view = host.stage["views"].get("cam")
            if view and host.can_send_pixels and time.monotonic() - last > 1 / min(view["fps"], 15):
                last = time.monotonic()
                focal = host.stage["subjects"]["cam"]["channels"]["focal"]["value"]
                host.send_pixels(host.handles["cam"], W, H, draw(*pose, focal), t=stamp)
                stamp = 0
            time.sleep(0.004)
    except KeyboardInterrupt:
        pass
    host.close()
    hub.stop()


if __name__ == "__main__":
    main()
