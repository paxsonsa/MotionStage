import os
import pathlib
import time

import pytest

from motionstage import Device, Host, HubProcess
from motionstage.host import camera

ROOT = pathlib.Path(__file__).resolve().parents[2]
EXE = ".exe" if os.name == "nt" else ""
HUB = pathlib.Path(os.environ.get("MOTIONSTAGE_HUB", ROOT / ("hub/target/release/motionstage" + EXE)))


class Session:
    """A real hub process with a scripted DCC on it."""

    def __init__(self, tmp):
        self.tmp = tmp
        self.hub = HubProcess(HUB, name="test", data_dir=tmp / "data", port=0, log=tmp / "hub.log", extra=["--no-discovery"])
        self.host = Host("FakeDCC 1.0", self.hub.info)
        self.takes = tmp / "takes"
        self.host.publish("shot.fake", {"cam1": camera("Camera"), "cam2": camera("Witness")},
                          {"fps": 24, "start": 1, "end": 48}, str(self.takes), can=["pick"])
        self.devices = []

    @property
    def url(self):
        u = self.host.request("hub.pairing")["url"]
        head, tail = u.split("?")
        return "motionstage://127.0.0.1:%d?%s" % (self.hub.info["port"], tail)

    def device(self, name="Phone", **kw):
        d = Device(kw.pop("url", None) or self.url, name, **kw)
        self.devices.append(d)
        return d

    def until(self, check, timeout=3.0, every=None):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            for link in [self.host] + self.devices:
                link.poll()
            if every:
                every()
            r = check()
            if r:
                return r
            time.sleep(0.002)
        raise AssertionError("timed out: " + (self.tmp / "hub.log").read_text())

    def close(self):
        for d in self.devices:
            d.close()
        self.host.close()
        self.hub.stop()


@pytest.fixture
def s(tmp_path):
    session = Session(tmp_path)
    yield session
    session.close()
