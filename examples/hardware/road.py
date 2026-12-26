#!/usr/bin/env python3
"""A car on a bumpy road, to try bridge.py without any 3D software.

    python3 examples/hardware/road.py

It has two values to turn, `steer` and `speed`. Steer and the body leans out of the bend, like a real car.
"""
import math
import os
import pathlib
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "python"))
from motionstage import Host, HubProcess  # noqa: E402

HUB = os.environ.get("MOTIONSTAGE_HUB", ROOT / "hub/target/release" / ("motionstage.exe" if os.name == "nt" else "motionstage"))
CAR = {"name": "Car", "kind": "object", "channels": {
    "steer": {"label": "Steering", "value": 0, "min": -1, "max": 1, "unit": ""},
    "speed": {"label": "Speed", "value": 12, "min": 0, "max": 30, "unit": "m/s"}}}


def height(d):
    """Hills, and bumps on top of them."""
    return 3 * math.sin(d / 60) + 0.04 * math.sin(d / 1.7) + 0.02 * math.sin(d / 0.9 + 1)


def mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz)


def around(axis, angle):
    s = math.sin(angle / 2)
    return tuple(s * a for a in axis) + (math.cos(angle / 2),)


def main():
    data = pathlib.Path(os.environ.get("MOTIONSTAGE_DATA", ROOT / "dist/road"))
    hub = HubProcess(HUB, name="Road", data_dir=data)
    host = Host("Road", hub.info)
    host.publish("Road", {"car": CAR}, {"fps": 24, "start": 1, "end": 240}, str(data / "takes"))
    print(host.request("hub.pairing")["url"], flush=True)
    x = z = d = heading = roll = 0.0
    seq, last = 0, time.monotonic()
    try:
        while not host.closed:
            host.poll()
            now = time.monotonic()
            dt, last = now - last, now
            value = {k: c["value"] for k, c in host.stage["subjects"]["car"]["channels"].items()}
            bend = value["steer"] * 0.6  # radians a second
            heading -= bend * dt
            d += value["speed"] * dt
            x -= math.sin(heading) * value["speed"] * dt
            z -= math.cos(heading) * value["speed"] * dt
            roll += (-bend * value["speed"] * 0.012 - roll) * min(1, 3 * dt)  # the body leans out of the bend
            pitch = math.atan2(height(d + 1.3) - height(d - 1.3), 2.6)
            rotation = mul(mul(around((0, 1, 0), heading), around((1, 0, 0), pitch)), around((0, 0, 1), -roll))
            # Somebody follows the car, so send every movement. Without them ten a second would do.
            seq += 1
            host.send_pose(host.handles["car"], seq, 0, (x, height(d), z), rotation)
            time.sleep(1 / 60 if host.stage["motion"] else 0.1)
    finally:
        hub.stop()


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
