"""The hub page's side of the hub: everything a browser on the stage computer can see and do."""
import json
import struct
import threading
import time

import pytest

from desk import Desk
from motionstage import CallFailed, Device, LinkClosed

GREEN = bytes([20, 200, 60, 255])


@pytest.fixture
def desk(s):
    d = Desk(s.hub.info["page"])
    s.devices.append(d)
    return d


def pictures(s, color=GREEN):
    """Answers whatever the hub wants to see, like a DCC would."""
    due = {}

    def draw():
        for sid, v in s.host.stage["views"].items():
            if s.host.can_send_pixels and time.monotonic() >= due.get(sid, 0):
                due[sid] = time.monotonic() + 1 / v["fps"]
                s.host.send_pixels(s.host.handles[sid], 320, 180, color * (320 * 180), bottom_up=True)
    return draw


def operate(s, name="Phone", subject="cam1"):
    d = s.device(name)
    d.request("rig.grab", {"subject": subject})
    d.pose((0.0, 1.5, 0.0))
    d.request("rig.engage", {"on": True})
    return d


def record(s, desk, seconds=0.6, draw=None):
    desk.request("take.record")
    end = time.monotonic() + seconds
    moving = [d for d in s.devices if isinstance(d, Device) and not d.closed]
    s.until(lambda: time.monotonic() > end, every=lambda: (draw and draw(), [d.pose((time.monotonic() % 1, 1.5, 0)) for d in moving]))
    return desk.request("take.cut")["id"]


def test_only_the_right_page_gets_in(s, desk):
    page = s.hub.info["page"]
    for bad in [dict(key="0" * 32), dict(origin="https://evil.example"), dict(host="evil.example"), dict(origin="null")]:
        with pytest.raises(LinkClosed):
            Desk(page, **bad)
    status, head, body = desk.get("/")
    assert status == 200 and b"<!doctype html>" in body and "script-src 'self'" in head["Content-Security-Policy"]
    assert desk.get("/pic/x", key="0" * 32)[0] == 404
    assert desk.get("/", Host="evil.example")[0] == 403
    assert desk.get("/../Cargo.toml")[0] == 404
    # The page is a view of the hub, not somebody on the stage.
    assert [c["role"] for c in s.device().stage["clients"].values()].count("device") == 1


def test_a_take_gets_a_film_that_matches_it(s, desk):
    operate(s)
    take = record(s, desk, 1.0, pictures(s))
    t = s.until(lambda: desk.stage["takes"][take]["films"] and desk.stage["takes"][take])
    assert t["cameras"] == t["films"] == ["cam1"] and t["focal"] == 35 and not t["sent"]
    _, _, start = desk.get("/film/%s/0" % take, Range="bytes=0-63")
    mdat, = struct.unpack_from(">Q", start, struct.unpack_from(">I", start)[0] + 8)
    status, head, index = desk.get("/film/%s/0" % take, Range="bytes=%d-" % (struct.unpack_from(">I", start)[0] + mdat))
    assert status == 206 and index[4:8] == b"moov"
    # The movie is as long as the take, to the frame.
    rate, ticks = struct.unpack_from(">II", index, index.index(b"mdhd") + 16)
    assert ticks == t["frames"] * 1000 and rate == 24000
    assert desk.get("/pic/" + take)[0] == 200 and desk.get("/film/%s/1" % take)[0] == 404
    assert len(list(s.takes.glob("*.mp4"))) == 1
    # A take without a watcher was filmed all the same, and nothing asks for pictures now.
    s.until(lambda: not desk.stage["views"])


def test_the_page_has_its_own_encoder(s, desk):
    phone = s.device()
    seen = []
    phone.on_video = seen.append
    desk.request("view.open", {"subject": "cam1", "height": 120, "fps": 10})
    phone.request("view.open", {"subject": "cam1", "height": 720, "fps": 30})
    s.until(lambda: len(desk.videos) > 5 and len(seen) > 15, every=pictures(s))
    sizes = {struct.unpack_from(">HH", v, 9) for v in desk.videos}
    assert sizes == {(212, 120)} and {(v.width, v.height) for v in seen} == {(320, 180)}
    assert len(desk.videos) < len(seen)
    desk.request("hub.small", {"device": phone.client_id})
    assert desk.stage["views"]["cam1"] == {"height": 360, "fps": 24, "viewers": 2}


def test_the_page_gives_cameras_to_devices(s, desk):
    a, b = s.device("A"), s.device("B")
    give = lambda d, c="cam1": desk.request("rig.give", {"subject": c, "device": d and d.client_id})
    who = lambda c: desk.stage["rigs"].get(c, {}).get("operator")
    give(a)
    assert who("cam1") == a.client_id
    give(b)
    assert who("cam1") == b.client_id
    give(b, "cam2")
    assert (who("cam1"), who("cam2")) == (None, b.client_id)
    give(None, "cam2")
    assert who("cam2") is None
    with pytest.raises(CallFailed):
        a.request("rig.give", {"subject": "cam1", "device": a.client_id})


def test_somebody_without_a_code_can_be_let_in(s, desk):
    base = s.url.split("&code=")[0]
    got = {}

    def knock(name, **kw):
        try:
            got[name] = Device(base, name, ask=True, timeout=10, **kw)
        except LinkClosed as e:
            got[name] = e

    t = [threading.Thread(target=knock, args=(n,), kwargs={"device_id": "phone-" + n}) for n in ("Yes", "No")]
    [x.start() for x in t]
    s.until(lambda: len(desk.desk.get("asks", {})) == 2)
    assert desk.desk["asks"] == {"phone-Yes": "Yes", "phone-No": "No"}
    desk.request("join.answer", {"device": "phone-Yes", "yes": True, "subject": "cam2"})
    desk.request("join.answer", {"device": "phone-No", "yes": False})
    [x.join(8) for x in t]
    assert isinstance(got["No"], LinkClosed) and got["No"].code == "pairing"
    s.devices.append(got["Yes"])
    s.until(lambda: desk.stage["rigs"].get("cam2", {}).get("operator") == "phone-Yes")
    assert got["Yes"].token
    # It is paired from now on, until somebody forgets it.
    s.until(lambda: desk.desk["devices"].get("phone-Yes", {}).get("paired"))
    desk.request("hub.forget", {"device": "phone-Yes"})
    s.until(lambda: got["Yes"].closed)
    s.until(lambda: "phone-Yes" not in desk.stage["clients"])
    assert desk.stage["rigs"].get("cam2", {}).get("operator") is None, "nothing waits for it"
    with pytest.raises(LinkClosed):
        Device(base, "Yes", device_id="phone-Yes", token=got["Yes"].token)


def test_notes_names_and_the_trash(s, desk):
    operate(s)
    a, b = record(s, desk, 0.2), record(s, desk, 0.2)
    takes = desk.stage["takes"]
    desk.request("take.edit", {"take": a, "note": "  Best one ", "rating": 1})
    assert (takes[a]["note"], takes[a]["rating"], takes[a]["name"]) == ("Best one", 1, "1A_T01")
    with pytest.raises(CallFailed) as e:
        desk.request("take.edit", {"take": a, "number": 2})
    assert e.value.code == "taken"
    desk.request("take.edit", {"take": a, "scene": 12, "shot": "C", "number": 1})
    assert (takes[a]["name"], takes[a]["scene"], takes[a]["shot"]) == ("12C_T01", 12, "C")
    desk.request("shot.title", {"shot": "12C", "title": "She turns"})
    assert desk.stage["titles"] == {"12C": "She turns"} == json.loads((s.takes / "shots.json").read_text())
    desk.request("take.drop", {"take": b})
    assert b not in takes and len(list(s.takes.glob("*.mstake"))) == 1
    desk.request("take.restore", {"take": b})
    assert takes[b]["number"] == 2 and len(list(s.takes.glob("*.mstake"))) == 2


def test_takes_leave_as_files(s, desk):
    operate(s)
    take = record(s, desk, 0.5, pictures(s))
    s.until(lambda: desk.stage["takes"][take]["films"])
    names = [desk.request("take.export", {"takes": [take], "what": w})["files"] for w in ("movie", "path", "list")]
    assert names == [["1A_T01_A.mp4"], ["1A_T01.usda"], ["shot list 1A_T01.csv"]]
    out = s.takes / "exports"
    assert "def Camera \"Camera\"" in (out / "1A_T01.usda").read_text() and (out / "1A_T01_A.mp4").stat().st_size > 1000


def test_a_send_is_remembered(s, desk):
    operate(s)
    take = record(s, desk, 0.2)
    s.host.on_call = lambda m, p, who: {}
    done = []
    desk.call("host.bake", {"take": take}, lambda r, e: done.append(e))
    s.until(lambda: done)
    assert done == [None] and desk.stage["takes"][take]["sent"]


def test_trouble_is_on_the_record(s, desk):
    d = operate(s, "Shaky phone")
    desk.request("take.record")
    t0 = time.monotonic()
    quiet = lambda: 0.3 < time.monotonic() - t0 < 1.0
    s.until(lambda: time.monotonic() > t0 + 1.4, every=lambda: quiet() or d.pose((0, 1.5, 0)))
    s.until(lambda: desk.desk["devices"][d.client_id]["signal"])
    d.close()
    s.until(lambda: not desk.stage["clients"][d.client_id]["online"], 8)
    take = desk.request("take.cut")["id"]
    holes = desk.stage["takes"][take]["holes"]
    assert [(h["why"], h["who"], h["subject"]) for h in holes] == [("motion", "Shaky phone", "cam1"), ("link", "Shaky phone", "cam1")]
    assert desk.request("hub.signals")["devices"][d.client_id]["loss"]


def test_the_big_screen_follows_the_page(s, desk):
    operate(s)
    a, b = record(s, desk, 0.2), record(s, desk, 0.2)
    desk.request("room.show", {"subject": "cam2", "take": a, "other": b, "shift": 0.5, "t": 0.1, "speed": 0})
    room = desk.stage["room"]
    assert (room["take"], room["other"], room["subject"], room["t"]) == (a, b, "cam2", 0.1)
    desk.request("room.show", {"speed": 1})
    assert desk.stage["room"]["take"] == a and desk.stage["room"]["t"] == pytest.approx(0.1, abs=0.01)
    desk.request("take.record")
    assert desk.stage["room"]["take"] is None and desk.stage["room"]["subject"] == "cam2"
    desk.request("take.cut")


def test_settings_stay_and_the_hub_stops(s, desk):
    desk.request("hub.set", {"name": "Stage 4", "picture": 2, "open": True})
    assert desk.stage["name"] == "Stage 4" and desk.stage["host"]["file"] == "shot.fake"
    s.until(lambda: desk.desk.get("picture") == 2 and desk.desk["open"])
    assert json.loads((s.tmp / "data/settings.json").read_text()) == {"name": "Stage 4", "open": True, "picture": 2}
    desk.request("hub.set", {"name": ""})
    assert desk.stage["name"] == "shot.fake"
    with pytest.raises(CallFailed):
        desk.request("hub.restart")
    desk.call("hub.stop")
    s.until(lambda: not s.hub.running)
    assert desk.bye == {"t": "bye", "again": False}
