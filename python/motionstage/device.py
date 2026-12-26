# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""A device in Python: for tests, tools and tripod heads with a serial port.

Needs Python 3.10 and one package from PyPI, because Python has no QUIC of its own:

    pip install "aioquic>=1.9.1"
    python -m motionstage.device "motionstage://192.168.1.5:7788?fp=...&code=123456"
"""
import math
import sys
import time
import urllib.parse
import uuid

from .link import _now
from .quic import QuicLink


class Device(QuicLink):
    def __init__(self, url, name="Python device", device_id=None, token=None, ask=False, timeout=5.0):
        """Without a code or a token, `ask` waits until somebody at the hub page lets it in."""
        u = urllib.parse.urlparse(url)
        q = dict(urllib.parse.parse_qsl(u.query))
        hello = {"role": "device", "id": device_id or uuid.uuid4().hex, "name": name, "app": "motionstage-python"}
        if token:
            hello["token"] = token
        elif "code" in q:
            hello["code"] = q["code"]
        elif ask:
            hello["ask"] = True
        super().__init__(u.hostname, u.port, hello, q["fp"], timeout)
        self._seq = 0

    @property
    def token(self):
        return self.welcome.get("token")

    def pose(self, position, rotation=(0.0, 0.0, 0.0, 1.0), t=None):
        self._seq += 1
        self.send_pose(0, self._seq, _now() if t is None else t, position, rotation)


def _orbit(url):
    d = Device(url, "Simulated phone")
    d.poll()
    cams = [k for k, s in d.stage["subjects"].items() if s["kind"] == "camera"]
    if not cams:
        sys.exit("There is no camera on this stage")
    d.request("rig.grab", {"subject": cams[0]})
    d.request("rig.engage", {"on": True})
    print("Operating %s. Press Ctrl-C to stop." % d.stage["subjects"][cams[0]]["name"])
    t0 = time.monotonic()
    try:
        while not d.closed:
            t = time.monotonic() - t0
            yaw = 0.25 * math.sin(t * 0.7)
            d.pose((0.4 * math.sin(t), 0.1 * math.sin(2.1 * t), 0.3 * math.cos(t) - 0.3), (0, math.sin(yaw / 2), 0, math.cos(yaw / 2)))
            d.poll()
            time.sleep(1 / 60)
    except KeyboardInterrupt:
        d.request("rig.release")  # or nobody else could fly it for the next ten seconds
        d.close()
        return
    sys.exit(d.closed)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    try:
        _orbit(sys.argv[1])
    except KeyboardInterrupt:
        pass
