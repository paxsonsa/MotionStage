"""A scripted DCC for client tests: prints a pairing link, then renders moving colour until its input closes.

With `--desk`, somebody at the hub page lets the first device in that asks, moves it to another camera and forgets it.

The app's own tests start this file too. Keep its name, its options and the link as the first line it prints.
"""
import os
import pathlib
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "python"))
from motionstage import Host, HubProcess  # noqa: E402
from motionstage.host import camera  # noqa: E402
from desk import Desk  # noqa: E402

HUB = os.environ.get("MOTIONSTAGE_HUB", ROOT / "hub/target/release" / ("motionstage.exe" if os.name == "nt" else "motionstage"))



def somebody_at_the_hub_page(page):
    desk = Desk(page)

    def until(check):
        while not check() and not desk.closed:
            desk.poll()
            time.sleep(0.01)
        time.sleep(0.5)

    until(lambda: desk.desk.get("asks"))
    who = next(iter(desk.desk["asks"]))
    desk.request("join.answer", {"device": who, "yes": True, "subject": "cam2"})
    until(lambda: desk.stage["rigs"].get("cam2", {}).get("operator") == who)
    desk.request("rig.give", {"device": who, "subject": "cam1"})
    until(lambda: desk.stage["rigs"].get("cam1", {}).get("operator") == who)
    desk.request("hub.forget", {"device": who})


with tempfile.TemporaryDirectory() as tmp:
    hub = HubProcess(HUB, data_dir=tmp, port=0, extra=["--no-discovery"])
    host = Host("FakeDCC", hub.info)
    host.publish("shot.fake", {"cam1": camera("Camera"), "cam2": camera("Witness")}, {"fps": 24, "start": 1, "end": 240}, tmp + "/takes", ["pick"])
    host.on_call = lambda m, p, who: {"hit": True, "depth": 3.0, "name": "Wall"}
    url = host.request("hub.pairing")["url"]
    print("motionstage://127.0.0.1:%d?%s" % (hub.info["port"], url.split("?")[1]), flush=True)
    if "--desk" in sys.argv:
        threading.Thread(target=somebody_at_the_hub_page, args=(hub.info["page"],), daemon=True).start()
    done = threading.Event()
    threading.Thread(target=lambda: (sys.stdin.read(), done.set()), daemon=True).start()
    stamp, n = {}, 0
    while not done.is_set() and not host.closed:
        host.poll()
        for p in host.take_poses():
            stamp[p.handle] = p.t
        for sid, v in host.stage["views"].items():
            h = host.handles[sid]
            if host.can_send_pixels:
                n += 1
                host.send_pixels(h, 640, 360, bytes([n % 256, 90, 160, 255]) * (640 * 360), t=stamp.pop(h, 0), bottom_up=True)
        time.sleep(1 / 120 if host.stage["views"] else 0.005)
    host.close()
    hub.stop()
