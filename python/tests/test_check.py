"""The integration checker: quiet about a good host, and it has to notice every way a host can be wrong."""
import math
import os
import pathlib
import re
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import pytest

from conftest import EXE, HUB, ROOT
from motionstage import CallFailed, Host, HubProcess
from motionstage.check import FIX, check
from motionstage.host import camera

W, H = 160, 90
STRIPES = b"".join(bytes([40 + 170 * ((i // 9) % 2), (i * 37) % 251, 90, 255]) for i in range(W * 9))
GRAY = bytes([60, 60, 60, 255]) * (W * H)
DOWN = -0.44  # cam1 looks down at its scene. Anywhere else there is nothing to see


class Dcc(threading.Thread):
    """A host that does everything right, except for what is in `wrong`."""

    def __init__(self, tmp, *wrong):
        super().__init__(daemon=True)
        self.wrong, self.over = wrong, threading.Event()
        self.hub = HubProcess(HUB, data_dir=tmp / "data", port=0, log=tmp / "hub.log", extra=["--no-discovery"])
        self.host = Host("Test DCC", self.hub.info)
        self.scene = {"cam1": camera("Camera"), "cam2": camera("Witness")}
        if "range" in wrong:
            self.scene["cam1"]["channels"]["focal"].update(min=50, max=50)
        if "aspect" in wrong:
            self.scene["cam1"]["aspect"] = 2.35
        self.host.publish("scene.test", self.scene, {"fps": 24, "start": 1, "end": 240}, str(tmp / "takes"),
                          ["pick", "track", "bake", "camera", "focus"])
        self.pose = {k: ((0.0, 1.5, 0.0), (0.0, 0.0, 0.0, 1.0)) for k in self.scene}
        self.pose["cam1"] = ((0.0, 1.5, 0.0), (math.sin(DOWN / 2), 0.0, 0.0, math.cos(DOWN / 2)))
        self.stamp, self.shown, self.seq = {}, {}, 1
        self.host.send_pose(self.host.handles["cam1"], self.seq, 0, *self.pose["cam1"])
        self.host.on_patch, self.host.on_call = self.patch, self.call
        link = self.host.request("hub.pairing")["url"]
        self.url = "motionstage://127.0.0.1:%d?%s" % (self.hub.info["port"], link.split("?")[1])

    def patch(self, ops):
        for op in ops:
            path = op[0]
            if path[0] == "subjects" and path[2:3] == ["channels"] and path[4:] == ["value"]:
                if "lens" in self.wrong:
                    self.host.put(path[1], self.scene[path[1]])
                else:
                    self.scene[path[1]]["channels"][path[3]]["value"] = op[1]
            if path == ["timeline", "frame"] and "seek" in self.wrong and op[1] != 1:
                self.host.notify("timeline.seek", {"frame": 1})

    def call(self, method, p, client):
        if method == "host.pick" and "pick" in self.wrong:
            raise CallFailed("nope", "I cannot")
        if method in ("host.pick", "host.track"):
            return {"hit": True, "depth": 0 if "depth" in self.wrong else 3.0, "name": "Wall"}
        if method == "host.camera":
            if "camera" not in self.wrong:
                self.scene["cam3"] = camera("New")
                self.pose["cam3"] = self.pose["cam1"]
                self.host.put("cam3", self.scene["cam3"])
            return {}
        if method == "host.bake" or "yes" in self.wrong:
            return {}
        raise CallFailed("unknown", "No such thing")

    def run(self):
        while not self.over.wait(0.003) and not self.host.closed:
            if "silent" not in self.wrong:
                self.host.poll()
            ids = {h: k for k, h in self.host.handles.items()}
            for p in self.host.take_poses():
                self.stamp[p.handle] = p.t
                if "still" not in self.wrong:
                    self.pose[ids[p.handle]] = (p.position, p.rotation)
            if "still" in self.wrong:  # it still believes its own scene, and says so
                self.seq += 1
                self.host.send_pose(self.host.handles["cam1"], self.seq, 0, *self.pose["cam1"])
            self.draw()

    def draw(self):
        views = self.host.stage["views"]
        if "blank" in self.wrong or not views or not self.host.can_send_pixels:
            return
        now = time.monotonic()
        sid = min(views, key=lambda k: self.shown.get(k, 0)) if "greedy" not in self.wrong else min(views)
        if now - self.shown.get(sid, 0) < (1 / 60 if "greedy" not in self.wrong else 0):
            return
        self.shown[sid] = now
        h, shift = self.host.handles[sid], int(self.pose[sid][0][0] * 40) % 18 * 4
        t = self.stamp.pop(h, 0)
        t = 0 if "stamp" in self.wrong else time.time_ns() // 1000 if "clock" in self.wrong else t
        x, y, z, w = self.pose[sid][1]
        lost = sid == "cam1" and abs(math.asin(2 * (w * x - y * z)) - DOWN) > 0.1
        self.host.send_pixels(h, W, H, GRAY if lost else (STRIPES * 11)[shift:shift + W * H * 4], t=t)

    def stop(self):
        self.over.set()
        self.join(2)
        self.host.close()
        self.hub.stop()


def findings(tmp, *wrong):
    tmp.mkdir(exist_ok=True)
    dcc = Dcc(tmp, *wrong)
    dcc.start()
    try:
        return check(dcc.url)
    finally:
        dcc.stop()


BROKEN = {
    # what is wrong with the host: what the checker has to complain about, and nothing else
    ("still", "lens", "seek", "pick", "camera"): {"Motion", "Hold", "Lens", "Timeline", "pick", "camera"},
    ("stamp", "depth", "aspect", "greedy", "yes"): {"Motion", "pick", "Picture", "Two cameras", "Calls"},
    ("clock", "range"): {"Motion", "Scene"},
    ("silent",): {"Calls"},
    ("blank",): {"Picture"},
}
CPP = pathlib.Path(os.environ.get("MOTIONSTAGE_CPP_HOST", ROOT / ("cpp/build/tiny_host" + EXE)))
EXAMPLES = {"python": [sys.executable, str(ROOT / "examples/tiny_host.py")], "cpp": [str(CPP)]}


def example(tmp, name):
    tmp.mkdir()
    env = dict(os.environ, MOTIONSTAGE_HUB=str(HUB), MOTIONSTAGE_DATA=str(tmp))
    p = subprocess.Popen(EXAMPLES[name], stdout=subprocess.PIPE, text=True, env=env)
    try:
        url = re.search(r"motionstage://\S+", p.stdout.readline()).group(0)
        return check(re.sub(r"//[^:]+:", "//127.0.0.1:", url))
    finally:
        p.terminate()
        p.wait(5)


@pytest.fixture(scope="module")
def runs(tmp_path_factory):
    """Each takes 15 seconds and mostly waits, so they go side by side."""
    tmp = tmp_path_factory.mktemp("check")
    with ThreadPoolExecutor(4) as pool:
        jobs = {(): pool.submit(findings, tmp / "good")}
        jobs.update((n, pool.submit(example, tmp / n, n)) for n, cmd in EXAMPLES.items() if pathlib.Path(cmd[-1]).exists())
        jobs.update((w, pool.submit(findings, tmp / w[0], *w)) for w in BROKEN)
    return jobs


def test_a_good_host_has_nothing_to_fix(runs):
    found = runs[()].result()
    assert not [f for f in found if f.level == FIX], found
    assert {"Scene", "Calls", "Picture", "Motion", "Hold", "Lens", "Timeline", "pick", "track", "focus", "camera", "Take", "bake",
            "Two cameras"} <= {f.about for f in found}


@pytest.mark.parametrize("wrong", BROKEN, ids=lambda w: w[0])
def test_it_notices_what_is_wrong(runs, wrong):
    found = runs[wrong].result()
    assert {f.about for f in found if f.level == FIX} == BROKEN[wrong], found


@pytest.mark.parametrize("name", EXAMPLES)
def test_the_examples_pass(runs, name):
    if name not in runs:
        pytest.skip("build cpp/ first")
    found = runs[name].result()
    assert len(found) > 7 and not [f for f in found if f.level == FIX], found
